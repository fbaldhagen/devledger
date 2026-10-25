use std::path::PathBuf;

use super::{CommitId, GitRemote, InProgressOperation, UpstreamState, WorkingTreeStatus};

/// What HEAD points at.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HeadState {
    /// On a branch with at least one commit.
    Branch { name: String, commit: CommitId },
    /// On a branch that has no commits yet (a freshly initialised repository).
    Unborn { branch: String },
    /// Not on any branch.
    Detached { commit: CommitId },
}

/// A point-in-time reading of a local repository.
///
/// Snapshots are observations, never persisted as authoritative state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepositorySnapshot {
    /// Top level of the working tree.
    pub root: PathBuf,
    pub head: HeadState,
    pub upstream: UpstreamState,
    pub working_tree: WorkingTreeStatus,
    pub operation: Option<InProgressOperation>,
    pub remotes: Vec<GitRemote>,
    pub is_shallow: bool,
}
