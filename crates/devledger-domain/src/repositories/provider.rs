use std::str::FromStr;

use crate::common::UnknownVariant;

/// A Git hosting provider. GitHub is the only one implemented initially.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Provider {
    GitHub,
}

impl Provider {
    /// Stable machine-readable name (used for persistence).
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::GitHub => "github",
        }
    }
}

impl FromStr for Provider {
    type Err = UnknownVariant;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "github" => Ok(Self::GitHub),
            _ => Err(UnknownVariant { kind: "provider" }),
        }
    }
}

/// Visibility of a remote repository as reported by its provider.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Visibility {
    Public,
    Private,
    Internal,
}

impl Visibility {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Public => "public",
            Self::Private => "private",
            Self::Internal => "internal",
        }
    }
}

impl FromStr for Visibility {
    type Err = UnknownVariant;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "public" => Ok(Self::Public),
            "private" => Ok(Self::Private),
            "internal" => Ok(Self::Internal),
            _ => Err(UnknownVariant { kind: "visibility" }),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn provider_and_visibility_round_trip() {
        assert_eq!(Provider::GitHub.as_str().parse(), Ok(Provider::GitHub));
        for v in [
            Visibility::Public,
            Visibility::Private,
            Visibility::Internal,
        ] {
            assert_eq!(v.as_str().parse(), Ok(v));
        }
    }

    #[test]
    fn unknown_values_are_rejected() {
        assert_eq!(
            "gitlab".parse::<Provider>(),
            Err(UnknownVariant { kind: "provider" })
        );
        assert!("secret".parse::<Visibility>().is_err());
    }
}
