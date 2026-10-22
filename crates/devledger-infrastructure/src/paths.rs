use std::path::{Path, PathBuf};

use directories::ProjectDirs;

const QUALIFIER: &str = "org";
const ORGANIZATION: &str = "devledger";
const APPLICATION: &str = "devledger";
const DATABASE_FILE_NAME: &str = "devledger.db";

/// XDG-compliant directories used by DevLedger.
///
/// On Linux these resolve to `$XDG_CONFIG_HOME/devledger`,
/// `$XDG_DATA_HOME/devledger` and `$XDG_CACHE_HOME/devledger`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppDirs {
    config: PathBuf,
    data: PathBuf,
    cache: PathBuf,
}

/// Raised when the platform provides no usable home directory.
#[derive(Debug, thiserror::Error)]
#[error("could not determine the user's home directory")]
pub struct HomeDirectoryUnavailable;

impl AppDirs {
    /// Resolves directories from the current user's environment.
    pub fn from_environment() -> Result<Self, HomeDirectoryUnavailable> {
        let dirs = ProjectDirs::from(QUALIFIER, ORGANIZATION, APPLICATION)
            .ok_or(HomeDirectoryUnavailable)?;
        Ok(Self::from_roots(
            dirs.config_dir(),
            dirs.data_dir(),
            dirs.cache_dir(),
        ))
    }

    /// Builds directories from explicit roots (used by tests and tooling).
    #[must_use]
    pub fn from_roots(config: &Path, data: &Path, cache: &Path) -> Self {
        Self {
            config: config.to_owned(),
            data: data.to_owned(),
            cache: cache.to_owned(),
        }
    }

    #[must_use]
    pub fn config_dir(&self) -> &Path {
        &self.config
    }

    #[must_use]
    pub fn data_dir(&self) -> &Path {
        &self.data
    }

    #[must_use]
    pub fn cache_dir(&self) -> &Path {
        &self.cache
    }

    /// Location of the application-owned SQLite database.
    #[must_use]
    pub fn database_path(&self) -> PathBuf {
        self.data.join(DATABASE_FILE_NAME)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn database_lives_in_the_data_directory() {
        let dirs = AppDirs::from_roots(
            Path::new("/cfg"),
            Path::new("/data with space"),
            Path::new("/cache"),
        );
        assert_eq!(
            dirs.database_path(),
            Path::new("/data with space/devledger.db")
        );
        assert_eq!(dirs.config_dir(), Path::new("/cfg"));
        assert_eq!(dirs.cache_dir(), Path::new("/cache"));
    }
}
