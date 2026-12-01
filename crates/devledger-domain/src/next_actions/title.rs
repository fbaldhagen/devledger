use super::NextActionError;

/// The longest an action's title can be, in characters.
pub const MAX_TITLE_CHARS: usize = 200;

/// A next action's title: one non-empty line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActionTitle(String);

impl ActionTitle {
    pub fn new(raw: &str) -> Result<Self, NextActionError> {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return Err(NextActionError::EmptyTitle);
        }
        if trimmed.chars().any(char::is_control) {
            return Err(NextActionError::TitleControlCharacters);
        }
        if trimmed.chars().count() > MAX_TITLE_CHARS {
            return Err(NextActionError::TitleTooLong {
                max: MAX_TITLE_CHARS,
            });
        }
        Ok(Self(trimmed.to_owned()))
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Display for ActionTitle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn titles_are_trimmed_single_lines() {
        assert_eq!(
            ActionTitle::new("  Write the test  ").unwrap().as_str(),
            "Write the test"
        );
        assert_eq!(ActionTitle::new(" \t"), Err(NextActionError::EmptyTitle));
        assert_eq!(
            ActionTitle::new("two\nlines"),
            Err(NextActionError::TitleControlCharacters)
        );
        assert!(ActionTitle::new(&"é".repeat(200)).is_ok());
        assert_eq!(
            ActionTitle::new(&"é".repeat(201)),
            Err(NextActionError::TitleTooLong { max: 200 })
        );
    }
}
