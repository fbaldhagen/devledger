use std::str::FromStr;

use crate::common::UnknownVariant;

/// Whether a remote repository's owner is a person or an organisation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum OwnerKind {
    User,
    Organization,
}

impl OwnerKind {
    /// Stable machine-readable name (used for persistence).
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::User => "user",
            Self::Organization => "organization",
        }
    }
}

impl FromStr for OwnerKind {
    type Err = UnknownVariant;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "user" => Ok(Self::User),
            "organization" => Ok(Self::Organization),
            _ => Err(UnknownVariant { kind: "owner kind" }),
        }
    }
}

/// How the signed-in account relates to a remote repository it can see.
///
/// This is a fact about the account at the time of the last synchronisation,
/// so it is derived from the owner rather than stored as an opinion.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RemoteRelationship {
    /// Owned by the account itself.
    Owned,
    /// Owned by an organisation (the account is a member or collaborator).
    Organization,
    /// Owned by someone else and shared with the account.
    Other,
}

impl RemoteRelationship {
    /// Classifies a repository from its owner and the signed-in account's
    /// numeric id. Ids are compared rather than logins because logins can be
    /// renamed.
    #[must_use]
    pub fn classify(owner_kind: OwnerKind, owner_id: u64, account_id: u64) -> Self {
        match owner_kind {
            OwnerKind::Organization => Self::Organization,
            OwnerKind::User if owner_id == account_id => Self::Owned,
            OwnerKind::User => Self::Other,
        }
    }

    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Owned => "owned",
            Self::Organization => "organization",
            Self::Other => "other",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn own_repositories_are_owned_even_when_logins_would_differ() {
        assert_eq!(
            RemoteRelationship::classify(OwnerKind::User, 7, 7),
            RemoteRelationship::Owned
        );
    }

    #[test]
    fn organisation_repositories_stay_organisation_repositories() {
        // The owner's kind decides first; an organisation is never "owned".
        assert_eq!(
            RemoteRelationship::classify(OwnerKind::Organization, 7, 7),
            RemoteRelationship::Organization
        );
    }

    #[test]
    fn someone_elses_repository_is_other() {
        assert_eq!(
            RemoteRelationship::classify(OwnerKind::User, 8, 7),
            RemoteRelationship::Other
        );
    }

    #[test]
    fn owner_kind_round_trips_and_rejects_unknown_text() {
        for kind in [OwnerKind::User, OwnerKind::Organization] {
            assert_eq!(kind.as_str().parse(), Ok(kind));
        }
        assert!("robot".parse::<OwnerKind>().is_err());
    }
}
