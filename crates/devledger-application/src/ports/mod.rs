//! Interfaces implemented by the infrastructure layer.

mod clock;
mod credentials;
mod decision_store;
mod export;
mod git;
mod github_api;
mod github_auth;
mod history;
mod journal_store;
mod kanban_store;
mod next_action_store;
mod remote_store;
mod scanner;
mod search_store;
mod store;

pub use clock::Clock;
pub use credentials::{
    CredentialError, CredentialResult, CredentialStore, EmptyToken, SecretToken, StorageKind,
};
pub use decision_store::{DecisionStore, DecisionSummary, RecentDecision};
pub use export::{
    DatabaseBackup, ExportBundle, ExportError, ExportFile, ExportSnapshot, ExportStore,
    ExportWriter,
};
pub use git::{BoxFuture, GitClient, GitError, GitFetch, GitResult};
pub use github_api::{
    GitHubApi, ListingPage, ListingStatus, RateLimit, RemoteRepositoryInfo, RepositoryListing,
};
pub use github_auth::{
    DeviceCode, DevicePoll, GitHubAccountInfo, GitHubAuthApi, GitHubError, GitHubResult,
};
pub use history::{GitHistory, HistorySelection, LogRequest, MAX_LOG_REQUEST, ParentChoice};
pub use journal_store::{EntrySummary, JournalStore, MAX_NOTES_PER_COMMIT, TagCount};
pub use kanban_store::KanbanStore;
pub use next_action_store::{ActionScope, NextActionStore};
pub use remote_store::{
    ListingUpdate, RemoteInventoryStore, RemoteSyncState, SyncFailure, SyncOutcome,
};
pub use scanner::{
    CheckoutState, RepositoryScanner, ScanIssue, ScanIssueKind, ScanReport, ScanRequest,
};
pub use search_store::{SearchHit, SearchKind, SearchStore, SearchTarget};
pub use store::{
    ArchiveFilter, CheckoutStore, DiscoverySettingsStore, PreferencesStore, ProjectLinkStore,
    ProjectStore, RepositoryStore, StoreError, StoreResult,
};
