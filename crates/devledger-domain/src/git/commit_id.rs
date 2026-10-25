use std::fmt;

/// A full Git object id: 40 (SHA-1) or 64 (SHA-256) lowercase hex digits.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct CommitId(String);

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("not a valid commit id")]
pub struct InvalidCommitId;

impl CommitId {
    pub fn parse(text: &str) -> Result<Self, InvalidCommitId> {
        let valid_len = matches!(text.len(), 40 | 64);
        if valid_len && text.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')) {
            Ok(Self(text.to_owned()))
        } else {
            Err(InvalidCommitId)
        }
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The conventional 7-character abbreviation.
    #[must_use]
    pub fn short(&self) -> &str {
        &self.0[..7]
    }
}

impl fmt::Display for CommitId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_sha1_and_sha256_lengths() {
        assert!(CommitId::parse(&"a".repeat(40)).is_ok());
        assert!(CommitId::parse(&"0".repeat(64)).is_ok());
    }

    #[test]
    fn rejects_bad_length_case_and_characters() {
        assert!(CommitId::parse("abc").is_err());
        assert!(CommitId::parse(&"A".repeat(40)).is_err());
        assert!(CommitId::parse(&"g".repeat(40)).is_err());
        assert!(CommitId::parse("").is_err());
    }

    #[test]
    fn short_form_has_seven_characters() {
        let id = CommitId::parse(&format!("1234567{}", "0".repeat(33))).unwrap();
        assert_eq!(id.short(), "1234567");
    }
}
