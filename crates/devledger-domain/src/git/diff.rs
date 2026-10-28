use std::path::PathBuf;

use super::CommitId;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiffLineKind {
    Context,
    Added,
    Removed,
    /// `\ No newline at end of file`
    NoNewline,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiffLine {
    pub kind: DiffLineKind,
    pub old_number: Option<u32>,
    pub new_number: Option<u32>,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hunk {
    /// The full `@@ -a,b +c,d @@ section` line.
    pub header: String,
    pub lines: Vec<DiffLine>,
}

/// The diff of one file.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FileDiff {
    /// Lines such as `rename from ...` or `new file mode ...`.
    pub notes: Vec<String>,
    pub hunks: Vec<Hunk>,
    pub is_binary: bool,
    /// Output was cut at a size limit.
    pub truncated: bool,
}

/// Where a diff comes from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DiffSource {
    /// A commit compared with one of its parents (`None` = root commit).
    Commit {
        id: CommitId,
        parent: Option<CommitId>,
    },
    /// Index compared with HEAD.
    Staged,
    /// Working tree compared with the index.
    Unstaged,
}

/// A path whose diff is requested, relative to the repository root.
pub type DiffPath = PathBuf;
