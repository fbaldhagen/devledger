//! In-memory fakes for application-layer tests.

use std::collections::HashMap;
use std::path::Path;
use std::sync::Mutex;
use std::sync::atomic::{AtomicI64, Ordering};

use devledger_domain::common::Timestamp;
use devledger_domain::projects::{Project, ProjectId, ProjectRepositoryLink};
use devledger_domain::repositories::{LocalCheckout, LocalCheckoutId, Repository, RepositoryId};

use crate::ports::{
    ArchiveFilter, CheckoutStore, Clock, ProjectLinkStore, ProjectStore, RepositoryStore,
    StoreError, StoreResult,
};

/// A clock that advances by one millisecond on every read.
#[derive(Debug, Default)]
pub struct TickingClock(AtomicI64);

impl Clock for TickingClock {
    fn now(&self) -> Timestamp {
        Timestamp::from_unix_millis(self.0.fetch_add(1, Ordering::SeqCst) + 1)
    }
}

#[derive(Debug, Default)]
struct State {
    projects: HashMap<ProjectId, Project>,
    repositories: HashMap<RepositoryId, Repository>,
    checkouts: HashMap<LocalCheckoutId, LocalCheckout>,
    links: Vec<ProjectRepositoryLink>,
}

/// Implements every store port; mirrors the contract documented on the traits.
#[derive(Debug, Default)]
pub struct InMemoryStore(Mutex<State>);

impl InMemoryStore {
    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        self.0.lock().expect("test store poisoned")
    }
}

impl ProjectStore for InMemoryStore {
    fn insert_project(&self, project: &Project) -> StoreResult<()> {
        self.state().projects.insert(project.id, project.clone());
        Ok(())
    }

    fn update_project(&self, project: &Project) -> StoreResult<()> {
        let mut state = self.state();
        if let Some(primary) = project.primary_repository {
            let linked = state
                .links
                .iter()
                .any(|l| l.project_id == project.id && l.repository_id == primary);
            if !linked {
                return Err(StoreError::Conflict {
                    reason: "primary repository is not linked",
                });
            }
        }
        match state.projects.get_mut(&project.id) {
            Some(slot) => {
                *slot = project.clone();
                Ok(())
            }
            None => Err(StoreError::NotFound { entity: "project" }),
        }
    }

    fn get_project(&self, id: ProjectId) -> StoreResult<Option<Project>> {
        Ok(self.state().projects.get(&id).cloned())
    }

    fn list_projects(&self, filter: ArchiveFilter) -> StoreResult<Vec<Project>> {
        let mut projects: Vec<_> = self
            .state()
            .projects
            .values()
            .filter(|p| filter == ArchiveFilter::IncludeArchived || !p.is_archived())
            .cloned()
            .collect();
        projects.sort_by_key(|p| p.name.as_str().to_lowercase());
        Ok(projects)
    }
}

impl RepositoryStore for InMemoryStore {
    fn insert_repository(&self, repository: &Repository) -> StoreResult<()> {
        self.state()
            .repositories
            .insert(repository.id, repository.clone());
        Ok(())
    }

    fn update_repository(&self, repository: &Repository) -> StoreResult<()> {
        match self.state().repositories.get_mut(&repository.id) {
            Some(slot) => {
                *slot = repository.clone();
                Ok(())
            }
            None => Err(StoreError::NotFound {
                entity: "repository",
            }),
        }
    }

    fn get_repository(&self, id: RepositoryId) -> StoreResult<Option<Repository>> {
        Ok(self.state().repositories.get(&id).cloned())
    }

    fn list_repositories(&self) -> StoreResult<Vec<Repository>> {
        let mut repos: Vec<_> = self.state().repositories.values().cloned().collect();
        repos.sort_by_key(|r| r.name.as_str().to_lowercase());
        Ok(repos)
    }

    fn delete_repository(&self, id: RepositoryId) -> StoreResult<()> {
        let mut state = self.state();
        if state.repositories.remove(&id).is_none() {
            return Err(StoreError::NotFound {
                entity: "repository",
            });
        }
        state.links.retain(|l| l.repository_id != id);
        for project in state.projects.values_mut() {
            if project.primary_repository == Some(id) {
                project.primary_repository = None;
            }
        }
        for checkout in state.checkouts.values_mut() {
            if checkout.repository_id == Some(id) {
                checkout.repository_id = None;
            }
        }
        Ok(())
    }
}

impl CheckoutStore for InMemoryStore {
    fn insert_checkout(&self, checkout: &LocalCheckout) -> StoreResult<()> {
        let mut state = self.state();
        if state.checkouts.values().any(|c| c.path == checkout.path) {
            return Err(StoreError::Conflict {
                reason: "duplicate path",
            });
        }
        state.checkouts.insert(checkout.id, checkout.clone());
        Ok(())
    }

    fn update_checkout(&self, checkout: &LocalCheckout) -> StoreResult<()> {
        match self.state().checkouts.get_mut(&checkout.id) {
            Some(slot) => {
                *slot = checkout.clone();
                Ok(())
            }
            None => Err(StoreError::NotFound { entity: "checkout" }),
        }
    }

    fn get_checkout(&self, id: LocalCheckoutId) -> StoreResult<Option<LocalCheckout>> {
        Ok(self.state().checkouts.get(&id).cloned())
    }

    fn find_checkout_by_path(&self, path: &Path) -> StoreResult<Option<LocalCheckout>> {
        Ok(self
            .state()
            .checkouts
            .values()
            .find(|c| c.path == path)
            .cloned())
    }

    fn list_checkouts(&self) -> StoreResult<Vec<LocalCheckout>> {
        let mut all: Vec<_> = self.state().checkouts.values().cloned().collect();
        all.sort_by(|a, b| a.path.cmp(&b.path));
        Ok(all)
    }

    fn list_checkouts_for_repository(&self, id: RepositoryId) -> StoreResult<Vec<LocalCheckout>> {
        let mut all = self.list_checkouts()?;
        all.retain(|c| c.repository_id == Some(id));
        Ok(all)
    }

    fn delete_checkout(&self, id: LocalCheckoutId) -> StoreResult<()> {
        self.state()
            .checkouts
            .remove(&id)
            .map(|_| ())
            .ok_or(StoreError::NotFound { entity: "checkout" })
    }
}

impl ProjectLinkStore for InMemoryStore {
    fn insert_link(&self, link: &ProjectRepositoryLink) -> StoreResult<()> {
        let mut state = self.state();
        let duplicate = state
            .links
            .iter()
            .any(|l| l.project_id == link.project_id && l.repository_id == link.repository_id);
        if duplicate {
            return Err(StoreError::Conflict {
                reason: "duplicate link",
            });
        }
        state.links.push(link.clone());
        Ok(())
    }

    fn delete_link(&self, project: ProjectId, repository: RepositoryId) -> StoreResult<()> {
        let mut state = self.state();
        let before = state.links.len();
        state
            .links
            .retain(|l| !(l.project_id == project && l.repository_id == repository));
        if state.links.len() == before {
            return Err(StoreError::NotFound { entity: "link" });
        }
        if let Some(p) = state.projects.get_mut(&project) {
            if p.primary_repository == Some(repository) {
                p.primary_repository = None;
            }
        }
        Ok(())
    }

    fn list_links_for_project(
        &self,
        project: ProjectId,
    ) -> StoreResult<Vec<ProjectRepositoryLink>> {
        let mut links: Vec<_> = self
            .state()
            .links
            .iter()
            .filter(|l| l.project_id == project)
            .cloned()
            .collect();
        links.sort_by_key(|l| l.position);
        Ok(links)
    }

    fn list_links_for_repository(
        &self,
        repository: RepositoryId,
    ) -> StoreResult<Vec<ProjectRepositoryLink>> {
        Ok(self
            .state()
            .links
            .iter()
            .filter(|l| l.repository_id == repository)
            .cloned()
            .collect())
    }
}
