use std::path::{Component, Path, PathBuf};

use crate::common::{Id, Timestamp};
use crate::repositories::RepositoryId;

pub type LocalCheckoutId = Id<LocalCheckout>;

/// Why a path cannot identify a local checkout.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum CheckoutPathError {
    #[error("checkout path must be absolute")]
    NotAbsolute,
    #[error("checkout path must not contain `..` components")]
    ContainsParentDirectory,
}

/// A working copy of a repository on the local filesystem.
///
/// Several checkouts may refer to the same repository, and a checkout may
/// exist before it is associated with any repository record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalCheckout {
    pub id: LocalCheckoutId,
    pub repository_id: Option<RepositoryId>,
    /// Absolute, lexically normalised path. May be any byte sequence valid on
    /// Linux, not only UTF-8.
    pub path: PathBuf,
    pub display_name: Option<String>,
    pub last_discovered_at: Timestamp,
}

impl LocalCheckout {
    /// Creates a checkout for `path`.
    ///
    /// The path is normalised lexically (trailing separators and `.`
    /// components removed). Symlinks are deliberately not resolved here; that
    /// is a filesystem concern for the infrastructure layer.
    pub fn new(path: impl AsRef<Path>, now: Timestamp) -> Result<Self, CheckoutPathError> {
        Ok(Self {
            id: LocalCheckoutId::generate(),
            repository_id: None,
            path: normalise_path(path.as_ref())?,
            display_name: None,
            last_discovered_at: now,
        })
    }
}

fn normalise_path(path: &Path) -> Result<PathBuf, CheckoutPathError> {
    if !path.is_absolute() {
        return Err(CheckoutPathError::NotAbsolute);
    }
    if path.components().any(|c| matches!(c, Component::ParentDir)) {
        return Err(CheckoutPathError::ContainsParentDirectory);
    }
    Ok(path.components().collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn now() -> Timestamp {
        Timestamp::from_unix_millis(1)
    }

    #[test]
    fn normalises_trailing_separators_and_dots() {
        let c = LocalCheckout::new("/home/dev/./my repo/", now()).unwrap();
        assert_eq!(c.path, Path::new("/home/dev/my repo"));
    }

    #[test]
    fn rejects_relative_paths() {
        assert_eq!(
            LocalCheckout::new("repo", now()),
            Err(CheckoutPathError::NotAbsolute)
        );
    }

    #[test]
    fn rejects_parent_directory_components() {
        assert_eq!(
            LocalCheckout::new("/home/dev/../other", now()),
            Err(CheckoutPathError::ContainsParentDirectory)
        );
    }
}
