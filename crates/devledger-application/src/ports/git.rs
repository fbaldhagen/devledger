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
    #[error("this repository has no remote to fetch from, or several and none is called origin")]
    NoRemote,
    #[error(
        "this repository's own settings would make Git run a program, so DevLedger will not fetch it"
    )]
    UnsafeConfiguration,
    #[error("the remote did not accept the sign-in (or none was available)")]
    AuthenticationFailed,
    #[error("the remote could not be reached")]
    RemoteUnreachable,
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

/// Downloading new commits from a remote into a repository.
///
/// The one operation DevLedger performs that changes a repository, and only
/// ever by *adding*: objects and remote-tracking references. It never
/// touches the working tree, local branches, or the index, never merges,
/// rebases or resets, never prunes or deletes references, and never runs
/// repository hooks or programs named in the repository's own settings.
pub trait GitFetch: Send + Sync {
    /// Fetches `remote` (a name configured in the repository at `root`).
    ///
    /// `token` is offered only to a remote on GitHub's own website address
    /// over HTTPS; for any other remote it is ignored. It must never reach a
    /// command line, a file or a log. Dropping the future cancels the fetch
    /// and everything Git started for it.
    fn fetch<'a>(
        &'a self,
        root: &'a Path,
        remote: &'a str,
        token: Option<&'a super::SecretToken>,
    ) -> BoxFuture<'a, GitResult<()>>;
}
