//! Git concepts as plain values.
//!
//! These describe what Git reported; they never read from Git themselves.
//! Git remains the authority for local repository state.

mod commit;
mod commit_id;
mod diff;
pub mod graph;
mod operation;
mod refs;
mod remote;
mod snapshot;
mod status;
mod version;
mod working_tree;

pub use commit::{ChangeStatus, CommitDetails, CommitSummary, FileChange, Signature};
pub use commit_id::{CommitId, InvalidCommitId};
pub use diff::{DiffLine, DiffLineKind, DiffPath, DiffSource, FileDiff, Hunk};
pub use operation::InProgressOperation;
pub use refs::{GitRef, RefKind};
pub use remote::{GitRemote, choose_primary_remote, redact_url_credentials};
pub use snapshot::{HeadState, RepositorySnapshot};
pub use status::{Divergence, UpstreamState, WorkingTreeStatus};
pub use version::GitVersion;
pub use working_tree::{BranchComparison, EntryKind, WorkingTreeChanges, WorkingTreeEntry};
