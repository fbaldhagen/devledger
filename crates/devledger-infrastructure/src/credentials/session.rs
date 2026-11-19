use std::collections::HashMap;
use std::sync::{Mutex, PoisonError};

use devledger_application::ports::{CredentialResult, CredentialStore, SecretToken, StorageKind};

/// Holds secrets in memory only. They disappear when DevLedger exits.
#[derive(Debug, Default)]
pub struct SessionStore {
    secrets: Mutex<HashMap<String, SecretToken>>,
}

impl CredentialStore for SessionStore {
    fn kind(&self) -> StorageKind {
        StorageKind::SessionOnly
    }

    fn save(&self, account: &str, token: &SecretToken) -> CredentialResult<()> {
        self.secrets
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(account.to_owned(), token.clone());
        Ok(())
    }

    fn load(&self, account: &str) -> CredentialResult<Option<SecretToken>> {
        Ok(self
            .secrets
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(account)
            .cloned())
    }

    fn delete(&self, account: &str) -> CredentialResult<()> {
        self.secrets
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(account);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stores_loads_and_deletes_per_account() {
        let store = SessionStore::default();
        let token = SecretToken::new("secret").unwrap();

        assert_eq!(store.load("github").unwrap(), None);
        store.save("github", &token).unwrap();
        assert_eq!(store.load("github").unwrap(), Some(token));
        assert_eq!(store.load("other").unwrap(), None);

        store.delete("github").unwrap();
        store.delete("github").unwrap();
        assert_eq!(store.load("github").unwrap(), None);
        assert_eq!(store.kind(), StorageKind::SessionOnly);
    }

    #[test]
    fn debug_output_never_shows_secrets() {
        let store = SessionStore::default();
        store
            .save("github", &SecretToken::new("topsecret").unwrap())
            .unwrap();
        assert!(!format!("{store:?}").contains("topsecret"));
    }
}
