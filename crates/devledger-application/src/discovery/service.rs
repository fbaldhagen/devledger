use std::collections::HashMap;
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use devledger_domain::common::Timestamp;
use devledger_domain::discovery::{DiscoveryExclusion, DiscoveryRoot};
use devledger_domain::git::{GitRemote, choose_primary_remote};
use devledger_domain::repositories::{
    GitHubRef, LocalCheckout, LocalCheckoutId, Provider, RemoteRepository, Repository,
    RepositoryName,
};
use tokio::sync::Semaphore;
use tokio::task::JoinSet;

use super::naming::name_from_path;
use crate::cancel::CancelToken;
use crate::error::{ApplicationError, ApplicationResult};
use crate::ports::{
    CheckoutState, CheckoutStore, Clock, DiscoverySettingsStore, GitClient, GitError,
    RepositoryScanner, RepositoryStore, ScanIssueKind, ScanRequest, StoreError,
};

/// Tuning knobs for discovery.
#[derive(Debug, Clone, Copy)]
pub struct DiscoveryConfig {
    /// Upper bound on repositories inspected at the same time.
    pub max_concurrent_inspections: usize,
}

impl Default for DiscoveryConfig {
    fn default() -> Self {
        Self {
            max_concurrent_inspections: 4,
        }
    }
}

/// A checkout that was just registered, with the repository it belongs to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiscoveredCheckout {
    pub checkout: LocalCheckout,
    pub repository: Repository,
    /// `false` when the checkout joined an existing repository record.
    pub repository_created: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DiscoveryIssueKind {
    Scan(ScanIssueKind),
    Git(GitError),
    Storage,
}

/// A problem with one path; it never stops the rest of the run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiscoveryIssue {
    pub path: PathBuf,
    pub kind: DiscoveryIssueKind,
}

/// What a discovery run did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DiscoveryReport {
    pub roots_scanned: usize,
    pub repositories_found: usize,
    /// Found repositories that were already registered.
    pub already_known: usize,
    pub added: Vec<DiscoveredCheckout>,
    pub issues: Vec<DiscoveryIssue>,
    pub truncated: bool,
    pub cancelled: bool,
}

/// A registered checkout and whether it is still usable on disk.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckoutHealth {
    pub checkout: LocalCheckout,
    pub state: CheckoutState,
}

/// Use cases for finding local repositories and registering them.
#[derive(Clone)]
pub struct DiscoveryService {
    inner: Arc<Inner>,
}

struct Inner {
    settings: Arc<dyn DiscoverySettingsStore>,
    scanner: Arc<dyn RepositoryScanner>,
    git: Arc<dyn GitClient>,
    repositories: Arc<dyn RepositoryStore>,
    checkouts: Arc<dyn CheckoutStore>,
    clock: Arc<dyn Clock>,
    config: DiscoveryConfig,
}

impl fmt::Debug for DiscoveryService {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DiscoveryService").finish_non_exhaustive()
    }
}

impl DiscoveryService {
    #[must_use]
    pub fn new(
        settings: Arc<dyn DiscoverySettingsStore>,
        scanner: Arc<dyn RepositoryScanner>,
        git: Arc<dyn GitClient>,
        repositories: Arc<dyn RepositoryStore>,
        checkouts: Arc<dyn CheckoutStore>,
        clock: Arc<dyn Clock>,
        config: DiscoveryConfig,
    ) -> Self {
        let config = DiscoveryConfig {
            max_concurrent_inspections: config.max_concurrent_inspections.max(1),
        };
        Self {
            inner: Arc::new(Inner {
                settings,
                scanner,
                git,
                repositories,
                checkouts,
                clock,
                config,
            }),
        }
    }

    // ---------- settings (blocking; quick) ----------

    pub fn list_roots(&self) -> ApplicationResult<Vec<DiscoveryRoot>> {
        Ok(self.inner.settings.list_roots()?)
    }

    pub fn add_root(&self, path: &Path) -> ApplicationResult<DiscoveryRoot> {
        let root = DiscoveryRoot::new(path, self.inner.clock.now())?;
        self.inner.settings.add_root(&root)?;
        Ok(root)
    }

    pub fn remove_root(&self, path: &Path) -> ApplicationResult<()> {
        Ok(self.inner.settings.remove_root(path)?)
    }

    pub fn list_exclusions(&self) -> ApplicationResult<Vec<DiscoveryExclusion>> {
        Ok(self.inner.settings.list_exclusions()?)
    }

    pub fn add_exclusion(&self, path: &Path) -> ApplicationResult<DiscoveryExclusion> {
        let exclusion = DiscoveryExclusion::new(path, self.inner.clock.now())?;
        self.inner.settings.add_exclusion(&exclusion)?;
        Ok(exclusion)
    }

    pub fn remove_exclusion(&self, path: &Path) -> ApplicationResult<()> {
        Ok(self.inner.settings.remove_exclusion(path)?)
    }

    // ---------- discovery ----------

    /// Scans the configured roots and registers repositories not yet known.
    ///
    /// Known repositories are only marked as seen: they cost no Git process.
    /// New ones are inspected with bounded concurrency. Cancelling via
    /// `cancel` stops the scan and inspections; whatever was already
    /// registered stays registered.
    pub async fn scan_and_register(
        &self,
        cancel: CancelToken,
    ) -> ApplicationResult<DiscoveryReport> {
        let inner = Arc::clone(&self.inner);
        let (roots, exclusions, known) = blocking(move || -> ApplicationResult<_> {
            Ok((
                inner.settings.list_roots()?,
                inner.settings.list_exclusions()?,
                inner.checkouts.list_checkouts()?,
            ))
        })
        .await??;

        let mut report = DiscoveryReport {
            roots_scanned: roots.len(),
            ..DiscoveryReport::default()
        };
        if roots.is_empty() {
            return Ok(report);
        }

        let request = ScanRequest {
            roots: roots.into_iter().map(|r| r.path).collect(),
            excluded: exclusions.into_iter().map(|e| e.path).collect(),
        };
        let scan = {
            let (inner, cancel) = (Arc::clone(&self.inner), cancel.clone());
            blocking(move || inner.scanner.scan(&request, &cancel)).await?
        };
        report.repositories_found = scan.repositories.len();
        report.truncated = scan.truncated;
        report.cancelled = scan.cancelled || cancel.is_cancelled();
        report
            .issues
            .extend(scan.issues.into_iter().map(|issue| DiscoveryIssue {
                path: issue.path,
                kind: DiscoveryIssueKind::Scan(issue.kind),
            }));
        if report.cancelled {
            return Ok(report);
        }

        let known_ids: HashMap<&Path, LocalCheckoutId> =
            known.iter().map(|c| (c.path.as_path(), c.id)).collect();
        let mut seen_ids = Vec::new();
        let mut new_paths = Vec::new();
        for path in scan.repositories {
            match known_ids.get(path.as_path()) {
                Some(id) => seen_ids.push(*id),
                None => new_paths.push(path),
            }
        }
        report.already_known = seen_ids.len();

        let inspected = self.inspect_remotes(new_paths, &cancel).await;
        if cancel.is_cancelled() {
            report.cancelled = true;
        }

        let inner = Arc::clone(&self.inner);
        let now = self.inner.clock.now();
        let persisted = blocking(move || {
            if let Err(error) = inner.checkouts.touch_checkouts(&seen_ids, now) {
                tracing::warn!(%error, "could not update last-seen times");
            }
            let mut added = Vec::new();
            let mut issues = Vec::new();
            for (path, remotes) in inspected {
                match remotes {
                    Ok(remotes) => match inner.register(&path, &remotes) {
                        Ok(entry) => added.push(entry),
                        Err(error) => {
                            tracing::warn!(%error, "could not register a discovered repository");
                            issues.push(DiscoveryIssue {
                                path,
                                kind: DiscoveryIssueKind::Storage,
                            });
                        }
                    },
                    Err(error) => {
                        issues.push(DiscoveryIssue {
                            path,
                            kind: DiscoveryIssueKind::Git(error),
                        });
                    }
                }
            }
            (added, issues)
        })
        .await?;
        report.added = persisted.0;
        report.issues.extend(persisted.1);
        Ok(report)
    }

    /// Registers one repository the user picked by hand. Any folder inside a
    /// working tree is accepted; the checkout is recorded at the tree's root.
    pub async fn register_manually(&self, path: &Path) -> ApplicationResult<DiscoveredCheckout> {
        let root = self.inner.git.locate_work_tree(path).await?;

        let inner = Arc::clone(&self.inner);
        let lookup = root.clone();
        let exists = blocking(move || inner.checkouts.find_checkout_by_path(&lookup)).await??;
        if exists.is_some() {
            return Err(ApplicationError::Conflict {
                reason: "this repository is already registered",
            });
        }

        let remotes = self.inner.git.remotes(&root).await?;
        let inner = Arc::clone(&self.inner);
        blocking(move || inner.register(&root, &remotes)).await?
    }

    /// Checks every registered checkout against the filesystem.
    pub async fn check_checkouts(&self) -> ApplicationResult<Vec<CheckoutHealth>> {
        let inner = Arc::clone(&self.inner);
        blocking(move || -> ApplicationResult<_> {
            Ok(inner
                .checkouts
                .list_checkouts()?
                .into_iter()
                .map(|checkout| {
                    let state = inner.scanner.probe(&checkout.path);
                    CheckoutHealth { checkout, state }
                })
                .collect())
        })
        .await?
    }

    /// Reads the remotes of each path concurrently, at most
    /// `max_concurrent_inspections` at a time. Results are sorted by path.
    async fn inspect_remotes(
        &self,
        paths: Vec<PathBuf>,
        cancel: &CancelToken,
    ) -> Vec<(PathBuf, Result<Vec<GitRemote>, GitError>)> {
        let permits = Arc::new(Semaphore::new(self.inner.config.max_concurrent_inspections));
        let mut tasks = JoinSet::new();
        for path in paths {
            let (git, permits, cancel) = (
                Arc::clone(&self.inner.git),
                Arc::clone(&permits),
                cancel.clone(),
            );
            tasks.spawn(async move {
                let _permit = permits.acquire_owned().await.ok()?;
                if cancel.is_cancelled() {
                    return None;
                }
                let remotes = git.remotes(&path).await;
                Some((path, remotes))
            });
        }

        let mut results = Vec::new();
        while let Some(joined) = tasks.join_next().await {
            match joined {
                Ok(Some(result)) => results.push(result),
                Ok(None) => {}
                Err(error) => tracing::error!(%error, "inspection task failed"),
            }
        }
        results.sort_by(|a, b| a.0.cmp(&b.0));
        results
    }
}

impl Inner {
    /// Stores a checkout, joining it to an existing repository when its
    /// remote is already known, otherwise creating a repository record.
    fn register(
        &self,
        path: &Path,
        remotes: &[GitRemote],
    ) -> ApplicationResult<DiscoveredCheckout> {
        let now = self.clock.now();
        let github = choose_primary_remote(remotes)
            .and_then(|remote| remote.fetch_url.as_deref())
            .and_then(GitHubRef::parse_remote);

        let existing = match &github {
            Some(reference) => self.repositories.find_repository_by_remote(
                Provider::GitHub,
                &reference.owner,
                &reference.name,
            )?,
            None => None,
        };
        let (repository, repository_created) = match existing {
            Some(repository) => (repository, false),
            None => (new_repository(path, github.as_ref(), now), true),
        };

        let mut checkout = LocalCheckout::new(path, now)?;
        checkout.repository_id = Some(repository.id);
        self.checkouts
            .register_checkout(repository_created.then_some(&repository), &checkout)
            .map_err(|error| match error {
                StoreError::Conflict { .. } => ApplicationError::Conflict {
                    reason: "this repository is already registered",
                },
                other => other.into(),
            })?;
        Ok(DiscoveredCheckout {
            checkout,
            repository,
            repository_created,
        })
    }
}

fn new_repository(path: &Path, github: Option<&GitHubRef>, now: Timestamp) -> Repository {
    match github {
        Some(reference) => {
            let name =
                RepositoryName::new(&reference.name).unwrap_or_else(|_| name_from_path(path));
            let mut repository = Repository::new_local(name, "", now);
            repository.remote = Some(RemoteRepository {
                provider: Provider::GitHub,
                remote_id: None,
                owner: reference.owner.clone(),
                url: Some(reference.canonical_url()),
                visibility: None,
                default_branch: None,
                last_synced_at: None,
            });
            repository
        }
        None => Repository::new_local(name_from_path(path), "", now),
    }
}

/// Runs blocking work on Tokio's blocking pool.
async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> T + Send + 'static,
) -> ApplicationResult<T> {
    tokio::task::spawn_blocking(work)
        .await
        .map_err(|error| ApplicationError::Unavailable {
            resource: "background task",
            source: Box::new(error),
        })
}
