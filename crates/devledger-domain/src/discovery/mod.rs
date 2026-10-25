//! Repository discovery settings.

use std::path::{Path, PathBuf};

use crate::common::{PathError, Timestamp, normalise_absolute};

/// A directory the user wants searched for Git repositories.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiscoveryRoot {
    pub path: PathBuf,
    pub added_at: Timestamp,
}

/// A directory that discovery must never enter, even below a root.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiscoveryExclusion {
    pub path: PathBuf,
    pub added_at: Timestamp,
}

impl DiscoveryRoot {
    pub fn new(path: &Path, now: Timestamp) -> Result<Self, PathError> {
        Ok(Self {
            path: normalise_absolute(path)?,
            added_at: now,
        })
    }
}

impl DiscoveryExclusion {
    pub fn new(path: &Path, now: Timestamp) -> Result<Self, PathError> {
        Ok(Self {
            path: normalise_absolute(path)?,
            added_at: now,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_are_normalised_and_must_be_absolute() {
        let now = Timestamp::from_unix_millis(1);
        assert_eq!(
            DiscoveryRoot::new(Path::new("/src/"), now).unwrap().path,
            Path::new("/src")
        );
        assert_eq!(
            DiscoveryRoot::new(Path::new("src"), now),
            Err(PathError::NotAbsolute)
        );
        assert!(DiscoveryExclusion::new(Path::new("/src/../etc"), now).is_err());
    }
}
