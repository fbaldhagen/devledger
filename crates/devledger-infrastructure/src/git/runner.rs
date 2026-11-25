use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;

use devledger_application::ports::{GitError, GitResult, SecretToken};
use tokio::io::{AsyncRead, AsyncReadExt as _, AsyncWriteExt as _};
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

/// Moves the token pipe (this shell's standard input) to file descriptor 3,
/// points standard input at `/dev/null`, and replaces itself with Git. The
/// arguments reach Git untouched through `"$@"`; nothing is interpreted.
const FETCH_WRAPPER: &str = r#"exec 3<&0 0</dev/null; exec "$@""#;

/// Settings that keep a fetch from running anything or deleting anything:
/// no hooks, no credential helpers, no automatic maintenance, no pruning,
/// no commit-graph writing, no `ext::` transports.
const FETCH_CONFIG: [&str; 18] = [
    "-c",
    "core.fsmonitor=false",
    "-c",
    "core.hooksPath=/dev/null",
    "-c",
    "credential.helper=",
    "-c",
    "gc.auto=0",
    "-c",
    "maintenance.auto=false",
    "-c",
    "fetch.prune=false",
    "-c",
    "fetch.pruneTags=false",
    "-c",
    "fetch.writeCommitGraph=false",
    "-c",
    "protocol.ext.allow=never",
];

/// A token to hand to Git on a pipe, and the helper Git asks for it.
pub(super) struct FetchSecret<'a> {
    pub token: &'a SecretToken,
    /// The program Git runs as `GIT_ASKPASS` (DevLedger itself).
    pub askpass_program: &'a Path,
    /// The only origin the helper will answer for.
    pub origin: &'a str,
}

/// Kills a whole process group when dropped while armed, so that programs Git
/// started (ssh, credential helpers, remote-https) die with it.
struct GroupKill(Option<u32>);

impl GroupKill {
    fn kill_now(&mut self) {
        if let Some(pid) = self.0.take() {
            // `kill` with a negative pid addresses the group. The command is
            // used rather than a syscall because the workspace forbids unsafe.
            let _ = std::process::Command::new("kill")
                .args(["-KILL", "--"])
                .arg(format!("-{pid}"))
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
        }
    }

    /// The child finished and was reaped; its group id may be reused.
    fn disarm(&mut self) {
        self.0 = None;
    }
}

impl Drop for GroupKill {
    fn drop(&mut self) {
        self.kill_now();
    }
}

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
    /// in `accepted` are not errors. Output beyond the default limit is an
    /// error ([`GitError::OutputTooLarge`]).
    pub async fn run<S: AsRef<OsStr>>(
        &self,
        dir: Option<&Path>,
        args: &[S],
        accepted: &[i32],
    ) -> GitResult<Vec<u8>> {
        let (stdout, truncated) = self
            .run_limited(dir, args, accepted, self.max_stdout)
            .await?;
        if truncated {
            Err(GitError::OutputTooLarge)
        } else {
            Ok(stdout)
        }
    }

    /// Like [`run`](Self::run), but stops reading at `limit` bytes, kills Git,
    /// and returns what was read together with `true`. Used where a prefix of
    /// the output is useful (large diffs).
    pub async fn run_limited<S: AsRef<OsStr>>(
        &self,
        dir: Option<&Path>,
        args: &[S],
        accepted: &[i32],
        limit: usize,
    ) -> GitResult<(Vec<u8>, bool)> {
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
            .args(["-c", "core.fsmonitor=false"])
            // Never invoke gpg to verify signatures while reading history.
            .args(["-c", "log.showSignature=false"]);
        if let Some(dir) = dir {
            command.arg("-C").arg(dir);
        }
        command
            .args(args.iter().map(AsRef::as_ref))
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .env("LC_ALL", "C")
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("GIT_OPTIONAL_LOCKS", "0")
            .env("GIT_PAGER", "cat")
            // Paths we pass are file names, never patterns.
            .env("GIT_LITERAL_PATHSPECS", "1")
            // Partial clones must not fetch missing objects over the network.
            .env("GIT_NO_LAZY_FETCH", "1");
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

        // stderr is read on its own task so that stopping early on stdout
        // can never leave Git blocked on a full stderr pipe.
        let stderr_task = child.stderr.take().map(|stderr| {
            tokio::spawn(async move { read_capped(Some(stderr), MAX_STDERR_BYTES, false).await.0 })
        });
        let stdout = child.stdout.take();

        let finished = tokio::time::timeout(self.timeout, async {
            let (stdout, truncated) = read_capped(stdout, limit, true).await;
            if truncated {
                // We have all we will use; do not let Git keep producing.
                let _ = child.start_kill();
            }
            let status = child.wait().await;
            (stdout, truncated, status)
        })
        .await;

        let Ok((stdout, truncated, status)) = finished else {
            let _ = child.start_kill();
            let _ = child.wait().await;
            if let Some(task) = stderr_task {
                task.abort();
            }
            return Err(GitError::TimedOut);
        };
        let stderr = match stderr_task {
            Some(task) => task.await.unwrap_or_default(),
            None => Vec::new(),
        };
        if truncated {
            return Ok((stdout, true));
        }

        let status = status.map_err(|_| GitError::Failed { code: None })?;
        let code = status.code().unwrap_or(-1);
        if code == 0 || accepted.contains(&code) {
            return Ok((stdout, false));
        }
        let stderr = String::from_utf8_lossy(&stderr);
        // Raw output can contain paths and URLs, so it is only ever logged
        // at debug level, truncated, and never shown to people.
        tracing::debug!(code, stderr = %truncated_text(&stderr, 400), "git exited with an error");
        Err(classify_failure(code, &stderr))
    }
}

impl GitRunner {
    /// Runs `git fetch <remote>` in `dir` with the hardening in
    /// [`FETCH_CONFIG`], in its own process group, handing `secret` (if any)
    /// to Git through the descriptor-3 pipe described in [`super::askpass`].
    ///
    /// Dropping the returned future, or reaching `timeout`, kills the whole
    /// process group.
    pub async fn run_fetch(
        &self,
        dir: &Path,
        remote: &str,
        secret: Option<&FetchSecret<'_>>,
        timeout: Duration,
    ) -> GitResult<()> {
        let _permit = self
            .permits
            .acquire()
            .await
            .map_err(|_| GitError::Unavailable)?;

        let mut command = if secret.is_some() {
            let mut command = Command::new("sh");
            command
                .arg("-c")
                .arg(FETCH_WRAPPER)
                .arg("devledger-fetch")
                .arg(&self.binary);
            command
        } else {
            Command::new(&self.binary)
        };
        command
            .args(FETCH_CONFIG)
            .arg("-C")
            .arg(dir)
            .args([
                "fetch",
                "--no-prune",
                "--no-recurse-submodules",
                "--no-write-fetch-head",
                "--end-of-options",
            ])
            .arg(remote)
            .stdin(if secret.is_some() {
                Stdio::piped()
            } else {
                Stdio::null()
            })
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .process_group(0)
            .env("LC_ALL", "C")
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("GIT_PAGER", "cat")
            .env("GIT_LITERAL_PATHSPECS", "1");
        for name in SCRUBBED_ENV {
            command.env_remove(name);
        }
        for (key, value) in &self.extra_env {
            command.env(key, value);
        }
        if let Some(secret) = secret {
            command
                .env("GIT_ASKPASS", secret.askpass_program)
                .env(super::askpass::ASKPASS_ORIGIN_ENV, secret.origin);
        }

        let mut child = command.spawn().map_err(|error| {
            tracing::debug!(%error, "could not start git fetch");
            match error.kind() {
                std::io::ErrorKind::NotFound | std::io::ErrorKind::PermissionDenied => {
                    GitError::Unavailable
                }
                _ => GitError::Failed { code: None },
            }
        })?;
        let mut group = GroupKill(child.id());

        if let (Some(secret), Some(mut pipe)) = (secret, child.stdin.take()) {
            // Small enough for the pipe buffer, so this never waits for Git.
            // A failure here only means Git is already gone.
            let _ = pipe.write_all(secret.token.expose().as_bytes()).await;
            drop(pipe);
        }
        let stderr_task = child.stderr.take().map(|stderr| {
            tokio::spawn(async move { read_capped(Some(stderr), MAX_STDERR_BYTES, false).await.0 })
        });

        let Ok(status) = tokio::time::timeout(timeout, child.wait()).await else {
            group.kill_now();
            let _ = child.start_kill();
            let _ = child.wait().await;
            if let Some(task) = stderr_task {
                task.abort();
            }
            return Err(GitError::TimedOut);
        };
        group.disarm();
        let stderr = match stderr_task {
            Some(task) => task.await.unwrap_or_default(),
            None => Vec::new(),
        };
        let code = status
            .map_err(|_| GitError::Failed { code: None })?
            .code()
            .unwrap_or(-1);
        if code == 0 {
            return Ok(());
        }
        let stderr = String::from_utf8_lossy(&stderr);
        tracing::debug!(code, stderr = %truncated_text(&stderr, 400), "git fetch failed");
        Err(classify_fetch_failure(code, &stderr))
    }
}

/// Like [`classify_failure`], plus the ways a network operation fails.
pub(super) fn classify_fetch_failure(code: i32, stderr: &str) -> GitError {
    let text = stderr.to_ascii_lowercase();
    let any = |needles: &[&str]| needles.iter().any(|needle| text.contains(needle));
    if any(&[
        "could not resolve host",
        "failed to connect",
        "connection refused",
        "connection timed out",
        "network is unreachable",
        "could not connect",
    ]) {
        GitError::RemoteUnreachable
    } else if any(&[
        "authentication failed",
        "could not read username",
        "could not read password",
        "terminal prompts disabled",
        "invalid username or password",
        "access denied",
        "permission denied (publickey",
        "returned error: 401",
        "returned error: 403",
        "repository not found",
    ]) {
        GitError::AuthenticationFailed
    } else {
        classify_failure(code, stderr)
    }
}

/// Reads to EOF, keeping at most `cap` bytes. With `stop_at_cap` it returns
/// as soon as the cap is exceeded; otherwise the rest is drained and discarded
/// so the child never blocks on a full pipe.
async fn read_capped<R: AsyncRead + Unpin>(
    reader: Option<R>,
    cap: usize,
    stop_at_cap: bool,
) -> (Vec<u8>, bool) {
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
                if read > room {
                    truncated = true;
                    if stop_at_cap {
                        break;
                    }
                }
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

fn truncated_text(text: &str, max: usize) -> &str {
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
    fn classifies_fetch_failures() {
        let cases = [
            (
                "fatal: unable to access 'https://x/': Could not resolve host: x",
                GitError::RemoteUnreachable,
            ),
            (
                "fatal: unable to access 'https://x/': Failed to connect to x port 443",
                GitError::RemoteUnreachable,
            ),
            (
                "fatal: Authentication failed for 'https://github.com/o/r.git/'",
                GitError::AuthenticationFailed,
            ),
            (
                "fatal: could not read Username for 'https://github.com': terminal prompts disabled",
                GitError::AuthenticationFailed,
            ),
            (
                "remote: Repository not found.\nfatal: repository 'https://github.com/o/r.git/' not found",
                GitError::AuthenticationFailed,
            ),
            (
                "git@github.com: Permission denied (publickey).",
                GitError::AuthenticationFailed,
            ),
            ("fatal: not a git repository", GitError::NotARepository),
            ("fatal: odd", GitError::Failed { code: Some(128) }),
        ];
        for (stderr, expected) in cases {
            assert_eq!(classify_fetch_failure(128, stderr), expected, "{stderr}");
        }
    }

    #[test]
    fn truncation_respects_character_boundaries() {
        assert_eq!(truncated_text("héllo", 2), "h");
        assert_eq!(truncated_text("abc", 10), "abc");
    }

    #[tokio::test]
    async fn read_capped_keeps_the_prefix_and_reports_overflow() {
        let data = vec![7_u8; 100_000];
        let (kept, truncated) = read_capped(Some(&data[..]), 10, false).await;
        assert_eq!(kept, vec![7_u8; 10]);
        assert!(truncated);

        let (kept, truncated) = read_capped(Some(&data[..5]), 10, false).await;
        assert_eq!((kept.len(), truncated), (5, false));
    }
}
