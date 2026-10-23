use std::fmt;

use crate::common::{NameError, normalise_name};

/// Maximum number of Unicode scalar values allowed in a project name.
pub const MAX_PROJECT_NAME_LEN: usize = 120;

/// A validated, trimmed, non-empty project name.
///
/// Names are display labels, not identifiers: they are intentionally not
/// required to be unique.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ProjectName(String);

impl ProjectName {
    /// Validates `raw` and returns a trimmed [`ProjectName`].
    pub fn new(raw: impl AsRef<str>) -> Result<Self, NameError> {
        normalise_name(raw.as_ref(), MAX_PROJECT_NAME_LEN).map(Self)
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for ProjectName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trims_surrounding_whitespace() {
        let name = ProjectName::new("  Ledger \n").unwrap();
        assert_eq!(name.as_str(), "Ledger");
    }

    #[test]
    fn rejects_empty_and_blank() {
        assert_eq!(ProjectName::new(""), Err(NameError::Empty));
        assert_eq!(ProjectName::new("   \t"), Err(NameError::Empty));
    }

    #[test]
    fn rejects_control_characters() {
        assert_eq!(
            ProjectName::new("bad\u{0007}name"),
            Err(NameError::ContainsControlCharacters)
        );
    }

    #[test]
    fn length_is_counted_in_characters_not_bytes() {
        let at_limit = "é".repeat(MAX_PROJECT_NAME_LEN);
        assert!(ProjectName::new(&at_limit).is_ok());

        let over_limit = "é".repeat(MAX_PROJECT_NAME_LEN + 1);
        assert_eq!(
            ProjectName::new(&over_limit),
            Err(NameError::TooLong {
                max: MAX_PROJECT_NAME_LEN
            })
        );
    }

    #[test]
    fn displays_the_trimmed_value() {
        assert_eq!(ProjectName::new(" x ").unwrap().to_string(), "x");
    }
}
