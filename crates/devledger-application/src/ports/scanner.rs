use std::path::{Path, PathBuf};

use crate::cancel::CancelToken;

/// What to search.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ScanRequest {
    pub roots: Vec<PathBuf>,
    /// Directories that must not be entered, wherever they appear below a root.
    pub excluded: Vec<PathBuf>,
}

/// Why part of a scan could not be completed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScanIssueKind {
    RootMissing,
    NotADirectory,
    PermissionDenied,
    Other,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScanIssue {
    pub path: PathBuf,
    pub kind: ScanIssueKind,
}

/// Outcome of a scan. Problems are data, not errors: one unreadable folder
/// must not hide the repositories found elsewhere.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ScanReport {
    /// Working-tree roots, sorted and de-duplicated.
    pub repositories: Vec<PathBuf>,
    pub issues: Vec<ScanIssue>,
    /// A safety limit stopped the scan early.
    pub truncated: bool,
    pub cancelled: bool,
}

/// Whether a registered checkout still looks usable on disk.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CheckoutState {
    Available,
    PathMissing,
    NotARepository,
    Inaccessible,
}

/// Filesystem-level repository discovery. Blocking; call from a worker thread.
pub trait RepositoryScanner: Send + Sync {
    /// Finds Git working trees below the requested roots.
    fn scan(&self, request: &ScanRequest, cancel: &CancelToken) -> ScanReport;

    /// Cheap check that `path` still exists and still contains a repository.
    fn probe(&self, path: &Path) -> CheckoutState;
}
