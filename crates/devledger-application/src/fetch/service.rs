use std::collections::HashSet;
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use devledger_domain::common::Timestamp;
use devledger_domain::git::choose_primary_remote;

use crate::error::{ApplicationError, ApplicationResult};
use crate::github::GitHubAccountService;
use crate::ports::{Clock, GitClient, GitError, GitFetch};

/// What a fetch did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FetchReport {
    /// The remote that was fetched.
    pub remote: String,
    pub fetched_at: Timestamp,
}

/// Use case: download new commits from a checkout's remote.
///
/// A fetch only *adds* objects and remote-tracking references. It never
/// changes the working tree, local branches or the index, never merges or
/// resets, and runs only when a person asks for it.
#[derive(Clone)]
pub struct FetchService {
    inner: Arc<Inner>,
}

struct Inner {
    git: Arc<dyn GitClient>,
    fetcher: Arc<dyn GitFetch>,
    accounts: GitHubAccountService,
    clock: Arc<dyn Clock>,
    running: Mutex<HashSet<PathBuf>>,
}

impl fmt::Debug for FetchService {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FetchService").finish_non_exhaustive()
    }
}

/// Marks one repository as being fetched until dropped, including when the
/// future holding it is dropped (cancellation).
struct RunGuard {
    inner: Arc<Inner>,
    path: PathBuf,
}

impl Drop for RunGuard {
    fn drop(&mut self) {
        self.inner
            .running
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(&self.path);
    }
}

impl FetchService {
    #[must_use]
    pub fn new(
        git: Arc<dyn GitClient>,
        fetcher: Arc<dyn GitFetch>,
        accounts: GitHubAccountService,
        clock: Arc<dyn Clock>,
    ) -> Self {
        Self {
            inner: Arc::new(Inner {
                git,
                fetcher,
                accounts,
                clock,
                running: Mutex::new(HashSet::new()),
            }),
        }
    }

    /// Whether `path` is being fetched right now.
    #[must_use]
    pub fn is_fetching(&self, path: &Path) -> bool {
        self.inner
            .running
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .contains(path)
    }

    /// Fetches the primary remote (`origin`, or the only one) of the
    /// checkout at `path`.
    ///
    /// - One fetch per repository at a time; a second is refused.
    /// - The signed-in GitHub token is offered, but only the Git adapter
    ///   decides whether this remote may receive it. Trouble reading the
    ///   saved sign-in never blocks the fetch: public and SSH remotes need
    ///   none.
    /// - Dropping the future cancels the fetch.
    pub async fn fetch(&self, path: &Path) -> ApplicationResult<FetchReport> {
        let inner = &self.inner;
        let _running = {
            let mut running = inner.running.lock().unwrap_or_else(PoisonError::into_inner);
            if !running.insert(path.to_owned()) {
                return Err(ApplicationError::Conflict {
                    reason: "this repository is already being fetched",
                });
            }
            RunGuard {
                inner: Arc::clone(inner),
                path: path.to_owned(),
            }
        };

        let remotes = inner.git.remotes(path).await?;
        let remote = choose_primary_remote(&remotes).ok_or(GitError::NoRemote)?;
        let token = match inner.accounts.token().await {
            Ok(token) => token,
            Err(error) => {
                tracing::debug!(%error, "fetching without the saved sign-in");
                None
            }
        };

        inner
            .fetcher
            .fetch(path, &remote.name, token.as_ref())
            .await?;
        Ok(FetchReport {
            remote: remote.name.clone(),
            fetched_at: inner.clock.now(),
        })
    }
}
