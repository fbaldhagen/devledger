use std::fmt;

use crate::common::{NameError, normalise_name};

/// Maximum number of Unicode scalar values allowed in a repository name.
pub const MAX_REPOSITORY_NAME_LEN: usize = 255;

/// A validated repository display name (not required to be unique).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RepositoryName(String);

impl RepositoryName {
    pub fn new(raw: impl AsRef<str>) -> Result<Self, NameError> {
        normalise_name(raw.as_ref(), MAX_REPOSITORY_NAME_LEN).map(Self)
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for RepositoryName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_like_other_display_names() {
        assert_eq!(RepositoryName::new(" api ").unwrap().as_str(), "api");
        assert_eq!(RepositoryName::new(""), Err(NameError::Empty));
        assert!(RepositoryName::new("x".repeat(MAX_REPOSITORY_NAME_LEN + 1)).is_err());
    }
}
