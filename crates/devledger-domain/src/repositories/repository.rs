use crate::common::{Id, Timestamp};
use crate::repositories::{Provider, RepositoryName, Visibility};

pub type RepositoryId = Id<Repository>;

/// A repository known to DevLedger.
///
/// A repository may be local-only (`remote` is `None`), remote-only (no
/// checkout references it), or both. Provider metadata is a cache of what the
/// provider last reported; it is never authoritative for local Git state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Repository {
    pub id: RepositoryId,
    pub name: RepositoryName,
    pub description: String,
    pub remote: Option<RemoteRepository>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

/// Cached identity and metadata of a repository on a hosting provider.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteRepository {
    pub provider: Provider,
    /// The provider's stable identifier, when known. Unlike `owner`/name it
    /// survives renames and transfers.
    pub remote_id: Option<String>,
    pub owner: String,
    pub url: Option<String>,
    pub visibility: Option<Visibility>,
    pub default_branch: Option<String>,
    pub last_synced_at: Option<Timestamp>,
}

impl Repository {
    /// Creates a repository that has no remote.
    #[must_use]
    pub fn new_local(name: RepositoryName, description: impl Into<String>, now: Timestamp) -> Self {
        Self {
            id: RepositoryId::generate(),
            name,
            description: description.into(),
            remote: None,
            created_at: now,
            updated_at: now,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_local_repository_has_no_remote() {
        let now = Timestamp::from_unix_millis(5);
        let repo = Repository::new_local(RepositoryName::new("api").unwrap(), "", now);
        assert!(repo.remote.is_none());
        assert_eq!(repo.created_at, now);
        assert_eq!(repo.updated_at, now);
    }
}
