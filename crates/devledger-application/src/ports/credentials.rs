use std::fmt;

use zeroize::Zeroizing;

/// An access token or similar secret.
///
/// Deliberately awkward to leak: `Debug` redacts it, there is no `Display`,
/// no serialisation, and the memory is wiped when it is dropped. The only way
/// to read it is the explicit [`expose`](Self::expose).
#[derive(Clone)]
pub struct SecretToken(Zeroizing<String>);

/// An empty or whitespace-only secret is never valid.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("the token is empty")]
pub struct EmptyToken;

impl SecretToken {
    /// Wraps `value`, trimming surrounding whitespace (a common paste artefact).
    pub fn new(value: impl Into<String>) -> Result<Self, EmptyToken> {
        let value: String = value.into();
        let trimmed = value.trim();
        if trimmed.is_empty() {
            return Err(EmptyToken);
        }
        Ok(Self(Zeroizing::new(trimmed.to_owned())))
    }

    /// The secret itself. Call only where it is actually sent or stored.
    #[must_use]
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for SecretToken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SecretToken(<redacted>)")
    }
}

impl PartialEq for SecretToken {
    fn eq(&self, other: &Self) -> bool {
        // Not constant-time; tokens are only compared in tests and for change detection.
        self.0.as_str() == other.0.as_str()
    }
}

/// Where secrets are kept.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StorageKind {
    /// The operating system's keyring (Secret Service on Linux).
    Keyring,
    /// Memory only, forgotten when DevLedger exits. Used when no keyring is
    /// available, because secrets must never be written to ordinary files.
    SessionOnly,
}

/// Why a credential operation failed. Details are logged by the adapter.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum CredentialError {
    #[error("the system keyring is locked or unavailable")]
    Unavailable,
    #[error("the system keyring reported an error")]
    Failed,
}

pub type CredentialResult<T> = Result<T, CredentialError>;

/// Secure storage for secrets, keyed by an account name (for example
/// `github`). Blocking; call from a worker thread.
pub trait CredentialStore: Send + Sync {
    fn kind(&self) -> StorageKind;
    fn save(&self, account: &str, token: &SecretToken) -> CredentialResult<()>;
    fn load(&self, account: &str) -> CredentialResult<Option<SecretToken>>;
    /// Deleting something that does not exist is not an error.
    fn delete(&self, account: &str) -> CredentialResult<()>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokens_never_appear_in_debug_output() {
        let token = SecretToken::new("ghp_supersecret").unwrap();
        assert_eq!(format!("{token:?}"), "SecretToken(<redacted>)");
        assert!(!format!("{:?}", Some(&token)).contains("supersecret"));
    }

    #[test]
    fn empty_and_blank_tokens_are_rejected_and_padding_is_trimmed() {
        assert_eq!(SecretToken::new("").unwrap_err(), EmptyToken);
        assert_eq!(SecretToken::new(" \n\t").unwrap_err(), EmptyToken);
        assert_eq!(SecretToken::new("  abc\n").unwrap().expose(), "abc");
    }
}
