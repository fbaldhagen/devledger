use devledger_application::ports::{
    CredentialError, CredentialResult, CredentialStore, SecretToken, StorageKind,
};
use keyring::Entry;

/// Stores secrets in the system keyring (the freedesktop Secret Service:
/// GNOME Keyring, `KWallet`, `KeePassXC`...).
#[derive(Debug, Clone)]
pub struct KeyringStore {
    service: String,
}

impl KeyringStore {
    #[must_use]
    pub fn new(service: &str) -> Self {
        Self {
            service: service.to_owned(),
        }
    }

    /// Whether a keyring is reachable and unlocked enough to answer.
    /// Reading a probe entry that does not exist is a harmless way to ask.
    #[must_use]
    pub fn is_usable(&self) -> bool {
        match Entry::new(&self.service, "availability-probe").and_then(|entry| entry.get_password())
        {
            Ok(_) | Err(keyring::Error::NoEntry) => true,
            Err(error) => {
                tracing::debug!(%error, "keyring is not usable");
                false
            }
        }
    }

    fn entry(&self, account: &str) -> CredentialResult<Entry> {
        Entry::new(&self.service, account).map_err(|error| map_error(&error))
    }
}

impl CredentialStore for KeyringStore {
    fn kind(&self) -> StorageKind {
        StorageKind::Keyring
    }

    fn save(&self, account: &str, token: &SecretToken) -> CredentialResult<()> {
        self.entry(account)?
            .set_password(token.expose())
            .map_err(|error| map_error(&error))
    }

    fn load(&self, account: &str) -> CredentialResult<Option<SecretToken>> {
        match self.entry(account)?.get_password() {
            Ok(secret) => Ok(SecretToken::new(secret).ok()),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(error) => Err(map_error(&error)),
        }
    }

    fn delete(&self, account: &str) -> CredentialResult<()> {
        match self.entry(account)?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(error) => Err(map_error(&error)),
        }
    }
}

/// Logs the cause (which never contains the secret) and returns a coarse error.
fn map_error(error: &keyring::Error) -> CredentialError {
    tracing::debug!(%error, "keyring operation failed");
    match *error {
        keyring::Error::NoStorageAccess(_) | keyring::Error::PlatformFailure(_) => {
            CredentialError::Unavailable
        }
        _ => CredentialError::Failed,
    }
}
