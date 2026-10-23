//! Project concepts.

mod link;
mod name;
mod project;

pub use link::ProjectRepositoryLink;
pub use name::{MAX_PROJECT_NAME_LEN, ProjectName};
pub use project::{Project, ProjectId};
