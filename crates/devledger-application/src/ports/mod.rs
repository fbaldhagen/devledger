//! Interfaces implemented by the infrastructure layer.

mod clock;
mod git;
mod scanner;
mod store;

pub use clock::Clock;
pub use git::{BoxFuture, GitClient, GitError, GitResult};
pub use scanner::{
    CheckoutState, RepositoryScanner, ScanIssue, ScanIssueKind, ScanReport, ScanRequest,
};
pub use store::{
    ArchiveFilter, CheckoutStore, DiscoverySettingsStore, PreferencesStore, ProjectLinkStore,
    ProjectStore, RepositoryStore, StoreError, StoreResult,
};
