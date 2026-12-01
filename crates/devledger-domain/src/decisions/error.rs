use super::TextField;

/// Why decision input cannot be stored.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum DecisionError {
    #[error("the title must not be empty")]
    EmptyTitle,
    #[error("the title must be at most {max} characters")]
    TitleTooLong { max: usize },
    #[error("the title must not contain control characters")]
    TitleControlCharacters,
    #[error("the {field} text is too large (at most {max} bytes)")]
    TextTooLarge { field: TextField, max: usize },
    #[error("the {field} text must not contain NUL characters")]
    TextNul { field: TextField },
    #[error("a decision belongs to a project")]
    MissingProject,
    #[error("a decision cannot move to another project")]
    ProjectCannotChange,
    #[error("only a superseded decision can name the decision that replaced it")]
    ReplacementNeedsSupersededStatus,
    #[error("a decision cannot replace itself")]
    ReplacesItself,
    #[error("a decision can link to at most {max} journal entries")]
    TooManyRelatedEntries { max: usize },
}
