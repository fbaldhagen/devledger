use crate::common::{Id, Timestamp};
use crate::repositories::{OwnerKind, Provider, RemoteRelationship, RepositoryName, Visibility};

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
    /// When the person pinned it, if they did. Personal to this installation:
    /// no synchronisation or discovery changes it, and pinning does not move
    /// `updated_at`.
    pub pinned_at: Option<Timestamp>,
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
    /// When the provider last confirmed this repository exists and is visible
    /// to the signed-in account. Older than the last complete synchronisation
    /// means it was not listed then (deleted, renamed away, or access lost).
    pub last_synced_at: Option<Timestamp>,
    /// What a synchronisation learned; `None` while the repository is known
    /// only from a checkout's remote URL.
    pub details: Option<RemoteDetails>,
}

/// Provider-reported facts about a remote repository, as of its last
/// synchronisation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteDetails {
    /// The provider's own description. Kept apart from
    /// [`Repository::description`], which belongs to the person using
    /// DevLedger and is never overwritten by a synchronisation.
    pub description: Option<String>,
    pub language: Option<String>,
    pub is_fork: bool,
    pub is_archived: bool,
    pub pushed_at: Option<Timestamp>,
    pub owner_kind: OwnerKind,
    pub owner_id: u64,
}

impl RemoteRepository {
    /// How the account `account_id` relates to this repository, when that is
    /// known: an organisation's repository is an organisation's whatever the
    /// account, while telling "owned" from "someone else's" needs the account.
    #[must_use]
    pub fn relationship(&self, account_id: Option<u64>) -> Option<RemoteRelationship> {
        let details = self.details.as_ref()?;
        match (details.owner_kind, account_id) {
            (OwnerKind::Organization, _) => Some(RemoteRelationship::Organization),
            (OwnerKind::User, Some(account)) => Some(RemoteRelationship::classify(
                OwnerKind::User,
                details.owner_id,
                account,
            )),
            (OwnerKind::User, None) => None,
        }
    }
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
            pinned_at: None,
            created_at: now,
            updated_at: now,
        }
    }

    #[must_use]
    pub fn is_pinned(&self) -> bool {
        self.pinned_at.is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn remote(owner_kind: OwnerKind, owner_id: u64) -> RemoteRepository {
        RemoteRepository {
            provider: Provider::GitHub,
            remote_id: Some("1".to_owned()),
            owner: "o".to_owned(),
            url: None,
            visibility: None,
            default_branch: None,
            last_synced_at: None,
            details: Some(RemoteDetails {
                description: None,
                language: None,
                is_fork: false,
                is_archived: false,
                pushed_at: None,
                owner_kind,
                owner_id,
            }),
        }
    }

    #[test]
    fn relationship_needs_details_and_for_users_the_account() {
        let user = remote(OwnerKind::User, 7);
        assert_eq!(user.relationship(Some(7)), Some(RemoteRelationship::Owned));
        assert_eq!(user.relationship(Some(8)), Some(RemoteRelationship::Other));
        assert_eq!(user.relationship(None), None);

        let org = remote(OwnerKind::Organization, 7);
        assert_eq!(
            org.relationship(None),
            Some(RemoteRelationship::Organization)
        );
        assert_eq!(
            org.relationship(Some(7)),
            Some(RemoteRelationship::Organization)
        );

        let mut unsynced = remote(OwnerKind::User, 7);
        unsynced.details = None;
        assert_eq!(unsynced.relationship(Some(7)), None);
    }

    #[test]
    fn a_new_repository_is_not_pinned_and_pinned_means_a_time_is_set() {
        let now = Timestamp::from_unix_millis(5);
        let mut repo = Repository::new_local(RepositoryName::new("api").unwrap(), "", now);
        assert!(!repo.is_pinned());
        repo.pinned_at = Some(now);
        assert!(repo.is_pinned());
    }

    #[test]
    fn new_local_repository_has_no_remote() {
        let now = Timestamp::from_unix_millis(5);
        let repo = Repository::new_local(RepositoryName::new("api").unwrap(), "", now);
        assert!(repo.remote.is_none());
        assert_eq!(repo.created_at, now);
        assert_eq!(repo.updated_at, now);
    }
}
