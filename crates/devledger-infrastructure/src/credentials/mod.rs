//! Secret storage: the system keyring, with a memory-only fallback.
//!
//! Secrets are never written to ordinary files, the database, logs or
//! command-line arguments.

mod keyring_store;
mod session;

use std::sync::Arc;

use devledger_application::ports::CredentialStore;

pub use keyring_store::KeyringStore;
pub use session::SessionStore;

/// The system keyring when one is usable, otherwise memory-only storage.
///
/// Probing touches D-Bus, so call this from a context where blocking is fine
/// (startup, or a blocking task).
#[must_use]
pub fn best_available(service: &str) -> Arc<dyn CredentialStore> {
    let keyring = KeyringStore::new(service);
    if keyring.is_usable() {
        tracing::info!("using the system keyring for secrets");
        Arc::new(keyring)
    } else {
        tracing::warn!(
            "no usable system keyring; secrets will be kept in memory for this session only"
        );
        Arc::new(SessionStore::default())
    }
}
