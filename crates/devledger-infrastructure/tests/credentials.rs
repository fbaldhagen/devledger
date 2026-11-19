//! Credential storage. The keyring round trip needs a running Secret Service
//! (GNOME Keyring or similar) and is ignored by default:
//!
//! ```sh
//! # a headless session with a default keyring:
//! mkdir -p ~/.local/share/keyrings && echo -n login > ~/.local/share/keyrings/default
//! dbus-run-session -- sh -c 'echo -n pw | gnome-keyring-daemon --unlock --components=secrets -f & \
//!   sleep 3; cargo test -p devledger-infrastructure --test credentials -- --include-ignored'
//! ```

use std::time::Duration;

use devledger_application::ports::{CredentialStore, SecretToken, StorageKind};
use devledger_infrastructure::credentials::{KeyringStore, SessionStore, best_available};

fn unique_account() -> String {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    format!("test-{}-{nanos}", std::process::id())
}

/// With or without a keyring, choosing a store must neither hang nor panic.
#[tokio::test(flavor = "multi_thread")]
async fn choosing_a_store_always_returns_promptly_with_a_working_store() {
    let store = tokio::time::timeout(
        Duration::from_secs(20),
        tokio::task::spawn_blocking(|| best_available("devledger-test")),
    )
    .await
    .expect("probing the keyring must not hang")
    .unwrap();

    let account = unique_account();
    let token = SecretToken::new("round-trip-secret").unwrap();
    let result = tokio::task::spawn_blocking(move || {
        store.save(&account, &token).unwrap();
        let loaded = store.load(&account).unwrap();
        store.delete(&account).unwrap();
        let gone = store.load(&account).unwrap().is_none();
        (store.kind(), loaded.map(|t| t.expose().to_owned()), gone)
    })
    .await
    .unwrap();

    assert!(matches!(
        result.0,
        StorageKind::Keyring | StorageKind::SessionOnly
    ));
    assert_eq!(result.1.as_deref(), Some("round-trip-secret"));
    assert!(result.2, "deleted secrets are gone");
}

#[test]
fn the_session_store_is_a_valid_fallback_on_its_own() {
    let store = SessionStore::default();
    let token = SecretToken::new("x").unwrap();
    store.save("a", &token).unwrap();
    assert_eq!(store.load("a").unwrap(), Some(token));
    assert_eq!(store.kind(), StorageKind::SessionOnly);
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs a running Secret Service (see the module docs)"]
async fn the_real_keyring_round_trips_overwrites_and_deletes() {
    let outcome = tokio::task::spawn_blocking(|| {
        let store = KeyringStore::new("devledger-test");
        assert!(
            store.is_usable(),
            "a Secret Service must be reachable for this test"
        );
        let account = unique_account();

        assert_eq!(store.load(&account).unwrap(), None);
        store
            .save(&account, &SecretToken::new("first").unwrap())
            .unwrap();
        assert_eq!(store.load(&account).unwrap().unwrap().expose(), "first");
        store
            .save(&account, &SecretToken::new("second").unwrap())
            .unwrap();
        assert_eq!(store.load(&account).unwrap().unwrap().expose(), "second");
        store.delete(&account).unwrap();
        store.delete(&account).unwrap(); // deleting twice is fine
        assert_eq!(store.load(&account).unwrap(), None);
        assert_eq!(store.kind(), StorageKind::Keyring);
    })
    .await;
    outcome.unwrap();
}
