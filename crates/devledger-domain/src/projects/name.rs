use std::fmt;

/// Maximum number of Unicode scalar values allowed in a project name.
pub const MAX_PROJECT_NAME_LEN: usize = 120;

/// A validated, trimmed, non-empty project name.
///
/// Names are display labels, not identifiers: they are intentionally not
/// required to be unique.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ProjectName(String);

/// Reasons a raw string is not a valid [`ProjectName`].
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ProjectNameError {
    #[error("project name must not be empty")]
    Empty,
    #[error("project name must be at most {max} characters")]
    TooLong { max: usize },
    #[error("project name must not contain control characters")]
    ContainsControlCharacters,
}

impl ProjectName {
    /// Validates `raw` and returns a trimmed [`ProjectName`].
    pub fn new(raw: impl AsRef<str>) -> Result<Self, ProjectNameError> {
        let trimmed = raw.as_ref().trim();
        if trimmed.is_empty() {
            return Err(ProjectNameError::Empty);
        }
        if trimmed.chars().count() > MAX_PROJECT_NAME_LEN {
            return Err(ProjectNameError::TooLong {
                max: MAX_PROJECT_NAME_LEN,
            });
        }
        if trimmed.chars().any(char::is_control) {
            return Err(ProjectNameError::ContainsControlCharacters);
        }
        Ok(Self(trimmed.to_owned()))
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
        assert_eq!(ProjectName::new(""), Err(ProjectNameError::Empty));
        assert_eq!(ProjectName::new("   \t"), Err(ProjectNameError::Empty));
    }

    #[test]
    fn rejects_control_characters() {
        assert_eq!(
            ProjectName::new("bad\u{0007}name"),
            Err(ProjectNameError::ContainsControlCharacters)
        );
    }

    #[test]
    fn length_is_counted_in_characters_not_bytes() {
        let at_limit = "é".repeat(MAX_PROJECT_NAME_LEN);
        assert!(ProjectName::new(&at_limit).is_ok());

        let over_limit = "é".repeat(MAX_PROJECT_NAME_LEN + 1);
        assert_eq!(
            ProjectName::new(&over_limit),
            Err(ProjectNameError::TooLong {
                max: MAX_PROJECT_NAME_LEN
            })
        );
    }

    #[test]
    fn displays_the_trimmed_value() {
        assert_eq!(ProjectName::new(" x ").unwrap().to_string(), "x");
    }
}
