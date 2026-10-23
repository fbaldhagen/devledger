use crate::common::{Id, Timestamp};
use crate::projects::ProjectName;
use crate::repositories::RepositoryId;

pub type ProjectId = Id<Project>;

/// A user-facing grouping of zero or more repositories.
///
/// Which repositories belong to a project is expressed by
/// [`ProjectRepositoryLink`](super::ProjectRepositoryLink); this type only
/// records which one (if any) is primary. The rule that the primary
/// repository must be linked is enforced by the application layer and by the
/// database.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Project {
    pub id: ProjectId,
    pub name: ProjectName,
    pub description: String,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
    pub archived_at: Option<Timestamp>,
    pub primary_repository: Option<RepositoryId>,
}

impl Project {
    #[must_use]
    pub fn new(name: ProjectName, description: impl Into<String>, now: Timestamp) -> Self {
        Self {
            id: ProjectId::generate(),
            name,
            description: description.into(),
            created_at: now,
            updated_at: now,
            archived_at: None,
            primary_repository: None,
        }
    }

    pub fn rename(&mut self, name: ProjectName, now: Timestamp) {
        self.name = name;
        self.updated_at = now;
    }

    pub fn set_description(&mut self, description: impl Into<String>, now: Timestamp) {
        self.description = description.into();
        self.updated_at = now;
    }

    pub fn set_primary_repository(&mut self, repository: Option<RepositoryId>, now: Timestamp) {
        self.primary_repository = repository;
        self.updated_at = now;
    }

    /// Archives the project. Archiving an archived project changes nothing.
    pub fn archive(&mut self, now: Timestamp) {
        if self.archived_at.is_none() {
            self.archived_at = Some(now);
            self.updated_at = now;
        }
    }

    /// Restores an archived project. Restoring an active project changes nothing.
    pub fn unarchive(&mut self, now: Timestamp) {
        if self.archived_at.take().is_some() {
            self.updated_at = now;
        }
    }

    #[must_use]
    pub fn is_archived(&self) -> bool {
        self.archived_at.is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(millis: i64) -> Timestamp {
        Timestamp::from_unix_millis(millis)
    }

    fn project() -> Project {
        Project::new(ProjectName::new("Ledger").unwrap(), "desc", at(10))
    }

    #[test]
    fn new_project_is_active_with_matching_timestamps() {
        let p = project();
        assert_eq!(p.created_at, at(10));
        assert_eq!(p.updated_at, at(10));
        assert!(!p.is_archived());
        assert_eq!(p.primary_repository, None);
    }

    #[test]
    fn archive_is_idempotent_and_keeps_first_timestamp() {
        let mut p = project();
        p.archive(at(20));
        p.archive(at(30));
        assert_eq!(p.archived_at, Some(at(20)));
        assert_eq!(p.updated_at, at(20));
    }

    #[test]
    fn unarchive_restores_and_touches_once() {
        let mut p = project();
        p.unarchive(at(15));
        assert_eq!(
            p.updated_at,
            at(10),
            "unarchiving an active project is a no-op"
        );

        p.archive(at(20));
        p.unarchive(at(40));
        assert!(!p.is_archived());
        assert_eq!(p.updated_at, at(40));
    }

    #[test]
    fn edits_touch_updated_at_only() {
        let mut p = project();
        p.rename(ProjectName::new("Other").unwrap(), at(50));
        p.set_description("new", at(60));
        assert_eq!(p.name.as_str(), "Other");
        assert_eq!(p.description, "new");
        assert_eq!(p.created_at, at(10));
        assert_eq!(p.updated_at, at(60));
    }
}
