use std::ffi::OsString;
use std::os::unix::ffi::OsStringExt as _;
use std::path::{Path, PathBuf};
use std::time::Duration;

use devledger_application::ports::{BoxFuture, GitClient, GitError, GitResult};
use devledger_domain::git::{GitRemote, GitVersion, RepositorySnapshot};

use super::operation;
use super::parse::{self, ParsedLocation, ParsedStatus};
use super::runner::GitRunner;

/// Oldest Git release DevLedger supports. Needed for `--absolute-git-dir`,
/// `--no-optional-locks`, porcelain v2 and boolean `core.fsmonitor`.
pub const MIN_GIT_VERSION: GitVersion = GitVersion::new(2, 35, 0);

const DEFAULT_MAX_OUTPUT_BYTES: usize = 64 * 1024 * 1024;

/// Settings for [`GitCli`].
#[derive(Debug, Clone)]
pub struct GitCliConfig {
    /// The `git` program (looked up on `PATH` when not absolute).
    pub binary: PathBuf,
    /// Hard limit per Git process.
    pub timeout: Duration,
    /// Upper bound on Git processes running at once.
    pub max_processes: usize,
    /// Largest standard output accepted from one process.
    pub max_output_bytes: usize,
    /// Extra environment for every process (tests use this for isolation).
    pub env: Vec<(OsString, OsString)>,
}

impl Default for GitCliConfig {
    fn default() -> Self {
        Self {
            binary: PathBuf::from("git"),
            timeout: Duration::from_secs(30),
            max_processes: 4,
            max_output_bytes: DEFAULT_MAX_OUTPUT_BYTES,
            env: Vec::new(),
        }
    }
}

/// [`GitClient`] backed by the `git` executable.
///
/// Read-only by design: it only runs commands that inspect a repository, and
/// runs them so they cannot modify it (no optional locks, no hooks).
#[derive(Debug, Clone)]
pub struct GitCli {
    pub(super) runner: GitRunner,
}

impl GitCli {
    #[must_use]
    pub fn new(config: GitCliConfig) -> Self {
        Self {
            runner: GitRunner::new(
                config.binary,
                config.timeout,
                config.max_processes,
                config.max_output_bytes,
                config.env,
            ),
        }
    }

    /// Like [`GitClient::version`], but fails with
    /// [`GitError::UnsupportedVersion`] when Git is older than [`MIN_GIT_VERSION`].
    pub async fn verify(&self) -> GitResult<GitVersion> {
        let found = self.version().await?;
        if found < MIN_GIT_VERSION {
            return Err(GitError::UnsupportedVersion {
                found,
                required: MIN_GIT_VERSION,
            });
        }
        Ok(found)
    }

    async fn read_version(&self) -> GitResult<GitVersion> {
        let output = self.runner.run(None, &["--version"], &[]).await?;
        parse::parse_version(&output)
    }

    async fn read_location(&self, path: &Path) -> GitResult<ParsedLocation> {
        let output = self
            .runner
            .run(
                Some(path),
                &[
                    "rev-parse",
                    "--show-toplevel",
                    "--absolute-git-dir",
                    "--is-shallow-repository",
                ],
                &[],
            )
            .await?;
        parse::parse_location(&output)
    }

    async fn read_status(&self, path: &Path) -> GitResult<ParsedStatus> {
        let output = self
            .runner
            .run(
                Some(path),
                &[
                    "status",
                    "--porcelain=v2",
                    "--branch",
                    "-z",
                    "--untracked-files=normal",
                    "--no-renames",
                ],
                &[],
            )
            .await?;
        parse::parse_status(&output)
    }

    async fn read_remotes(&self, path: &Path) -> GitResult<Vec<GitRemote>> {
        // Exit code 1 simply means "no matching configuration".
        let output = self
            .runner
            .run(
                Some(path),
                &[
                    "config",
                    "--local",
                    "-z",
                    "--get-regexp",
                    r"^remote\..+\.(url|pushurl)$",
                ],
                &[1],
            )
            .await?;
        Ok(parse::parse_remotes(&output))
    }
}

impl GitClient for GitCli {
    fn version(&self) -> BoxFuture<'_, GitResult<GitVersion>> {
        Box::pin(self.read_version())
    }

    fn locate_work_tree<'a>(&'a self, path: &'a Path) -> BoxFuture<'a, GitResult<PathBuf>> {
        Box::pin(async move {
            let output = self
                .runner
                .run(Some(path), &["rev-parse", "--show-toplevel"], &[])
                .await?;
            let bytes = output.strip_suffix(b"\n").unwrap_or(&output);
            if bytes.is_empty() {
                return Err(GitError::NoWorkTree);
            }
            Ok(PathBuf::from(OsString::from_vec(bytes.to_vec())))
        })
    }

    fn remotes<'a>(&'a self, root: &'a Path) -> BoxFuture<'a, GitResult<Vec<GitRemote>>> {
        Box::pin(self.read_remotes(root))
    }

    fn inspect<'a>(&'a self, path: &'a Path) -> BoxFuture<'a, GitResult<RepositorySnapshot>> {
        Box::pin(async move {
            // Three independent, read-only processes run side by side.
            let (location, status, remotes) = tokio::join!(
                self.read_location(path),
                self.read_status(path),
                self.read_remotes(path)
            );
            let (location, status, remotes) = (location?, status?, remotes?);

            let git_dir = location.git_dir.clone();
            let operation = tokio::task::spawn_blocking(move || operation::detect(&git_dir))
                .await
                .map_err(|_| GitError::Failed { code: None })?;

            Ok(RepositorySnapshot {
                root: location.root,
                head: status.head,
                upstream: status.upstream,
                working_tree: status.working_tree,
                operation,
                remotes,
                is_shallow: location.is_shallow,
            })
        })
    }
}
