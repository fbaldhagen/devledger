use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;

use devledger_domain::git::{GitRemote, GitVersion, RepositorySnapshot};

/// A boxed, sendable future, so ports can be used as trait objects.
pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

pub type GitResult<T> = Result<T, GitError>;

/// Why a Git operation failed.
///
/// Messages are safe to show to people; raw Git output is logged by the
/// adapter instead, because it can contain paths and URLs.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum GitError {
    #[error("Git is not installed or could not be started")]
    Unavailable,
    #[error("Git {found} is too old; version {required} or newer is required")]
    UnsupportedVersion {
        found: GitVersion,
        required: GitVersion,
    },
    #[error("this folder is not a Git repository")]
    NotARepository,
    #[error("this repository has no working tree (it may be a bare repository)")]
    NoWorkTree,
    #[error("the folder does not exist or cannot be read")]
    PathUnavailable,
    #[error("Git refuses to read this repository because it belongs to another user")]
    UnsafeRepository,
    #[error("Git took too long to respond")]
    TimedOut,
    #[error("Git produced more output than DevLedger will read")]
    OutputTooLarge,
    #[error("that request is not valid")]
    InvalidRequest,
    #[error("Git returned output DevLedger could not understand")]
    InvalidOutput,
    #[error("Git failed (exit code {code:?})")]
    Failed { code: Option<i32> },
}

/// Application-owned interface to Git. Git itself stays the authority for
/// repository state; implementations must never modify a repository.
pub trait GitClient: Send + Sync {
    /// The installed Git version.
    fn version(&self) -> BoxFuture<'_, GitResult<GitVersion>>;

    /// Top level of the working tree that contains `path`.
    fn locate_work_tree<'a>(&'a self, path: &'a Path) -> BoxFuture<'a, GitResult<PathBuf>>;

    /// Configured remotes only: cheap enough to run for every discovered
    /// repository. URLs are returned without embedded credentials.
    fn remotes<'a>(&'a self, root: &'a Path) -> BoxFuture<'a, GitResult<Vec<GitRemote>>>;

    /// Full local state: HEAD, upstream, working tree, operation in progress.
    fn inspect<'a>(&'a self, path: &'a Path) -> BoxFuture<'a, GitResult<RepositorySnapshot>>;
}
