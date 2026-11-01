use std::path::Path;

use devledger_domain::git::{
    BranchComparison, CommitDetails, CommitId, CommitSummary, DiffSource, FileChange, FileDiff,
    GitRef, WorkingTreeChanges,
};

use super::{BoxFuture, GitResult};

/// The most commits any single `log` request may ask for. Adapters must honour
/// at least this many; the history service never asks for more. It exceeds the
/// largest page by one because the service requests one extra commit to learn
/// whether more history exists.
pub const MAX_LOG_REQUEST: usize = 10_000;

/// Which commits a history listing covers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HistorySelection {
    /// Every local branch, remote-tracking branch and tag; optionally HEAD too
    /// (needed when HEAD is detached at a commit no ref reaches).
    AllRefs { include_head: bool },
    /// Everything reachable from one fully qualified ref (`refs/heads/main`).
    Ref(String),
}

/// One page of history, in topological order (children before parents).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogRequest {
    pub selection: HistorySelection,
    pub skip: usize,
    pub limit: usize,
}

/// Which parent of a merge commit to compare against.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ParentChoice {
    #[default]
    First,
    /// Zero-based index into the commit's parents.
    Nth(usize),
}

/// Read-only access to repository history.
///
/// Implementations must never modify the repository, run repository-configured
/// programs, or contact a remote.
pub trait GitHistory: Send + Sync {
    /// Local branches, remote-tracking branches and tags, sorted by kind then name.
    fn refs<'a>(&'a self, repo: &'a Path) -> BoxFuture<'a, GitResult<Vec<GitRef>>>;

    fn log<'a>(
        &'a self,
        repo: &'a Path,
        request: &'a LogRequest,
    ) -> BoxFuture<'a, GitResult<Vec<CommitSummary>>>;

    fn commit_details<'a>(
        &'a self,
        repo: &'a Path,
        id: &'a CommitId,
        parent: ParentChoice,
    ) -> BoxFuture<'a, GitResult<CommitDetails>>;

    /// The diff of one file. Renames and copies are addressed by both paths,
    /// so `file` is the whole change, not just a name.
    fn file_diff<'a>(
        &'a self,
        repo: &'a Path,
        source: &'a DiffSource,
        file: &'a FileChange,
    ) -> BoxFuture<'a, GitResult<FileDiff>>;

    /// Each changed path in the working tree and index, one entry per kind.
    fn working_tree<'a>(&'a self, repo: &'a Path) -> BoxFuture<'a, GitResult<WorkingTreeChanges>>;

    /// Commits each fully qualified ref has that the other lacks.
    fn compare<'a>(
        &'a self,
        repo: &'a Path,
        left: &'a str,
        right: &'a str,
    ) -> BoxFuture<'a, GitResult<BranchComparison>>;
}
