use std::path::PathBuf;

use super::ChangeStatus;

/// Which part of the working state an entry belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum EntryKind {
    Staged,
    Unstaged,
    Untracked,
    Conflicted,
}

/// One changed path. A file with both staged and unstaged edits appears
/// twice, once per kind.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkingTreeEntry {
    pub path: PathBuf,
    pub kind: EntryKind,
    /// `None` for untracked files.
    pub status: Option<ChangeStatus>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WorkingTreeChanges {
    pub entries: Vec<WorkingTreeEntry>,
    pub truncated: bool,
}

/// How many commits two revisions have that the other lacks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BranchComparison {
    pub left_only: u32,
    pub right_only: u32,
}
