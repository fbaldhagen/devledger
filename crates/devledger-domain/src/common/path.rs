use std::path::{Component, Path, PathBuf};

/// Why a path cannot be used to identify something on disk.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum PathError {
    #[error("path must be absolute")]
    NotAbsolute,
    #[error("path must not contain `..` components")]
    ContainsParentDirectory,
}

/// Validates that `path` is absolute and free of `..`, and normalises it
/// lexically (trailing separators and `.` components removed).
///
/// Symlinks are deliberately not resolved: that is a filesystem concern for
/// the infrastructure layer. Paths may be any byte sequence valid on Linux.
pub fn normalise_absolute(path: &Path) -> Result<PathBuf, PathError> {
    if !path.is_absolute() {
        return Err(PathError::NotAbsolute);
    }
    if path.components().any(|c| matches!(c, Component::ParentDir)) {
        return Err(PathError::ContainsParentDirectory);
    }
    Ok(path.components().collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalises_trailing_separators_and_dots() {
        assert_eq!(
            normalise_absolute(Path::new("/home/dev/./my repo/")),
            Ok(PathBuf::from("/home/dev/my repo"))
        );
    }

    #[test]
    fn rejects_relative_and_parent_components() {
        assert_eq!(
            normalise_absolute(Path::new("repo")),
            Err(PathError::NotAbsolute)
        );
        assert_eq!(
            normalise_absolute(Path::new("/a/../b")),
            Err(PathError::ContainsParentDirectory)
        );
    }
}
