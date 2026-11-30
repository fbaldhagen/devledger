/// Why journal input cannot be stored.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum JournalError {
    #[error("the title must not be empty")]
    EmptyTitle,
    #[error("the title must be at most {max} characters")]
    TitleTooLong { max: usize },
    #[error("the title must not contain control characters")]
    TitleControlCharacters,
    #[error("the entry is too large (at most {max} bytes)")]
    BodyTooLarge { max: usize },
    #[error("the entry must not contain NUL characters")]
    BodyNul,
    #[error("a tag must not be empty")]
    EmptyTag,
    #[error("a tag must be at most {max} characters")]
    TagTooLong { max: usize },
    #[error("a tag must not contain control characters or commas")]
    TagCharacters,
    #[error("an entry can have at most {max} tags")]
    TooManyTags { max: usize },
    #[error("a commit reference is 7 to 64 hexadecimal characters")]
    InvalidCommit,
    #[error("that is not a usable branch name")]
    InvalidBranch,
}
