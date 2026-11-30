use super::JournalError;

/// The longest an entry's title can be, in characters.
pub const MAX_TITLE_CHARS: usize = 200;
const MAX_BRANCH_CHARS: usize = 255;

/// A journal entry's title: one non-empty line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EntryTitle(String);

impl EntryTitle {
    pub fn new(raw: &str) -> Result<Self, JournalError> {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return Err(JournalError::EmptyTitle);
        }
        if trimmed.chars().any(char::is_control) {
            return Err(JournalError::TitleControlCharacters);
        }
        if trimmed.chars().count() > MAX_TITLE_CHARS {
            return Err(JournalError::TitleTooLong {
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

impl std::fmt::Display for EntryTitle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

/// A commit an entry is about: an abbreviated or full hash. Whether it exists
/// in any repository is not checked here; Git is the authority for that.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommitRef(String);

impl CommitRef {
    pub fn new(raw: &str) -> Result<Self, JournalError> {
        let text = raw.trim().to_ascii_lowercase();
        let valid = (7..=64).contains(&text.len()) && text.bytes().all(|b| b.is_ascii_hexdigit());
        if valid {
            Ok(Self(text))
        } else {
            Err(JournalError::InvalidCommit)
        }
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// A branch an entry is about. Only the shape is checked: names Git itself
/// would refuse (spaces, `..`, a leading `-`, control characters) are refused
/// here too, so a stored name can never be mistaken for a command-line option.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BranchRef(String);

impl BranchRef {
    pub fn new(raw: &str) -> Result<Self, JournalError> {
        let text = raw.trim();
        let bad = text.is_empty()
            || text.chars().count() > MAX_BRANCH_CHARS
            || text.starts_with('-')
            || text.starts_with('/')
            || text.ends_with('/')
            || text.ends_with('.')
            || text.contains("..")
            || text.contains("//")
            || text.contains("@{")
            || text
                .chars()
                .any(|c| c.is_control() || c.is_whitespace() || "~^:?*[\\".contains(c));
        if bad {
            Err(JournalError::InvalidBranch)
        } else {
            Ok(Self(text.to_owned()))
        }
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn titles_are_trimmed_single_lines() {
        assert_eq!(
            EntryTitle::new("  Fixed it  ").unwrap().as_str(),
            "Fixed it"
        );
        assert_eq!(EntryTitle::new(" \t"), Err(JournalError::EmptyTitle));
        assert_eq!(
            EntryTitle::new("two\nlines"),
            Err(JournalError::TitleControlCharacters)
        );
        assert!(EntryTitle::new(&"é".repeat(200)).is_ok());
        assert_eq!(
            EntryTitle::new(&"é".repeat(201)),
            Err(JournalError::TitleTooLong { max: 200 })
        );
    }

    #[test]
    fn commit_references_are_hex_of_a_sensible_length() {
        assert_eq!(CommitRef::new(" ABCDEF1 ").unwrap().as_str(), "abcdef1");
        assert!(CommitRef::new(&"a".repeat(40)).is_ok());
        assert!(CommitRef::new(&"a".repeat(64)).is_ok());
        for bad in ["", "abc123", "xyz1234", &"a".repeat(65), "abcdef1 ; rm"] {
            assert_eq!(
                CommitRef::new(bad),
                Err(JournalError::InvalidCommit),
                "{bad:?}"
            );
        }
    }

    #[test]
    fn branch_names_must_look_like_git_would_accept_them() {
        for good in ["main", "feature/login", "release-1.2", "user/fix_#12"] {
            assert!(BranchRef::new(good).is_ok(), "{good}");
        }
        for bad in [
            "",
            "-force",
            "--upload-pack=x",
            "/lead",
            "trail/",
            "end.",
            "a..b",
            "a//b",
            "has space",
            "tab\there",
            "a~1",
            "a^",
            "a:b",
            "a?",
            "a*",
            "a[0]",
            "a\\b",
            "x@{1}",
        ] {
            assert_eq!(
                BranchRef::new(bad),
                Err(JournalError::InvalidBranch),
                "{bad:?}"
            );
        }
    }
}
