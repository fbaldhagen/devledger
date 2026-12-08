/// Why Kanban input cannot be stored.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum KanbanError {
    #[error("the column name must not be empty")]
    EmptyColumnName,
    #[error("the column name must be at most {max} characters")]
    ColumnNameTooLong { max: usize },
    #[error("the column name must not contain control characters")]
    ColumnNameControlCharacters,
    #[error("the project already has a column with that name")]
    DuplicateColumnName,
    #[error("a board can have at most {max} columns")]
    TooManyColumns { max: usize },
    #[error("only an empty column can be deleted")]
    ColumnNotEmpty,
    #[error("a board needs at least one column")]
    LastColumn,
    #[error("that column belongs to a different project")]
    ColumnInOtherProject,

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
}
