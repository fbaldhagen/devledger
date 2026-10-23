/// Reasons a raw string is not a valid display name.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum NameError {
    #[error("name must not be empty")]
    Empty,
    #[error("name must be at most {max} characters")]
    TooLong { max: usize },
    #[error("name must not contain control characters")]
    ContainsControlCharacters,
}

/// Trims `raw` and validates it as a display name of at most `max` characters.
pub(crate) fn normalise_name(raw: &str, max: usize) -> Result<String, NameError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(NameError::Empty);
    }
    if trimmed.chars().count() > max {
        return Err(NameError::TooLong { max });
    }
    if trimmed.chars().any(char::is_control) {
        return Err(NameError::ContainsControlCharacters);
    }
    Ok(trimmed.to_owned())
}
