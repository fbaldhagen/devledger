use std::sync::Arc;

use devledger_domain::projects::{Project, ProjectId, ProjectName, ProjectRepositoryLink};
use devledger_domain::repositories::{Repository, RepositoryId};

use crate::error::{ApplicationError, ApplicationResult};
use crate::ports::{ArchiveFilter, Clock, ProjectLinkStore, ProjectStore, RepositoryStore};

/// A repository together with the link that attaches it to a project.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkedRepository {
    pub link: ProjectRepositoryLink,
    pub repository: Repository,
}

/// Use cases for creating, organising and archiving projects.
#[derive(Clone)]
pub struct ProjectService {
    projects: Arc<dyn ProjectStore>,
    links: Arc<dyn ProjectLinkStore>,
    repositories: Arc<dyn RepositoryStore>,
    clock: Arc<dyn Clock>,
}

impl std::fmt::Debug for ProjectService {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ProjectService").finish_non_exhaustive()
    }
}

impl ProjectService {
    #[must_use]
    pub fn new(
        projects: Arc<dyn ProjectStore>,
        links: Arc<dyn ProjectLinkStore>,
        repositories: Arc<dyn RepositoryStore>,
        clock: Arc<dyn Clock>,
    ) -> Self {
        Self {
            projects,
            links,
            repositories,
            clock,
        }
    }

    pub fn create_project(&self, name: &str, description: &str) -> ApplicationResult<Project> {
        let project = Project::new(
            ProjectName::new(name)?,
            description.trim(),
            self.clock.now(),
        );
        self.projects.insert_project(&project)?;
        Ok(project)
    }

    pub fn get_project(&self, id: ProjectId) -> ApplicationResult<Project> {
        self.projects
            .get_project(id)?
            .ok_or(ApplicationError::NotFound { entity: "project" })
    }

    pub fn list_projects(&self, filter: ArchiveFilter) -> ApplicationResult<Vec<Project>> {
        Ok(self.projects.list_projects(filter)?)
    }

    pub fn rename_project(&self, id: ProjectId, name: &str) -> ApplicationResult<Project> {
        let name = ProjectName::new(name)?;
        self.edit(id, |project, now| project.rename(name, now))
    }

    /// Renames a project and replaces its description in one write.
    ///
    /// The name is validated before anything is changed.
    pub fn update_project(
        &self,
        id: ProjectId,
        name: &str,
        description: &str,
    ) -> ApplicationResult<Project> {
        let name = ProjectName::new(name)?;
        self.edit(id, |project, now| {
            project.rename(name, now);
            project.set_description(description.trim(), now);
        })
    }

    pub fn describe_project(&self, id: ProjectId, description: &str) -> ApplicationResult<Project> {
        self.edit(id, |project, now| {
            project.set_description(description.trim(), now);
        })
    }

    pub fn archive_project(&self, id: ProjectId) -> ApplicationResult<Project> {
        self.edit(id, Project::archive)
    }

    pub fn unarchive_project(&self, id: ProjectId) -> ApplicationResult<Project> {
        self.edit(id, Project::unarchive)
    }

    /// Links a repository to a project, appending it to the display order.
    pub fn link_repository(
        &self,
        project: ProjectId,
        repository: RepositoryId,
        role: Option<&str>,
    ) -> ApplicationResult<ProjectRepositoryLink> {
        self.get_project(project)?;
        self.repositories
            .get_repository(repository)?
            .ok_or(ApplicationError::NotFound {
                entity: "repository",
            })?;

        let existing = self.links.list_links_for_project(project)?;
        if existing.iter().any(|link| link.repository_id == repository) {
            return Err(ApplicationError::Conflict {
                reason: "repository is already linked to this project",
            });
        }

        let position = existing
            .iter()
            .map(|link| link.position)
            .max()
            .map_or(0, |p| p.saturating_add(1));
        let role = role
            .map(str::trim)
            .filter(|r| !r.is_empty())
            .map(str::to_owned);
        let link = ProjectRepositoryLink {
            project_id: project,
            repository_id: repository,
            role,
            position,
        };
        self.links.insert_link(&link)?;
        Ok(link)
    }

    /// Removes a link. Clears the primary repository if it was the one removed.
    pub fn unlink_repository(
        &self,
        project: ProjectId,
        repository: RepositoryId,
    ) -> ApplicationResult<()> {
        Ok(self.links.delete_link(project, repository)?)
    }

    /// Designates (or, with `None`, clears) the project's primary repository.
    /// The repository must already be linked to the project.
    pub fn set_primary_repository(
        &self,
        project: ProjectId,
        repository: Option<RepositoryId>,
    ) -> ApplicationResult<Project> {
        if let Some(repository) = repository {
            let linked = self
                .links
                .list_links_for_project(project)?
                .iter()
                .any(|link| link.repository_id == repository);
            if !linked {
                return Err(ApplicationError::Conflict {
                    reason: "repository is not linked to this project",
                });
            }
        }
        self.edit(project, |p, now| p.set_primary_repository(repository, now))
    }

    pub fn project_links(
        &self,
        project: ProjectId,
    ) -> ApplicationResult<Vec<ProjectRepositoryLink>> {
        Ok(self.links.list_links_for_project(project)?)
    }

    /// The project's repositories in display order, with their link details.
    pub fn project_repositories(
        &self,
        project: ProjectId,
    ) -> ApplicationResult<Vec<LinkedRepository>> {
        self.links
            .list_links_for_project(project)?
            .into_iter()
            .map(|link| {
                let repository = self
                    .repositories
                    .get_repository(link.repository_id)?
                    .ok_or(ApplicationError::NotFound {
                        entity: "repository",
                    })?;
                Ok(LinkedRepository { link, repository })
            })
            .collect()
    }

    fn edit(
        &self,
        id: ProjectId,
        change: impl FnOnce(&mut Project, devledger_domain::common::Timestamp),
    ) -> ApplicationResult<Project> {
        let mut project = self.get_project(id)?;
        change(&mut project, self.clock.now());
        self.projects.update_project(&project)?;
        Ok(project)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::repositories::RepositoryService;
    use crate::testing::{InMemoryStore, TickingClock};

    struct Fixture {
        projects: ProjectService,
        repositories: RepositoryService,
    }

    fn fixture() -> Fixture {
        let store = Arc::new(InMemoryStore::default());
        let clock = Arc::new(TickingClock::default());
        Fixture {
            projects: ProjectService::new(
                store.clone(),
                store.clone(),
                store.clone(),
                clock.clone(),
            ),
            repositories: RepositoryService::new(store.clone(), store, clock),
        }
    }

    #[test]
    fn create_trims_and_validates_the_name() {
        let f = fixture();
        let project = f.projects.create_project("  Ledger ", " notes ").unwrap();
        assert_eq!(project.name.as_str(), "Ledger");
        assert_eq!(project.description, "notes");

        assert!(matches!(
            f.projects.create_project("  ", ""),
            Err(ApplicationError::InvalidName(_))
        ));
    }

    #[test]
    fn edits_update_the_stored_project() {
        let f = fixture();
        let p = f.projects.create_project("A", "").unwrap();
        f.projects.rename_project(p.id, "B").unwrap();
        f.projects.describe_project(p.id, "d").unwrap();

        let stored = f.projects.get_project(p.id).unwrap();
        assert_eq!(stored.name.as_str(), "B");
        assert_eq!(stored.description, "d");
        assert!(stored.updated_at > p.updated_at);
    }

    #[test]
    fn update_changes_name_and_description_together_or_not_at_all() {
        let f = fixture();
        let p = f.projects.create_project("Old", "old").unwrap();

        let updated = f.projects.update_project(p.id, " New ", " fresh ").unwrap();
        assert_eq!(
            (updated.name.as_str(), updated.description.as_str()),
            ("New", "fresh")
        );

        let invalid = f.projects.update_project(p.id, "  ", "ignored");
        assert!(matches!(invalid, Err(ApplicationError::InvalidName(_))));
        let stored = f.projects.get_project(p.id).unwrap();
        assert_eq!(
            (stored.name.as_str(), stored.description.as_str()),
            ("New", "fresh")
        );
    }

    #[test]
    fn project_repositories_joins_links_with_repositories_in_order() {
        let f = fixture();
        let project = f.projects.create_project("P", "").unwrap();
        let a = f.repositories.create_local_repository("a", "").unwrap();
        let b = f.repositories.create_local_repository("b", "").unwrap();
        f.projects
            .link_repository(project.id, b.id, Some("backend"))
            .unwrap();
        f.projects.link_repository(project.id, a.id, None).unwrap();

        let linked = f.projects.project_repositories(project.id).unwrap();
        let names: Vec<_> = linked.iter().map(|l| l.repository.name.as_str()).collect();
        assert_eq!(names, ["b", "a"]);
        assert_eq!(linked[0].link.role.as_deref(), Some("backend"));
    }

    #[test]
    fn missing_project_is_not_found() {
        let f = fixture();
        let err = f
            .projects
            .rename_project(ProjectId::generate(), "x")
            .unwrap_err();
        assert!(matches!(
            err,
            ApplicationError::NotFound { entity: "project" }
        ));
    }

    #[test]
    fn archived_projects_are_hidden_unless_requested() {
        let f = fixture();
        let keep = f.projects.create_project("Keep", "").unwrap();
        let gone = f.projects.create_project("Gone", "").unwrap();
        f.projects.archive_project(gone.id).unwrap();

        let active = f.projects.list_projects(ArchiveFilter::ActiveOnly).unwrap();
        assert_eq!(
            active.iter().map(|p| p.id).collect::<Vec<_>>(),
            vec![keep.id]
        );
        assert_eq!(
            f.projects
                .list_projects(ArchiveFilter::IncludeArchived)
                .unwrap()
                .len(),
            2
        );

        f.projects.unarchive_project(gone.id).unwrap();
        assert_eq!(
            f.projects
                .list_projects(ArchiveFilter::ActiveOnly)
                .unwrap()
                .len(),
            2
        );
    }

    #[test]
    fn linking_requires_existing_endpoints() {
        let f = fixture();
        let project = f.projects.create_project("P", "").unwrap();
        let repo = f.repositories.create_local_repository("r", "").unwrap();

        let missing_repo = f
            .projects
            .link_repository(project.id, RepositoryId::generate(), None);
        assert!(matches!(
            missing_repo,
            Err(ApplicationError::NotFound {
                entity: "repository"
            })
        ));

        let missing_project = f
            .projects
            .link_repository(ProjectId::generate(), repo.id, None);
        assert!(matches!(
            missing_project,
            Err(ApplicationError::NotFound { entity: "project" })
        ));
    }

    #[test]
    fn links_are_ordered_and_not_duplicated() {
        let f = fixture();
        let project = f.projects.create_project("P", "").unwrap();
        let a = f.repositories.create_local_repository("a", "").unwrap();
        let b = f.repositories.create_local_repository("b", "").unwrap();

        f.projects
            .link_repository(project.id, a.id, Some(" frontend "))
            .unwrap();
        f.projects
            .link_repository(project.id, b.id, Some("  "))
            .unwrap();

        let links = f.projects.project_links(project.id).unwrap();
        assert_eq!(
            links
                .iter()
                .map(|l| (l.repository_id, l.position))
                .collect::<Vec<_>>(),
            vec![(a.id, 0), (b.id, 1)]
        );
        assert_eq!(links[0].role.as_deref(), Some("frontend"));
        assert_eq!(links[1].role, None);

        let dup = f.projects.link_repository(project.id, a.id, None);
        assert!(matches!(dup, Err(ApplicationError::Conflict { .. })));
    }

    #[test]
    fn primary_repository_must_be_linked() {
        let f = fixture();
        let project = f.projects.create_project("P", "").unwrap();
        let repo = f.repositories.create_local_repository("r", "").unwrap();

        let err = f
            .projects
            .set_primary_repository(project.id, Some(repo.id))
            .unwrap_err();
        assert!(matches!(err, ApplicationError::Conflict { .. }));

        f.projects
            .link_repository(project.id, repo.id, None)
            .unwrap();
        let updated = f
            .projects
            .set_primary_repository(project.id, Some(repo.id))
            .unwrap();
        assert_eq!(updated.primary_repository, Some(repo.id));

        let cleared = f.projects.set_primary_repository(project.id, None).unwrap();
        assert_eq!(cleared.primary_repository, None);
    }

    #[test]
    fn unlinking_the_primary_repository_clears_the_designation() {
        let f = fixture();
        let project = f.projects.create_project("P", "").unwrap();
        let repo = f.repositories.create_local_repository("r", "").unwrap();
        f.projects
            .link_repository(project.id, repo.id, None)
            .unwrap();
        f.projects
            .set_primary_repository(project.id, Some(repo.id))
            .unwrap();

        f.projects.unlink_repository(project.id, repo.id).unwrap();

        assert_eq!(
            f.projects
                .get_project(project.id)
                .unwrap()
                .primary_repository,
            None
        );
        assert_eq!(
            f.projects.project_links(project.id).unwrap(),
            [] as [devledger_domain::projects::ProjectRepositoryLink; 0]
        );
    }
}
