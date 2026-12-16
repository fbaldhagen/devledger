use std::path::Path;
use std::sync::Arc;

use devledger_domain::repositories::{
    LocalCheckout, LocalCheckoutId, Repository, RepositoryId, RepositoryName,
};

use crate::error::{ApplicationError, ApplicationResult};
use crate::ports::{CheckoutStore, Clock, RepositoryStore};

/// Use cases for the repository inventory and local checkouts.
#[derive(Clone)]
pub struct RepositoryService {
    repositories: Arc<dyn RepositoryStore>,
    checkouts: Arc<dyn CheckoutStore>,
    clock: Arc<dyn Clock>,
}

impl std::fmt::Debug for RepositoryService {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RepositoryService").finish_non_exhaustive()
    }
}

impl RepositoryService {
    #[must_use]
    pub fn new(
        repositories: Arc<dyn RepositoryStore>,
        checkouts: Arc<dyn CheckoutStore>,
        clock: Arc<dyn Clock>,
    ) -> Self {
        Self {
            repositories,
            checkouts,
            clock,
        }
    }

    /// Creates a repository record that has no remote.
    pub fn create_local_repository(
        &self,
        name: &str,
        description: &str,
    ) -> ApplicationResult<Repository> {
        let repository = Repository::new_local(
            RepositoryName::new(name)?,
            description.trim(),
            self.clock.now(),
        );
        self.repositories.insert_repository(&repository)?;
        Ok(repository)
    }

    pub fn get_repository(&self, id: RepositoryId) -> ApplicationResult<Repository> {
        self.repositories
            .get_repository(id)?
            .ok_or(ApplicationError::NotFound {
                entity: "repository",
            })
    }

    pub fn list_repositories(&self) -> ApplicationResult<Vec<Repository>> {
        Ok(self.repositories.list_repositories()?)
    }

    /// Pins or unpins a repository and returns it as it now is (ADR 0034).
    ///
    /// Asking for the state it is already in changes nothing: pinning a pinned
    /// repository keeps the time it was first pinned, and nothing is written.
    pub fn set_pinned(&self, id: RepositoryId, pinned: bool) -> ApplicationResult<Repository> {
        let repository = self.get_repository(id)?;
        if repository.is_pinned() == pinned {
            return Ok(repository);
        }
        let pinned_at = pinned.then(|| self.clock.now());
        self.repositories.set_repository_pinned(id, pinned_at)?;
        Ok(Repository {
            pinned_at,
            ..repository
        })
    }

    /// Registers a local checkout, optionally attached to a repository.
    pub fn add_checkout(
        &self,
        path: &Path,
        repository: Option<RepositoryId>,
        display_name: Option<&str>,
    ) -> ApplicationResult<LocalCheckout> {
        let mut checkout = LocalCheckout::new(path, self.clock.now())?;
        if self
            .checkouts
            .find_checkout_by_path(&checkout.path)?
            .is_some()
        {
            return Err(ApplicationError::Conflict {
                reason: "a checkout for this path is already registered",
            });
        }
        if let Some(id) = repository {
            self.get_repository(id)?;
        }
        checkout.repository_id = repository;
        checkout.display_name = display_name
            .map(str::trim)
            .filter(|n| !n.is_empty())
            .map(str::to_owned);
        self.checkouts.insert_checkout(&checkout)?;
        Ok(checkout)
    }

    /// Attaches a checkout to a repository, or detaches it with `None`.
    pub fn attach_checkout(
        &self,
        checkout: LocalCheckoutId,
        repository: Option<RepositoryId>,
    ) -> ApplicationResult<LocalCheckout> {
        let mut found = self
            .checkouts
            .get_checkout(checkout)?
            .ok_or(ApplicationError::NotFound { entity: "checkout" })?;
        if let Some(id) = repository {
            self.get_repository(id)?;
        }
        found.repository_id = repository;
        self.checkouts.update_checkout(&found)?;
        Ok(found)
    }

    pub fn remove_checkout(&self, checkout: LocalCheckoutId) -> ApplicationResult<()> {
        Ok(self.checkouts.delete_checkout(checkout)?)
    }

    pub fn list_checkouts(&self) -> ApplicationResult<Vec<LocalCheckout>> {
        Ok(self.checkouts.list_checkouts()?)
    }

    pub fn checkouts_for_repository(
        &self,
        repository: RepositoryId,
    ) -> ApplicationResult<Vec<LocalCheckout>> {
        Ok(self.checkouts.list_checkouts_for_repository(repository)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{InMemoryStore, TickingClock};

    fn service() -> RepositoryService {
        let store = Arc::new(InMemoryStore::default());
        RepositoryService::new(store.clone(), store, Arc::new(TickingClock::default()))
    }

    #[test]
    fn creates_and_lists_repositories() {
        let svc = service();
        let repo = svc.create_local_repository(" api ", "").unwrap();
        assert_eq!(repo.name.as_str(), "api");
        assert_eq!(svc.list_repositories().unwrap().len(), 1);
        assert!(matches!(
            svc.create_local_repository("", ""),
            Err(ApplicationError::InvalidName(_))
        ));
    }

    #[test]
    fn pinning_sets_a_time_and_unpinning_clears_it_without_touching_updated_at() {
        let svc = service();
        let repo = svc.create_local_repository("api", "").unwrap();
        assert!(!repo.is_pinned());

        let pinned = svc.set_pinned(repo.id, true).unwrap();
        assert!(pinned.is_pinned());
        assert_eq!(pinned.updated_at, repo.updated_at);
        assert_eq!(svc.get_repository(repo.id).unwrap(), pinned);

        let unpinned = svc.set_pinned(repo.id, false).unwrap();
        assert!(!unpinned.is_pinned());
        assert!(!svc.get_repository(repo.id).unwrap().is_pinned());
    }

    #[test]
    fn pinning_twice_keeps_the_first_time() {
        let svc = service();
        let repo = svc.create_local_repository("api", "").unwrap();
        let first = svc.set_pinned(repo.id, true).unwrap().pinned_at;
        let second = svc.set_pinned(repo.id, true).unwrap().pinned_at;
        assert!(first.is_some());
        assert_eq!(first, second);
        // And unpinning something not pinned is a quiet no-op.
        let other = svc.create_local_repository("web", "").unwrap();
        assert!(!svc.set_pinned(other.id, false).unwrap().is_pinned());
    }

    #[test]
    fn pinning_a_missing_repository_fails() {
        let err = service()
            .set_pinned(RepositoryId::generate(), true)
            .unwrap_err();
        assert!(matches!(
            err,
            ApplicationError::NotFound {
                entity: "repository"
            }
        ));
    }

    #[test]
    fn checkout_path_must_be_absolute() {
        let err = service()
            .add_checkout(Path::new("relative/repo"), None, None)
            .unwrap_err();
        assert!(matches!(err, ApplicationError::InvalidPath(_)));
    }

    #[test]
    fn same_path_cannot_be_registered_twice() {
        let svc = service();
        svc.add_checkout(Path::new("/work/api"), None, None)
            .unwrap();
        let err = svc
            .add_checkout(Path::new("/work/api/"), None, None)
            .unwrap_err();
        assert!(matches!(err, ApplicationError::Conflict { .. }));
    }

    #[test]
    fn several_checkouts_can_share_a_repository() {
        let svc = service();
        let repo = svc.create_local_repository("api", "").unwrap();
        svc.add_checkout(Path::new("/work/api"), Some(repo.id), Some(" main "))
            .unwrap();
        svc.add_checkout(Path::new("/work/api-hotfix"), Some(repo.id), None)
            .unwrap();

        let checkouts = svc.checkouts_for_repository(repo.id).unwrap();
        assert_eq!(checkouts.len(), 2);
        assert!(
            checkouts
                .iter()
                .any(|c| c.display_name.as_deref() == Some("main"))
        );
    }

    #[test]
    fn attaching_to_a_missing_repository_fails() {
        let svc = service();
        let checkout = svc.add_checkout(Path::new("/work/x"), None, None).unwrap();
        let err = svc
            .attach_checkout(checkout.id, Some(RepositoryId::generate()))
            .unwrap_err();
        assert!(matches!(
            err,
            ApplicationError::NotFound {
                entity: "repository"
            }
        ));
    }

    #[test]
    fn checkouts_can_be_detached_and_removed() {
        let svc = service();
        let repo = svc.create_local_repository("api", "").unwrap();
        let checkout = svc
            .add_checkout(Path::new("/work/api"), Some(repo.id), None)
            .unwrap();

        let detached = svc.attach_checkout(checkout.id, None).unwrap();
        assert_eq!(detached.repository_id, None);

        svc.remove_checkout(checkout.id).unwrap();
        assert!(svc.list_checkouts().unwrap().is_empty());
    }
}
