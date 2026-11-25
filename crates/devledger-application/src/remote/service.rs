use std::fmt;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use devledger_domain::common::Timestamp;
use devledger_domain::repositories::Provider;

use super::plan::plan;
use crate::blocking::blocking;
use crate::error::{ApplicationError, ApplicationResult};
use crate::github::GitHubAccountService;
use crate::ports::{
    Clock, GitHubApi, GitHubError, ListingStatus, ListingUpdate, RemoteInventoryStore,
    RemoteSyncState, RepositoryStore, SyncFailure, SyncOutcome,
};

/// How long to leave GitHub alone after a rate limit that named no wait.
const DEFAULT_BACKOFF: Duration = Duration::from_secs(60);

/// What one refresh did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RefreshReport {
    pub outcome: SyncOutcome,
    /// Why it did not complete, when it did not.
    pub failure: Option<SyncFailure>,
    /// Repositories GitHub listed.
    pub repositories_seen: usize,
    /// Repositories that had no record before.
    pub added: usize,
    /// Existing records whose details changed.
    pub changed: usize,
    /// Entries GitHub sent that DevLedger could not understand.
    pub skipped: usize,
    pub pages_read: usize,
    /// Pages GitHub confirmed unchanged without resending them.
    pub pages_unchanged: usize,
}

/// Use cases for the remote (GitHub) repository inventory.
#[derive(Clone)]
pub struct RemoteInventoryService {
    inner: Arc<Inner>,
}

struct Inner {
    accounts: GitHubAccountService,
    api: Arc<dyn GitHubApi>,
    repositories: Arc<dyn RepositoryStore>,
    store: Arc<dyn RemoteInventoryStore>,
    clock: Arc<dyn Clock>,
    running: AtomicBool,
}

impl fmt::Debug for RemoteInventoryService {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RemoteInventoryService")
            .finish_non_exhaustive()
    }
}

/// Marks a refresh as running until dropped, including when the future that
/// holds it is dropped (cancellation).
struct RunGuard(Arc<Inner>);

impl Drop for RunGuard {
    fn drop(&mut self) {
        self.0.running.store(false, Ordering::SeqCst);
    }
}

impl RemoteInventoryService {
    #[must_use]
    pub fn new(
        accounts: GitHubAccountService,
        api: Arc<dyn GitHubApi>,
        repositories: Arc<dyn RepositoryStore>,
        store: Arc<dyn RemoteInventoryStore>,
        clock: Arc<dyn Clock>,
    ) -> Self {
        Self {
            inner: Arc::new(Inner {
                accounts,
                api,
                repositories,
                store,
                clock,
                running: AtomicBool::new(false),
            }),
        }
    }

    /// How the last attempts to refresh went. Blocking (reads the database).
    pub fn state(&self) -> ApplicationResult<RemoteSyncState> {
        Ok(self.inner.store.load_sync_state(Provider::GitHub)?)
    }

    /// Whether a refresh is running right now.
    #[must_use]
    pub fn is_refreshing(&self) -> bool {
        self.inner.running.load(Ordering::SeqCst)
    }

    /// Forgets cached pages (after signing out). Repositories already
    /// inventoried are kept. Blocking.
    pub fn forget_cache(&self) -> ApplicationResult<()> {
        Ok(self.inner.store.clear_listing_cache(Provider::GitHub)?)
    }

    /// Reads the repositories the signed-in account can access and brings the
    /// inventory up to date.
    ///
    /// - At most one refresh runs at a time; another is refused, not queued.
    /// - While GitHub has asked to be left alone, nothing is sent.
    /// - A listing that stops early is still applied (what was read is
    ///   valid) and reported as partial. Repositories are never removed:
    ///   one GitHub no longer lists keeps an older "last seen" time.
    /// - Dropping the future cancels the request; nothing is stored until
    ///   the listing is in hand, and then everything is stored together.
    pub async fn refresh(&self) -> ApplicationResult<RefreshReport> {
        let inner = &self.inner;
        if inner
            .running
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .is_err()
        {
            return Err(ApplicationError::Conflict {
                reason: "a refresh is already running",
            });
        }
        let _running = RunGuard(Arc::clone(inner));

        let session = inner
            .accounts
            .session()
            .await?
            .ok_or(ApplicationError::Conflict {
                reason: "sign in to GitHub first",
            })?;

        let load = Arc::clone(inner);
        let account_id = session.account_id;
        let (state, cached, existing) = blocking(move || -> ApplicationResult<_> {
            let state = load.store.load_sync_state(Provider::GitHub)?;
            let cached = load
                .store
                .load_listing_pages(Provider::GitHub, account_id)?;
            let existing = load.repositories.list_repositories()?;
            Ok((state, cached, existing))
        })
        .await??;

        // Honour a rate limit GitHub announced earlier, without asking again.
        if let Some(wait) = state.wait_remaining(inner.clock.now()) {
            return Err(GitHubError::RateLimited {
                retry_after: Some(wait),
            }
            .into());
        }

        let attempted_at = inner.clock.now();
        let listing = match inner.api.list_repositories(&session.token, &cached).await {
            Ok(listing) => listing,
            Err(error) => {
                let mut failed = state;
                failed.last_attempt_at = Some(attempted_at);
                failed.outcome = SyncOutcome::Failed;
                failed.failure = Some(SyncFailure::from_error(&error));
                failed.retry_not_before = backoff_until(&error, attempted_at);
                let save = Arc::clone(inner);
                blocking(move || save.store.save_sync_state(&failed)).await??;
                return Err(error.into());
            }
        };

        let now = inner.clock.now();
        let seen = listing.repositories();
        let plan = plan(&existing, &seen, now);

        let new_state = state_after(
            &state,
            &listing.status,
            account_id,
            attempted_at,
            now,
            (seen.len(), listing.skipped()),
        );
        let outcome = new_state.outcome;
        let failure = new_state.failure;

        let report = RefreshReport {
            outcome,
            failure,
            repositories_seen: seen.len(),
            added: plan.insert.len(),
            changed: plan.changed,
            skipped: listing.skipped(),
            pages_read: listing.pages.len(),
            pages_unchanged: listing.pages.iter().filter(|page| page.revalidated).count(),
        };
        let update = ListingUpdate {
            provider: Provider::GitHub,
            insert: plan.insert,
            update: plan.update,
            pages: listing.pages,
            state: new_state,
        };
        let save = Arc::clone(inner);
        blocking(move || save.store.apply_listing(&update)).await??;
        Ok(report)
    }
}

/// When GitHub may be asked again after `error`, if it said to wait.
fn backoff_until(error: &GitHubError, now: Timestamp) -> Option<Timestamp> {
    let GitHubError::RateLimited { retry_after } = error else {
        return None;
    };
    let wait = retry_after.unwrap_or(DEFAULT_BACKOFF);
    let millis = i64::try_from(wait.as_millis()).unwrap_or(i64::MAX);
    Some(Timestamp::from_unix_millis(
        now.unix_millis().saturating_add(millis),
    ))
}

/// The state after a listing that read at least one page.
fn state_after(
    previous: &RemoteSyncState,
    status: &ListingStatus,
    account_id: u64,
    attempted_at: Timestamp,
    now: Timestamp,
    (seen, skipped): (usize, usize),
) -> RemoteSyncState {
    let (outcome, failure, retry_not_before) = match status {
        ListingStatus::Complete => (SyncOutcome::Complete, None, None),
        ListingStatus::Truncated => (SyncOutcome::Truncated, None, None),
        ListingStatus::Partial { error } => (
            SyncOutcome::Partial,
            Some(SyncFailure::from_error(error)),
            backoff_until(error, now),
        ),
    };
    // A complete read for another account says nothing about this one.
    let last_complete_at = if outcome == SyncOutcome::Complete {
        Some(now)
    } else if previous.account_id == Some(account_id) {
        previous.last_complete_at
    } else {
        None
    };
    RemoteSyncState {
        provider: Provider::GitHub,
        account_id: Some(account_id),
        last_attempt_at: Some(attempted_at),
        last_success_at: Some(now),
        last_complete_at,
        outcome,
        failure,
        retry_not_before,
        repositories_seen: u32::try_from(seen).unwrap_or(u32::MAX),
        skipped: u32::try_from(skipped).unwrap_or(u32::MAX),
    }
}
