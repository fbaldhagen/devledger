//! Interfaces implemented by the infrastructure layer.

mod clock;
mod git;
mod history;
mod scanner;
mod store;

pub use clock::Clock;
pub use git::{BoxFuture, GitClient, GitError, GitResult};
pub use history::{GitHistory, HistorySelection, LogRequest, MAX_LOG_REQUEST, ParentChoice};
pub use scanner::{
    CheckoutState, RepositoryScanner, ScanIssue, ScanIssueKind, ScanReport, ScanRequest,
};
pub use store::{
    ArchiveFilter, CheckoutStore, DiscoverySettingsStore, PreferencesStore, ProjectLinkStore,
    ProjectStore, RepositoryStore, StoreError, StoreResult,
};
