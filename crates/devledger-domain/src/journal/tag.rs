use super::JournalError;

/// The most tags one entry can carry.
pub const MAX_TAGS: usize = 20;
/// The longest a tag can be, in characters.
pub const MAX_TAG_CHARS: usize = 40;

/// A label on a journal entry, in its one canonical spelling.
///
/// Typing `#Bug Fix` and `bug-fix` mean the same tag: leading `#` are
/// dropped, case is folded, and runs of whitespace become a single `-`.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Tag(String);

impl Tag {
    pub fn new(raw: &str) -> Result<Self, JournalError> {
        let trimmed = raw.trim().trim_start_matches('#').trim();
        if trimmed.is_empty() {
            return Err(JournalError::EmptyTag);
        }
        if trimmed.chars().any(|c| c.is_control() || c == ',') {
            return Err(JournalError::TagCharacters);
        }
        let canonical = trimmed
            .to_lowercase()
            .split_whitespace()
            .collect::<Vec<_>>()
            .join("-");
        if canonical.chars().count() > MAX_TAG_CHARS {
            return Err(JournalError::TagTooLong { max: MAX_TAG_CHARS });
        }
        Ok(Self(canonical))
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Reads a comma- or line-separated list of tags as a person types it.
    /// Blank pieces are ignored and repeats are dropped (first one wins).
    pub fn parse_list(raw: &str) -> Result<Vec<Self>, JournalError> {
        let pieces: Vec<&str> = raw
            .split([',', '\n'])
            .map(str::trim)
            .filter(|piece| !piece.is_empty())
            .collect();
        Self::from_raw(pieces)
    }

    /// Canonicalises a list of raw tags, dropping repeats, and enforces
    /// [`MAX_TAGS`].
    pub fn from_raw<'a>(raw: impl IntoIterator<Item = &'a str>) -> Result<Vec<Self>, JournalError> {
        let mut tags: Vec<Self> = Vec::new();
        for piece in raw {
            let tag = Self::new(piece)?;
            if !tags.contains(&tag) {
                tags.push(tag);
            }
        }
        if tags.len() > MAX_TAGS {
            return Err(JournalError::TooManyTags { max: MAX_TAGS });
        }
        Ok(tags)
    }
}

impl std::fmt::Display for Tag {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spellings_of_one_tag_become_one_tag() {
        for raw in ["Bug Fix", "#bug-fix", "  ##BUG   FIX "] {
            assert_eq!(Tag::new(raw).unwrap().as_str(), "bug-fix", "{raw:?}");
        }
        assert_eq!(Tag::new("área/UI").unwrap().as_str(), "área/ui");
    }

    #[test]
    fn unusable_tags_are_refused() {
        for raw in ["", "   ", "#", "##  "] {
            assert_eq!(Tag::new(raw), Err(JournalError::EmptyTag), "{raw:?}");
        }
        // Control characters (tabs and newlines included) are refused outright.
        for raw in ["a,b", "bell\u{7}", "new\nline", "bug\tfix"] {
            assert_eq!(Tag::new(raw), Err(JournalError::TagCharacters), "{raw:?}");
        }
        assert_eq!(
            Tag::new(&"x".repeat(41)),
            Err(JournalError::TagTooLong { max: 40 })
        );
        assert!(Tag::new(&"x".repeat(40)).is_ok());
    }

    #[test]
    fn lists_ignore_blanks_and_repeats_and_keep_the_first_order() {
        let tags = Tag::parse_list(" rust, #Rust ,, bug fix\nrust,perf ").unwrap();
        let text: Vec<_> = tags.iter().map(Tag::as_str).collect();
        assert_eq!(text, ["rust", "bug-fix", "perf"]);
        assert!(Tag::parse_list("").unwrap().is_empty());
        assert!(Tag::parse_list(" , ,\n").unwrap().is_empty());
    }

    #[test]
    fn too_many_tags_are_refused_but_repeats_do_not_count() {
        let many = (0..21)
            .map(|n| format!("t{n}"))
            .collect::<Vec<_>>()
            .join(",");
        assert_eq!(
            Tag::parse_list(&many),
            Err(JournalError::TooManyTags { max: 20 })
        );
        let repeats: String = (0..50).map(|_| "same,").collect();
        assert_eq!(Tag::parse_list(&repeats).unwrap().len(), 1);
    }
}
