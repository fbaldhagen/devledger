use std::path::Path;

use devledger_domain::common::Timestamp;
use devledger_domain::discovery::{DiscoveryExclusion, DiscoveryRoot};
use devledger_domain::projects::{Project, ProjectId, ProjectRepositoryLink};
use devledger_domain::repositories::{
    LocalCheckout, LocalCheckoutId, Provider, Repository, RepositoryId,
};

pub type StoreResult<T> = Result<T, StoreError>;

/// Failures reported by persistence ports.
#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    /// An update or delete targeted a record that does not exist.
    #[error("{entity} not found")]
    NotFound { entity: &'static str },

    /// The write violates a uniqueness or referential rule.
    #[error("{reason}")]
    Conflict { reason: &'static str },

    /// Anything else (I/O, corruption, driver errors).
    #[error("storage backend failure")]
    Backend(#[source] Box<dyn std::error::Error + Send + Sync>),
}

/// Which projects a listing should include.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ArchiveFilter {
    #[default]
    ActiveOnly,
    IncludeArchived,
}

pub trait ProjectStore: Send + Sync {
    fn insert_project(&self, project: &Project) -> StoreResult<()>;

    /// Replaces the stored project. Fails with `Conflict` if the primary
    /// repository is not linked to the project.
    fn update_project(&self, project: &Project) -> StoreResult<()>;

    fn get_project(&self, id: ProjectId) -> StoreResult<Option<Project>>;

    /// Lists projects ordered by name (case-insensitive).
    fn list_projects(&self, filter: ArchiveFilter) -> StoreResult<Vec<Project>>;
}

pub trait RepositoryStore: Send + Sync {
    fn insert_repository(&self, repository: &Repository) -> StoreResult<()>;
    /// Writes everything about a repository **except its pin**: a record read
    /// before the person pinned it must not undo the pin when written back.
    fn update_repository(&self, repository: &Repository) -> StoreResult<()>;

    /// Pins (`Some(time)`) or unpins (`None`) a repository. Touches nothing
    /// else, not even `updated_at`. Fails with `NotFound` if there is none.
    fn set_repository_pinned(
        &self,
        id: RepositoryId,
        pinned_at: Option<Timestamp>,
    ) -> StoreResult<()>;

    fn get_repository(&self, id: RepositoryId) -> StoreResult<Option<Repository>>;

    /// Lists repositories ordered by name (case-insensitive).
    fn list_repositories(&self) -> StoreResult<Vec<Repository>>;

    /// Finds the repository for a provider's `owner/name`, ignoring case
    /// (GitHub names are case-insensitive).
    fn find_repository_by_remote(
        &self,
        provider: Provider,
        owner: &str,
        name: &str,
    ) -> StoreResult<Option<Repository>>;

    /// Deletes a repository atomically: its project links are removed, any
    /// project using it as primary repository has that cleared, and its
    /// checkouts are kept but detached.
    fn delete_repository(&self, id: RepositoryId) -> StoreResult<()>;
}

pub trait CheckoutStore: Send + Sync {
    /// Fails with `Conflict` if a checkout with the same path exists.
    fn insert_checkout(&self, checkout: &LocalCheckout) -> StoreResult<()>;
    fn update_checkout(&self, checkout: &LocalCheckout) -> StoreResult<()>;
    fn get_checkout(&self, id: LocalCheckoutId) -> StoreResult<Option<LocalCheckout>>;
    fn find_checkout_by_path(&self, path: &Path) -> StoreResult<Option<LocalCheckout>>;

    /// Lists all checkouts ordered by path.
    fn list_checkouts(&self) -> StoreResult<Vec<LocalCheckout>>;
    fn list_checkouts_for_repository(&self, id: RepositoryId) -> StoreResult<Vec<LocalCheckout>>;
    fn delete_checkout(&self, id: LocalCheckoutId) -> StoreResult<()>;

    /// Records that these checkouts were seen again, in one write.
    fn touch_checkouts(&self, ids: &[LocalCheckoutId], at: Timestamp) -> StoreResult<()>;

    /// Atomically stores a checkout together with the repository record it
    /// belongs to, when that record is new. Fails with `Conflict` (storing
    /// nothing) if the checkout path is already registered.
    fn register_checkout(
        &self,
        new_repository: Option<&Repository>,
        checkout: &LocalCheckout,
    ) -> StoreResult<()>;
}

/// Persistence of repository discovery settings.
pub trait DiscoverySettingsStore: Send + Sync {
    /// Roots ordered by path.
    fn list_roots(&self) -> StoreResult<Vec<DiscoveryRoot>>;
    /// Fails with `Conflict` if the root already exists.
    fn add_root(&self, root: &DiscoveryRoot) -> StoreResult<()>;
    fn remove_root(&self, path: &Path) -> StoreResult<()>;

    /// Exclusions ordered by path.
    fn list_exclusions(&self) -> StoreResult<Vec<DiscoveryExclusion>>;
    /// Fails with `Conflict` if the exclusion already exists.
    fn add_exclusion(&self, exclusion: &DiscoveryExclusion) -> StoreResult<()>;
    fn remove_exclusion(&self, path: &Path) -> StoreResult<()>;
}

pub trait ProjectLinkStore: Send + Sync {
    /// Fails with `Conflict` if the link already exists or an endpoint is missing.
    fn insert_link(&self, link: &ProjectRepositoryLink) -> StoreResult<()>;

    /// Removes a link. If the repository was the project's primary
    /// repository, that designation is cleared in the same transaction.
    fn delete_link(&self, project: ProjectId, repository: RepositoryId) -> StoreResult<()>;

    /// Links of a project, ordered by position.
    fn list_links_for_project(&self, project: ProjectId)
    -> StoreResult<Vec<ProjectRepositoryLink>>;

    fn list_links_for_repository(
        &self,
        repository: RepositoryId,
    ) -> StoreResult<Vec<ProjectRepositoryLink>>;
}

/// Small key/value preferences (for example "scan on launch").
pub trait PreferencesStore: Send + Sync {
    fn get_preference(&self, key: &str) -> StoreResult<Option<String>>;
    fn set_preference(&self, key: &str, value: &str) -> StoreResult<()>;
}
