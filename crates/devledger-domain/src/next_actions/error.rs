/// Why next-action input cannot be stored.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum NextActionError {
    #[error("the title must not be empty")]
    EmptyTitle,
    #[error("the title must be at most {max} characters")]
    TitleTooLong { max: usize },
    #[error("the title must not contain control characters")]
    TitleControlCharacters,
    #[error("the description is too large (at most {max} bytes)")]
    DescriptionTooLarge { max: usize },
    #[error("the description must not contain NUL characters")]
    DescriptionNul,
    #[error("the decision belongs to a different project")]
    DecisionInOtherProject,
    #[error("the task belongs to a different project")]
    TaskInOtherProject,
}
