//! Git concepts as plain values.
//!
//! These describe what Git reported; they never read from Git themselves.
//! Git remains the authority for local repository state.

mod commit_id;
mod operation;
mod remote;
mod snapshot;
mod status;
mod version;

pub use commit_id::{CommitId, InvalidCommitId};
pub use operation::InProgressOperation;
pub use remote::{GitRemote, choose_primary_remote, redact_url_credentials};
pub use snapshot::{HeadState, RepositorySnapshot};
pub use status::{Divergence, UpstreamState, WorkingTreeStatus};
pub use version::GitVersion;
