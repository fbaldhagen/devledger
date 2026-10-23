use crate::projects::ProjectId;
use crate::repositories::RepositoryId;

/// Association between a project and a repository.
///
/// A repository can belong to several projects and a project can contain
/// several repositories.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectRepositoryLink {
    pub project_id: ProjectId,
    pub repository_id: RepositoryId,
    /// Free-form label such as "frontend" or "infrastructure".
    pub role: Option<String>,
    /// Display order within the project (ascending).
    pub position: u32,
}
