use super::KanbanError;

/// The longest a task's title can be, in characters.
pub const MAX_TITLE_CHARS: usize = 200;

/// A task's title: one non-empty line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaskTitle(String);

impl TaskTitle {
    pub fn new(raw: &str) -> Result<Self, KanbanError> {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return Err(KanbanError::EmptyTitle);
        }
        if trimmed.chars().any(char::is_control) {
            return Err(KanbanError::TitleControlCharacters);
        }
        if trimmed.chars().count() > MAX_TITLE_CHARS {
            return Err(KanbanError::TitleTooLong {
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

impl std::fmt::Display for TaskTitle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn titles_are_trimmed_single_lines() {
        assert_eq!(TaskTitle::new("  Fix it  ").unwrap().as_str(), "Fix it");
        assert_eq!(TaskTitle::new(" \t"), Err(KanbanError::EmptyTitle));
        assert_eq!(
            TaskTitle::new("two\nlines"),
            Err(KanbanError::TitleControlCharacters)
        );
        assert!(TaskTitle::new(&"é".repeat(200)).is_ok());
        assert_eq!(
            TaskTitle::new(&"é".repeat(201)),
            Err(KanbanError::TitleTooLong { max: 200 })
        );
    }
}
