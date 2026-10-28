use std::path::PathBuf;

use super::CommitId;
use crate::common::Timestamp;

/// One row of history: enough to draw the graph and a list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommitSummary {
    pub id: CommitId,
    /// First parent first. Empty for a root commit.
    pub parents: Vec<CommitId>,
    pub author_name: String,
    pub authored_at: Timestamp,
    pub committed_at: Timestamp,
    pub subject: String,
}

impl CommitSummary {
    #[must_use]
    pub fn is_merge(&self) -> bool {
        self.parents.len() > 1
    }
}

/// A person and moment attached to a commit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Signature {
    pub name: String,
    pub email: String,
    pub at: Timestamp,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ChangeStatus {
    Added,
    Modified,
    Deleted,
    Renamed,
    Copied,
    TypeChanged,
    Unmerged,
}

impl ChangeStatus {
    /// Git's one-letter status code.
    #[must_use]
    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            b'A' => Some(Self::Added),
            b'M' => Some(Self::Modified),
            b'D' => Some(Self::Deleted),
            b'R' => Some(Self::Renamed),
            b'C' => Some(Self::Copied),
            b'T' => Some(Self::TypeChanged),
            b'U' => Some(Self::Unmerged),
            _ => None,
        }
    }

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Added => "Added",
            Self::Modified => "Modified",
            Self::Deleted => "Deleted",
            Self::Renamed => "Renamed",
            Self::Copied => "Copied",
            Self::TypeChanged => "Type changed",
            Self::Unmerged => "Conflicted",
        }
    }
}

/// A file touched by a commit, relative to the repository root.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileChange {
    pub path: PathBuf,
    /// The previous path for renames and copies.
    pub old_path: Option<PathBuf>,
    pub status: ChangeStatus,
    /// `None` for binary files, where Git reports no line counts.
    pub additions: Option<u32>,
    pub deletions: Option<u32>,
}

/// Everything about one commit, relative to one chosen parent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommitDetails {
    pub id: CommitId,
    pub parents: Vec<CommitId>,
    pub author: Signature,
    pub committer: Signature,
    /// Full message: subject, blank line, body.
    pub message: String,
    /// The parent the file list was computed against (`None` for a root commit).
    pub compared_to: Option<CommitId>,
    pub files: Vec<FileChange>,
    /// More files changed than were listed.
    pub files_truncated: bool,
}

impl CommitDetails {
    /// Total changed lines over files that report counts.
    #[must_use]
    pub fn line_totals(&self) -> (u64, u64) {
        self.files.iter().fold((0, 0), |(added, removed), file| {
            (
                added + u64::from(file.additions.unwrap_or(0)),
                removed + u64::from(file.deletions.unwrap_or(0)),
            )
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_codes_map_to_statuses() {
        assert_eq!(ChangeStatus::from_code(b'A'), Some(ChangeStatus::Added));
        assert_eq!(ChangeStatus::from_code(b'R'), Some(ChangeStatus::Renamed));
        assert_eq!(ChangeStatus::from_code(b'?'), None);
    }

    #[test]
    fn totals_ignore_binary_files() {
        let file = |additions, deletions| FileChange {
            path: PathBuf::from("f"),
            old_path: None,
            status: ChangeStatus::Modified,
            additions,
            deletions,
        };
        let id = CommitId::parse(&"a".repeat(40)).unwrap();
        let signature = Signature {
            name: "n".into(),
            email: "e".into(),
            at: Timestamp::from_unix_millis(0),
        };
        let details = CommitDetails {
            id,
            parents: vec![],
            author: signature.clone(),
            committer: signature,
            message: String::new(),
            compared_to: None,
            files: vec![
                file(Some(3), Some(1)),
                file(None, None),
                file(Some(2), Some(0)),
            ],
            files_truncated: false,
        };
        assert_eq!(details.line_totals(), (5, 1));
    }
}
