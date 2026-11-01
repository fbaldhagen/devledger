use std::fmt;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use devledger_domain::git::{
    BranchComparison, CommitDetails, CommitId, CommitSummary, DiffSource, FileChange, FileDiff,
    GitRef, WorkingTreeChanges,
};

use crate::error::ApplicationResult;
use crate::ports::{
    GitError, GitHistory, HistorySelection, LogRequest, MAX_LOG_REQUEST, ParentChoice,
};

/// Commits fetched per page when Git answers quickly. Large enough to feel
/// instant, small enough that a page is parsed and laid out in milliseconds.
pub const PAGE_SIZE: usize = 500;

/// Upper bound for adaptive paging (and the adapter's own hard cap).
pub const MAX_PAGE_SIZE: usize = 5_000;

// A full page plus the one-commit "is there more?" probe must be a legal
// request, or the last full page would be mistaken for the end of history.
const _: () = assert!(MAX_PAGE_SIZE < MAX_LOG_REQUEST);

/// A page slower than this suggests Git is re-walking history (no
/// commit-graph file); the next page is made larger to amortise the walk.
const SLOW_PAGE: Duration = Duration::from_millis(150);
/// A page faster than this lets the size shrink back toward [`PAGE_SIZE`].
const FAST_PAGE: Duration = Duration::from_millis(60);

/// Chooses how many commits to request next, from how long the last page took.
///
/// Measured on a 120,000-commit repository: with a commit-graph file a page
/// takes 12-180 ms; without one every page costs about 0.8 s regardless of
/// size, so fewer, larger pages are far cheaper overall. DevLedger never
/// writes to repositories, so it adapts instead of creating the file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PageSizer {
    limit: usize,
}

impl Default for PageSizer {
    fn default() -> Self {
        Self { limit: PAGE_SIZE }
    }
}

impl PageSizer {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Commits to request for the next page.
    #[must_use]
    pub fn limit(&self) -> usize {
        self.limit
    }

    /// Records how long the last page took.
    pub fn record(&mut self, elapsed: Duration) {
        if elapsed >= SLOW_PAGE {
            self.limit = (self.limit * 4).min(MAX_PAGE_SIZE);
        } else if elapsed <= FAST_PAGE {
            self.limit = (self.limit / 2).max(PAGE_SIZE);
        }
    }
}

/// One page of history.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HistoryPage {
    pub commits: Vec<CommitSummary>,
    /// More commits exist beyond this page.
    pub has_more: bool,
}

/// Use cases for exploring a repository's history.
#[derive(Clone)]
pub struct HistoryService {
    git: Arc<dyn GitHistory>,
}

impl fmt::Debug for HistoryService {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("HistoryService").finish_non_exhaustive()
    }
}

impl HistoryService {
    #[must_use]
    pub fn new(git: Arc<dyn GitHistory>) -> Self {
        Self { git }
    }

    pub async fn refs(&self, repo: &Path) -> ApplicationResult<Vec<GitRef>> {
        Ok(self.git.refs(repo).await?)
    }

    /// The next page of history after `skip` commits already loaded, of at
    /// most `limit` commits (use [`PageSizer`] to choose it).
    ///
    /// Asks for one extra commit to learn whether more pages exist, without a
    /// separate (and expensive) count of the whole history.
    pub async fn page(
        &self,
        repo: &Path,
        selection: HistorySelection,
        skip: usize,
        limit: usize,
    ) -> ApplicationResult<HistoryPage> {
        let limit = limit.clamp(1, MAX_PAGE_SIZE);
        if let HistorySelection::Ref(name) = &selection {
            validate_ref_name(name)?;
        }
        let request = LogRequest {
            selection,
            skip,
            limit: limit + 1,
        };
        let mut commits = self.git.log(repo, &request).await?;
        let has_more = commits.len() > limit;
        commits.truncate(limit);
        Ok(HistoryPage { commits, has_more })
    }

    /// Details of a commit, with its file list compared against one parent.
    pub async fn commit_details(
        &self,
        repo: &Path,
        id: &CommitId,
        parent: ParentChoice,
    ) -> ApplicationResult<CommitDetails> {
        Ok(self.git.commit_details(repo, id, parent).await?)
    }

    pub async fn file_diff(
        &self,
        repo: &Path,
        source: &DiffSource,
        file: &FileChange,
    ) -> ApplicationResult<FileDiff> {
        Ok(self.git.file_diff(repo, source, file).await?)
    }

    pub async fn working_tree(&self, repo: &Path) -> ApplicationResult<WorkingTreeChanges> {
        Ok(self.git.working_tree(repo).await?)
    }

    /// How two refs differ, for example a branch and its upstream.
    pub async fn compare(
        &self,
        repo: &Path,
        left: &str,
        right: &str,
    ) -> ApplicationResult<BranchComparison> {
        validate_ref_name(left)?;
        validate_ref_name(right)?;
        Ok(self.git.compare(repo, left, right).await?)
    }
}

/// Accepts only fully qualified ref names (`refs/...`) free of anything Git
/// could mistake for an option or a revision expression.
fn validate_ref_name(name: &str) -> Result<(), GitError> {
    let acceptable = name.starts_with("refs/")
        && !name.contains("..")
        && !name.contains('@')
        && !name
            .chars()
            .any(|c| c.is_control() || c.is_whitespace() || "~^:?*[\\".contains(c));
    if acceptable {
        Ok(())
    } else {
        Err(GitError::InvalidRequest)
    }
}

#[cfg(test)]
pub(super) fn is_valid_ref_name(name: &str) -> bool {
    validate_ref_name(name).is_ok()
}
