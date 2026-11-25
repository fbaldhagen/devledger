use std::fmt;
use std::time::Duration;

use devledger_domain::common::Timestamp;
use devledger_domain::repositories::{Provider, Repository};

use super::{GitHubError, ListingPage, StoreResult};

/// How the most recent synchronisation of a provider ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SyncOutcome {
    /// Never synchronised.
    Never,
    /// Every page was read.
    Complete,
    /// Reading stopped early; what was read has been applied.
    Partial,
    /// The page limit was reached with more pages remaining.
    Truncated,
    /// Nothing could be read; stored data was left as it was.
    Failed,
}

impl SyncOutcome {
    /// Stable text for persistence.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Never => "never",
            Self::Complete => "complete",
            Self::Partial => "partial",
            Self::Truncated => "truncated",
            Self::Failed => "failed",
        }
    }

    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        [
            Self::Never,
            Self::Complete,
            Self::Partial,
            Self::Truncated,
            Self::Failed,
        ]
        .into_iter()
        .find(|outcome| outcome.as_str() == text)
    }
}

/// Why a synchronisation could not finish, in terms that are safe to store
/// and show.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SyncFailure {
    Unauthorized,
    RateLimited,
    Network,
    InvalidResponse,
    Rejected(u16),
    Other,
}

impl SyncFailure {
    #[must_use]
    pub fn from_error(error: &GitHubError) -> Self {
        match error {
            GitHubError::Unauthorized => Self::Unauthorized,
            GitHubError::RateLimited { .. } => Self::RateLimited,
            GitHubError::Network => Self::Network,
            GitHubError::InvalidResponse => Self::InvalidResponse,
            GitHubError::Rejected(status) => Self::Rejected(*status),
            _ => Self::Other,
        }
    }

    /// Stable text for persistence.
    #[must_use]
    pub fn code(self) -> String {
        match self {
            Self::Unauthorized => "unauthorized".to_owned(),
            Self::RateLimited => "rate_limited".to_owned(),
            Self::Network => "network".to_owned(),
            Self::InvalidResponse => "invalid_response".to_owned(),
            Self::Rejected(status) => format!("rejected:{status}"),
            Self::Other => "other".to_owned(),
        }
    }

    #[must_use]
    pub fn parse(code: &str) -> Option<Self> {
        match code {
            "unauthorized" => Some(Self::Unauthorized),
            "rate_limited" => Some(Self::RateLimited),
            "network" => Some(Self::Network),
            "invalid_response" => Some(Self::InvalidResponse),
            "other" => Some(Self::Other),
            other => other
                .strip_prefix("rejected:")
                .and_then(|status| status.parse().ok())
                .map(Self::Rejected),
        }
    }
}

impl fmt::Display for SyncFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unauthorized => f.write_str("GitHub did not accept the saved sign-in"),
            Self::RateLimited => f.write_str("GitHub asked DevLedger to slow down"),
            Self::Network => f.write_str("GitHub could not be reached"),
            Self::InvalidResponse => f.write_str("GitHub sent a reply DevLedger could not read"),
            Self::Rejected(status) => write!(f, "GitHub refused the request (status {status})"),
            Self::Other => f.write_str("the refresh could not be completed"),
        }
    }
}

/// What is known about the last attempts to synchronise a provider's
/// repository inventory. Provider metadata is a cache; this says how old it is
/// and how far it can be trusted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteSyncState {
    pub provider: Provider,
    /// The account the stored metadata was read for.
    pub account_id: Option<u64>,
    pub last_attempt_at: Option<Timestamp>,
    /// The last time any repositories were read and stored.
    pub last_success_at: Option<Timestamp>,
    /// The last time *every* page was read. Only this says which
    /// repositories are no longer listed.
    pub last_complete_at: Option<Timestamp>,
    pub outcome: SyncOutcome,
    /// Why the last attempt was not complete, when it was not.
    pub failure: Option<SyncFailure>,
    /// GitHub asked not to be contacted before this moment.
    pub retry_not_before: Option<Timestamp>,
    pub repositories_seen: u32,
    pub skipped: u32,
}

impl RemoteSyncState {
    /// The state of a provider that has never been synchronised.
    #[must_use]
    pub fn never(provider: Provider) -> Self {
        Self {
            provider,
            account_id: None,
            last_attempt_at: None,
            last_success_at: None,
            last_complete_at: None,
            outcome: SyncOutcome::Never,
            failure: None,
            retry_not_before: None,
            repositories_seen: 0,
            skipped: 0,
        }
    }

    /// How long GitHub still wants to be left alone, as of `now`.
    #[must_use]
    pub fn wait_remaining(&self, now: Timestamp) -> Option<Duration> {
        let until = self.retry_not_before?;
        let millis = until.unix_millis().checked_sub(now.unix_millis())?;
        u64::try_from(millis)
            .ok()
            .filter(|millis| *millis > 0)
            .map(Duration::from_millis)
    }
}

/// Everything one successful read of the remote inventory changes, applied
/// together or not at all.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListingUpdate {
    pub provider: Provider,
    pub insert: Vec<Repository>,
    pub update: Vec<Repository>,
    /// Replaces the stored page cache.
    pub pages: Vec<ListingPage>,
    pub state: RemoteSyncState,
}

/// Persistence of the remote inventory's cache and synchronisation state.
pub trait RemoteInventoryStore: Send + Sync {
    fn load_sync_state(&self, provider: Provider) -> StoreResult<RemoteSyncState>;

    /// Pages cached for `account_id`; empty when they belong to another
    /// account, were never stored, or cannot be read.
    fn load_listing_pages(
        &self,
        provider: Provider,
        account_id: u64,
    ) -> StoreResult<Vec<ListingPage>>;

    /// Inserts and updates repositories, replaces the page cache and stores
    /// the state in one transaction.
    fn apply_listing(&self, update: &ListingUpdate) -> StoreResult<()>;

    /// Stores the state alone (an attempt that read nothing).
    fn save_sync_state(&self, state: &RemoteSyncState) -> StoreResult<()>;

    /// Forgets cached pages and the account they belong to (on sign-out).
    /// Repositories already inventoried are kept.
    fn clear_listing_cache(&self, provider: Provider) -> StoreResult<()>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn outcomes_and_failures_round_trip_through_text() {
        for outcome in [
            SyncOutcome::Never,
            SyncOutcome::Complete,
            SyncOutcome::Partial,
            SyncOutcome::Truncated,
            SyncOutcome::Failed,
        ] {
            assert_eq!(SyncOutcome::parse(outcome.as_str()), Some(outcome));
        }
        for failure in [
            SyncFailure::Unauthorized,
            SyncFailure::RateLimited,
            SyncFailure::Network,
            SyncFailure::InvalidResponse,
            SyncFailure::Rejected(418),
            SyncFailure::Other,
        ] {
            assert_eq!(SyncFailure::parse(&failure.code()), Some(failure));
        }
        assert_eq!(SyncOutcome::parse("nope"), None);
        assert_eq!(SyncFailure::parse("rejected:x"), None);
    }

    #[test]
    fn the_wait_counts_down_and_ends() {
        let mut state = RemoteSyncState::never(Provider::GitHub);
        let now = Timestamp::from_unix_millis(10_000);
        assert_eq!(state.wait_remaining(now), None);

        state.retry_not_before = Some(Timestamp::from_unix_millis(70_000));
        assert_eq!(state.wait_remaining(now), Some(Duration::from_secs(60)));
        assert_eq!(
            state.wait_remaining(Timestamp::from_unix_millis(70_000)),
            None
        );
        assert_eq!(
            state.wait_remaining(Timestamp::from_unix_millis(99_000)),
            None
        );
    }
}
