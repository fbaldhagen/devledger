//! The remote inventory's persistence: provider metadata, the page cache and
//! the synchronisation state, against real SQLite databases.

use devledger_application::ports::{
    ListingPage, ListingUpdate, RemoteInventoryStore, RemoteRepositoryInfo, RemoteSyncState,
    RepositoryStore, StoreError, SyncFailure, SyncOutcome,
};
use devledger_domain::common::Timestamp;
use devledger_domain::repositories::{
    OwnerKind, Provider, RemoteDetails, RemoteRepository, Repository, RepositoryName, Visibility,
};
use devledger_infrastructure::persistence::{SCHEMA_VERSION, SqliteStore};

fn ts(millis: i64) -> Timestamp {
    Timestamp::from_unix_millis(millis)
}

fn store() -> SqliteStore {
    SqliteStore::open_in_memory().unwrap()
}

fn details() -> RemoteDetails {
    RemoteDetails {
        description: Some("A thing".to_owned()),
        language: Some("Rust".to_owned()),
        is_fork: true,
        is_archived: true,
        pushed_at: Some(ts(1_700_000_000_000)),
        owner_kind: OwnerKind::Organization,
        owner_id: 4_000_000_000,
    }
}

fn repo(name: &str, remote_id: &str) -> Repository {
    let mut repo = Repository::new_local(RepositoryName::new(name).unwrap(), "mine", ts(100));
    repo.remote = Some(RemoteRepository {
        provider: Provider::GitHub,
        remote_id: Some(remote_id.to_owned()),
        owner: "octo".to_owned(),
        url: Some(format!("https://github.com/octo/{name}")),
        visibility: Some(Visibility::Private),
        default_branch: Some("main".to_owned()),
        last_synced_at: Some(ts(500)),
        details: Some(details()),
    });
    repo
}

fn info(id: &str, name: &str) -> RemoteRepositoryInfo {
    RemoteRepositoryInfo {
        remote_id: id.to_owned(),
        owner: "octo".to_owned(),
        owner_id: 7,
        owner_kind: OwnerKind::User,
        name: RepositoryName::new(name).unwrap(),
        description: Some(format!("about {name}")),
        url: Some(format!("https://github.com/octo/{name}")),
        visibility: Visibility::Public,
        default_branch: Some("main".to_owned()),
        language: Some("Rust".to_owned()),
        is_fork: false,
        is_archived: false,
        pushed_at: Some(ts(1_000)),
    }
}

fn page(n: u32, repositories: Vec<RemoteRepositoryInfo>) -> ListingPage {
    ListingPage {
        url: format!("https://api.example/user/repos?page={n}"),
        etag: Some(format!("\"e{n}\"")),
        next: Some(format!("https://api.example/user/repos?page={}", n + 1)),
        repositories,
        skipped: usize::try_from(n).unwrap(),
        revalidated: false,
    }
}

fn state(account: Option<u64>) -> RemoteSyncState {
    RemoteSyncState {
        provider: Provider::GitHub,
        account_id: account,
        last_attempt_at: Some(ts(900)),
        last_success_at: Some(ts(800)),
        last_complete_at: Some(ts(700)),
        outcome: SyncOutcome::Partial,
        failure: Some(SyncFailure::Rejected(502)),
        retry_not_before: Some(ts(1_500)),
        repositories_seen: 12,
        skipped: 3,
    }
}

fn update(
    insert: Vec<Repository>,
    updated: Vec<Repository>,
    pages: Vec<ListingPage>,
    account: u64,
) -> ListingUpdate {
    ListingUpdate {
        provider: Provider::GitHub,
        insert,
        update: updated,
        pages,
        state: state(Some(account)),
    }
}

// ----------------------------------------------------- repository metadata

#[test]
fn provider_details_survive_insert_and_update() {
    let store = store();
    let mut repo = repo("a", "1");
    store.insert_repository(&repo).unwrap();
    assert_eq!(store.get_repository(repo.id).unwrap().unwrap(), repo);

    let remote = repo.remote.as_mut().unwrap();
    remote.details.as_mut().unwrap().language = None;
    remote.details.as_mut().unwrap().is_archived = false;
    store.update_repository(&repo).unwrap();
    assert_eq!(store.get_repository(repo.id).unwrap().unwrap(), repo);

    // A repository known only from a URL has no details.
    repo.remote.as_mut().unwrap().details = None;
    store.update_repository(&repo).unwrap();
    let back = store.get_repository(repo.id).unwrap().unwrap();
    assert!(back.remote.unwrap().details.is_none());
}

#[test]
fn updating_a_repository_that_does_not_exist_is_not_found() {
    let result = store().update_repository(&repo("ghost", "9"));
    assert!(matches!(result, Err(StoreError::NotFound { .. })));
}

// ----------------------------------------------------------- sync state

#[test]
fn an_unsynchronised_provider_has_the_never_state() {
    let loaded = store().load_sync_state(Provider::GitHub).unwrap();
    assert_eq!(loaded, RemoteSyncState::never(Provider::GitHub));
    assert_eq!(loaded.outcome, SyncOutcome::Never);
}

#[test]
fn the_sync_state_round_trips_and_is_replaced() {
    let store = store();
    store.save_sync_state(&state(Some(7))).unwrap();
    assert_eq!(
        store.load_sync_state(Provider::GitHub).unwrap(),
        state(Some(7))
    );

    let mut next = state(None);
    next.outcome = SyncOutcome::Complete;
    next.failure = None;
    next.retry_not_before = None;
    store.save_sync_state(&next).unwrap();
    assert_eq!(store.load_sync_state(Provider::GitHub).unwrap(), next);
}

// ------------------------------------------------------- applying a listing

#[test]
fn applying_a_listing_stores_everything_and_the_cache_is_read_back_in_order() {
    let store = store();
    let existing = repo("old", "1");
    store.insert_repository(&existing).unwrap();

    let mut changed = existing.clone();
    changed.remote.as_mut().unwrap().default_branch = Some("trunk".to_owned());
    changed.updated_at = ts(999);
    let fresh = repo("new", "2");
    let pages = vec![
        page(1, vec![info("1", "old"), info("2", "new")]),
        page(2, vec![info("3", "other")]),
    ];

    store
        .apply_listing(&update(
            vec![fresh.clone()],
            vec![changed.clone()],
            pages.clone(),
            7,
        ))
        .unwrap();

    assert_eq!(store.get_repository(fresh.id).unwrap().unwrap(), fresh);
    assert_eq!(store.get_repository(changed.id).unwrap().unwrap(), changed);
    assert_eq!(
        store.load_sync_state(Provider::GitHub).unwrap(),
        state(Some(7))
    );
    assert_eq!(
        store.load_listing_pages(Provider::GitHub, 7).unwrap(),
        pages
    );
}

#[test]
fn a_new_listing_replaces_the_cached_pages() {
    let store = store();
    let first = vec![page(1, vec![info("1", "a")]), page(2, vec![info("2", "b")])];
    store
        .apply_listing(&update(vec![], vec![], first, 7))
        .unwrap();
    let second = vec![page(1, vec![info("1", "a")])];
    store
        .apply_listing(&update(vec![], vec![], second.clone(), 7))
        .unwrap();
    assert_eq!(
        store.load_listing_pages(Provider::GitHub, 7).unwrap(),
        second
    );
}

#[test]
fn cached_pages_are_only_offered_to_the_account_they_were_read_for() {
    let store = store();
    let pages = vec![page(1, vec![info("1", "a")])];
    store
        .apply_listing(&update(vec![], vec![], pages, 7))
        .unwrap();

    assert!(
        store
            .load_listing_pages(Provider::GitHub, 8)
            .unwrap()
            .is_empty()
    );
    assert!(
        !store
            .load_listing_pages(Provider::GitHub, 7)
            .unwrap()
            .is_empty()
    );
}

#[test]
fn clearing_the_cache_keeps_the_inventory_but_forgets_the_account() {
    let store = store();
    let fresh = repo("kept", "1");
    store
        .apply_listing(&update(
            vec![fresh.clone()],
            vec![],
            vec![page(1, vec![info("1", "kept")])],
            7,
        ))
        .unwrap();

    store.clear_listing_cache(Provider::GitHub).unwrap();

    assert!(
        store
            .load_listing_pages(Provider::GitHub, 7)
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        store.load_sync_state(Provider::GitHub).unwrap().account_id,
        None
    );
    assert_eq!(store.get_repository(fresh.id).unwrap().unwrap(), fresh);
    // Clearing when nothing was ever stored is fine.
    SqliteStore::open_in_memory()
        .unwrap()
        .clear_listing_cache(Provider::GitHub)
        .unwrap();
}

#[test]
fn a_failing_update_leaves_nothing_behind() {
    let store = store();
    let inserted = repo("should-not-exist", "1");
    let ghost = repo("ghost", "2"); // updating it fails: never inserted

    let result = store.apply_listing(&update(
        vec![inserted.clone()],
        vec![ghost],
        vec![page(1, vec![info("1", "x")])],
        7,
    ));

    assert!(result.is_err());
    assert!(store.get_repository(inserted.id).unwrap().is_none());
    assert!(
        store
            .load_listing_pages(Provider::GitHub, 7)
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        store.load_sync_state(Provider::GitHub).unwrap().outcome,
        SyncOutcome::Never
    );
}

#[test]
fn two_repositories_with_one_remote_id_conflict_and_store_nothing() {
    let store = store();
    let result = store.apply_listing(&update(
        vec![repo("a", "same"), repo("b", "same")],
        vec![],
        vec![page(1, vec![info("same", "a")])],
        7,
    ));

    assert!(matches!(result, Err(StoreError::Conflict { .. })));
    assert!(store.list_repositories().unwrap().is_empty());
    assert_eq!(
        store.load_sync_state(Provider::GitHub).unwrap().outcome,
        SyncOutcome::Never
    );
}

#[test]
fn an_unreadable_cache_is_treated_as_no_cache() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("db.sqlite");
    let store = SqliteStore::open(&path).unwrap();
    store
        .apply_listing(&update(
            vec![],
            vec![],
            vec![page(1, vec![info("1", "a")])],
            7,
        ))
        .unwrap();

    rusqlite::Connection::open(&path)
        .unwrap()
        .execute(
            "UPDATE remote_listing_pages SET repositories = '{not json'",
            [],
        )
        .unwrap();

    assert!(
        store
            .load_listing_pages(Provider::GitHub, 7)
            .unwrap()
            .is_empty()
    );
}

#[test]
fn a_cached_page_with_an_invalid_name_discards_the_whole_cache() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("db.sqlite");
    let store = SqliteStore::open(&path).unwrap();
    store
        .apply_listing(&update(
            vec![],
            vec![],
            vec![page(1, vec![info("1", "a")])],
            7,
        ))
        .unwrap();
    rusqlite::Connection::open(&path)
        .unwrap()
        .execute(
            "UPDATE remote_listing_pages SET repositories = replace(repositories, '\"a\"', '\"  \"')",
            [],
        )
        .unwrap();

    assert!(
        store
            .load_listing_pages(Provider::GitHub, 7)
            .unwrap()
            .is_empty()
    );
}

// ---------------------------------------------------------------- upgrade

#[test]
fn a_version_three_database_upgrades_and_keeps_its_repositories() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("v3.db");
    let id = devledger_domain::repositories::RepositoryId::generate();
    {
        let connection = rusqlite::Connection::open(&path).unwrap();
        connection
            .execute_batch(include_str!(
                "../src/persistence/migrations/0001_initial.sql"
            ))
            .unwrap();
        connection
            .execute_batch(include_str!(
                "../src/persistence/migrations/0002_discovery.sql"
            ))
            .unwrap();
        connection
            .execute_batch(include_str!(
                "../src/persistence/migrations/0003_preferences.sql"
            ))
            .unwrap();
        connection
            .execute(
                "INSERT INTO repositories (id, name, provider, remote_id, owner, remote_url, \
                 created_at, updated_at) \
                 VALUES (?1, 'legacy', 'github', NULL, 'octo', 'https://github.com/octo/legacy', 1, 1)",
                [id.to_string()],
            )
            .unwrap();
        connection.pragma_update(None, "user_version", 3).unwrap();
    }

    let store = SqliteStore::open(&path).unwrap();

    assert_eq!(store.schema_version().unwrap(), SCHEMA_VERSION);
    let legacy = store.get_repository(id).unwrap().unwrap();
    let remote = legacy.remote.unwrap();
    assert_eq!(remote.owner, "octo");
    assert!(remote.details.is_none(), "not yet synchronised");
    assert_eq!(
        store.load_sync_state(Provider::GitHub).unwrap().outcome,
        SyncOutcome::Never
    );
}

// ------------------------------------------------------------------- pins

#[test]
fn a_pin_is_stored_and_cleared_without_touching_anything_else() {
    let store = store();
    let repo = repo("a", "1");
    store.insert_repository(&repo).unwrap();
    assert_eq!(
        store.get_repository(repo.id).unwrap().unwrap().pinned_at,
        None
    );

    store.set_repository_pinned(repo.id, Some(ts(777))).unwrap();
    let pinned = store.get_repository(repo.id).unwrap().unwrap();
    assert_eq!(pinned.pinned_at, Some(ts(777)));
    assert_eq!(pinned.updated_at, repo.updated_at, "pinning is not an edit");
    assert_eq!(
        Repository {
            pinned_at: None,
            ..pinned
        },
        repo,
        "nothing else changed"
    );

    store.set_repository_pinned(repo.id, None).unwrap();
    assert_eq!(store.get_repository(repo.id).unwrap().unwrap(), repo);
}

#[test]
fn pinning_a_repository_that_does_not_exist_is_not_found() {
    let result = store().set_repository_pinned(repo("ghost", "9").id, Some(ts(1)));
    assert!(matches!(result, Err(StoreError::NotFound { .. })));
}

#[test]
fn writing_back_a_repository_read_before_it_was_pinned_keeps_the_pin() {
    let store = store();
    let repo = repo("a", "1");
    store.insert_repository(&repo).unwrap();
    // Read first (unpinned), pinned in between, then written back.
    let stale = store.get_repository(repo.id).unwrap().unwrap();
    store.set_repository_pinned(repo.id, Some(ts(5))).unwrap();
    store.update_repository(&stale).unwrap();
    assert_eq!(
        store.get_repository(repo.id).unwrap().unwrap().pinned_at,
        Some(ts(5))
    );
}

#[test]
fn a_remote_refresh_keeps_pins_and_new_repositories_start_unpinned() {
    let store = store();
    let old = repo("a", "1");
    store.insert_repository(&old).unwrap();
    store.set_repository_pinned(old.id, Some(ts(5))).unwrap();

    // The refresh rewrites the provider facts of `a` and adds `b`. Even a
    // record that claims to be pinned cannot pin a *new* repository.
    let mut refreshed = old.clone();
    refreshed
        .remote
        .as_mut()
        .unwrap()
        .details
        .as_mut()
        .unwrap()
        .language = Some("Go".to_owned());
    let mut fresh = repo("b", "2");
    fresh.pinned_at = Some(ts(9));
    store
        .apply_listing(&update(
            vec![fresh.clone()],
            vec![refreshed],
            vec![page(1, vec![info("1", "a"), info("2", "b")])],
            7,
        ))
        .unwrap();

    let a = store.get_repository(old.id).unwrap().unwrap();
    assert_eq!(a.pinned_at, Some(ts(5)), "the refresh did not unpin it");
    assert_eq!(
        a.remote.unwrap().details.unwrap().language.as_deref(),
        Some("Go"),
        "but it did update the provider facts"
    );
    assert_eq!(
        store.get_repository(fresh.id).unwrap().unwrap().pinned_at,
        None
    );
}

#[test]
fn a_database_from_before_pins_gets_the_column_on_upgrade() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("old.db");
    let repo = repo("a", "1");
    {
        let first = SqliteStore::open(&path).unwrap();
        first.insert_repository(&repo).unwrap();
    }
    {
        let conn = rusqlite::Connection::open(&path).unwrap();
        conn.execute_batch(
            "ALTER TABLE repositories DROP COLUMN pinned_at; \
             ALTER TABLE board_columns DROP COLUMN color; PRAGMA user_version = 10;",
        )
        .unwrap();
    }
    let upgraded = SqliteStore::open(&path).unwrap();
    assert_eq!(upgraded.schema_version().unwrap(), SCHEMA_VERSION);
    let back = upgraded.get_repository(repo.id).unwrap().unwrap();
    assert_eq!(back, repo, "the record is intact and unpinned");
    upgraded
        .set_repository_pinned(repo.id, Some(ts(3)))
        .unwrap();
    assert!(
        upgraded
            .get_repository(repo.id)
            .unwrap()
            .unwrap()
            .is_pinned()
    );
}
