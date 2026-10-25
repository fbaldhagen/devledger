use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;

use devledger_application::ports::{GitError, GitResult};
use tokio::io::{AsyncRead, AsyncReadExt as _};
use tokio::process::Command;
use tokio::sync::Semaphore;

const MAX_STDERR_BYTES: usize = 64 * 1024;
const READ_CHUNK: usize = 32 * 1024;

/// Environment variables that could redirect Git away from the repository we
/// were asked to read, or change what it does.
const SCRUBBED_ENV: [&str; 9] = [
    "GIT_DIR",
    "GIT_WORK_TREE",
    "GIT_INDEX_FILE",
    "GIT_OBJECT_DIRECTORY",
    "GIT_ALTERNATE_OBJECT_DIRECTORIES",
    "GIT_COMMON_DIR",
    "GIT_NAMESPACE",
    "GIT_PREFIX",
    "GIT_EXTERNAL_DIFF",
];

/// Runs Git as a child process with hard limits.
///
/// - at most `max_processes` run at once,
/// - each is killed after `timeout`, or as soon as the caller drops the
///   returned future (cancellation),
/// - output beyond `max_stdout` is discarded and reported as an error,
/// - Git never prompts, never takes optional locks, and never runs a
///   repository-configured `fsmonitor` program.
#[derive(Debug, Clone)]
pub(super) struct GitRunner {
    binary: PathBuf,
    timeout: Duration,
    max_stdout: usize,
    extra_env: Vec<(OsString, OsString)>,
    permits: Arc<Semaphore>,
}

impl GitRunner {
    pub fn new(
        binary: PathBuf,
        timeout: Duration,
        max_processes: usize,
        max_stdout: usize,
        extra_env: Vec<(OsString, OsString)>,
    ) -> Self {
        Self {
            binary,
            timeout,
            max_stdout,
            extra_env,
            permits: Arc::new(Semaphore::new(max_processes.max(1))),
        }
    }

    /// Runs `git [-C dir] args...` and returns its standard output. Exit codes
    /// in `accepted` are not errors.
    pub async fn run(
        &self,
        dir: Option<&Path>,
        args: &[&str],
        accepted: &[i32],
    ) -> GitResult<Vec<u8>> {
        let _permit = self
            .permits
            .acquire()
            .await
            .map_err(|_| GitError::Unavailable)?;

        let mut command = Command::new(&self.binary);
        command
            // Opportunistic index refreshes would modify the repository.
            .arg("--no-optional-locks")
            // A repository's own config must not make us execute programs.
            .args(["-c", "core.fsmonitor=false"]);
        if let Some(dir) = dir {
            command.arg("-C").arg(dir);
        }
        command
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .env("LC_ALL", "C")
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("GIT_OPTIONAL_LOCKS", "0")
            .env("GIT_PAGER", "cat");
        for name in SCRUBBED_ENV {
            command.env_remove(name);
        }
        for (key, value) in &self.extra_env {
            command.env(key, value);
        }

        let mut child = command.spawn().map_err(|error| {
            tracing::debug!(%error, "could not start git");
            match error.kind() {
                std::io::ErrorKind::NotFound | std::io::ErrorKind::PermissionDenied => {
                    GitError::Unavailable
                }
                _ => GitError::Failed { code: None },
            }
        })?;

        let stdout = child.stdout.take();
        let stderr = child.stderr.take();
        let finished = tokio::time::timeout(self.timeout, async {
            tokio::join!(
                read_capped(stdout, self.max_stdout),
                read_capped(stderr, MAX_STDERR_BYTES),
                child.wait()
            )
        })
        .await;

        let ((stdout, stdout_truncated), (stderr, _), status) = match finished {
            Ok(parts) => parts,
            Err(_elapsed) => {
                let _ = child.start_kill();
                let _ = child.wait().await;
                return Err(GitError::TimedOut);
            }
        };
        let status = status.map_err(|_| GitError::Failed { code: None })?;

        if stdout_truncated {
            return Err(GitError::OutputTooLarge);
        }
        let code = status.code().unwrap_or(-1);
        if code == 0 || accepted.contains(&code) {
            return Ok(stdout);
        }
        let stderr = String::from_utf8_lossy(&stderr);
        // Raw output can contain paths and URLs, so it is only ever logged
        // at debug level, truncated, and never shown to people.
        tracing::debug!(code, stderr = %truncated(&stderr, 400), "git exited with an error");
        Err(classify_failure(code, &stderr))
    }
}

/// Reads to EOF, keeping at most `cap` bytes. The rest is drained and
/// discarded so the child never blocks on a full pipe.
async fn read_capped<R: AsyncRead + Unpin>(reader: Option<R>, cap: usize) -> (Vec<u8>, bool) {
    let Some(mut reader) = reader else {
        return (Vec::new(), false);
    };
    let mut kept = Vec::new();
    let mut truncated = false;
    let mut chunk = vec![0_u8; READ_CHUNK];
    loop {
        match reader.read(&mut chunk).await {
            Ok(0) | Err(_) => break,
            Ok(read) => {
                let room = cap.saturating_sub(kept.len());
                kept.extend_from_slice(&chunk[..read.min(room)]);
                truncated |= read > room;
            }
        }
    }
    (kept, truncated)
}

/// Maps Git's failure text (stable under `LC_ALL=C`) onto an error.
pub(super) fn classify_failure(code: i32, stderr: &str) -> GitError {
    let text = stderr.to_ascii_lowercase();
    if text.contains("not a git repository") || text.contains("inside a git repository") {
        GitError::NotARepository
    } else if text.contains("dubious ownership") {
        GitError::UnsafeRepository
    } else if text.contains("must be run in a work tree") {
        GitError::NoWorkTree
    } else if text.contains("cannot change to") || text.contains("no such file or directory") {
        GitError::PathUnavailable
    } else {
        GitError::Failed { code: Some(code) }
    }
}

fn truncated(text: &str, max: usize) -> &str {
    let mut end = text.len().min(max);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_known_failures() {
        let cases = [
            (
                "fatal: not a git repository (or any parent up to mount point /)",
                GitError::NotARepository,
            ),
            (
                "fatal: detected dubious ownership in repository at '/x'",
                GitError::UnsafeRepository,
            ),
            (
                "fatal: this operation must be run in a work tree",
                GitError::NoWorkTree,
            ),
            (
                "fatal: cannot change to '/gone': No such file or directory",
                GitError::PathUnavailable,
            ),
            (
                "fatal: something else",
                GitError::Failed { code: Some(128) },
            ),
        ];
        for (stderr, expected) in cases {
            assert_eq!(classify_failure(128, stderr), expected, "{stderr}");
        }
    }

    #[test]
    fn truncation_respects_character_boundaries() {
        assert_eq!(truncated("héllo", 2), "h");
        assert_eq!(truncated("abc", 10), "abc");
    }

    #[tokio::test]
    async fn read_capped_keeps_the_prefix_and_reports_overflow() {
        let data = vec![7_u8; 100_000];
        let (kept, truncated) = read_capped(Some(&data[..]), 10).await;
        assert_eq!(kept, vec![7_u8; 10]);
        assert!(truncated);

        let (kept, truncated) = read_capped(Some(&data[..5]), 10).await;
        assert_eq!((kept.len(), truncated), (5, false));
    }
}
