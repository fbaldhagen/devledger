use super::DecisionError;

/// The longest a decision's title can be, in characters.
pub const MAX_TITLE_CHARS: usize = 200;

/// A decision's title: one non-empty line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DecisionTitle(String);

impl DecisionTitle {
    pub fn new(raw: &str) -> Result<Self, DecisionError> {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return Err(DecisionError::EmptyTitle);
        }
        if trimmed.chars().any(char::is_control) {
            return Err(DecisionError::TitleControlCharacters);
        }
        if trimmed.chars().count() > MAX_TITLE_CHARS {
            return Err(DecisionError::TitleTooLong {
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

impl std::fmt::Display for DecisionTitle {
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
            DecisionTitle::new("  Use SQLite ").unwrap().as_str(),
            "Use SQLite"
        );
        assert_eq!(DecisionTitle::new(" \t"), Err(DecisionError::EmptyTitle));
        assert_eq!(
            DecisionTitle::new("two\nlines"),
            Err(DecisionError::TitleControlCharacters)
        );
        assert!(DecisionTitle::new(&"é".repeat(200)).is_ok());
        assert_eq!(
            DecisionTitle::new(&"é".repeat(201)),
            Err(DecisionError::TitleTooLong { max: 200 })
        );
    }
}
