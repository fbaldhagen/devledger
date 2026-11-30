//! Journal persistence against real SQLite databases.

use devledger_application::ports::{
    JournalStore, ProjectStore, RepositoryStore, StoreError, TagCount,
};
use devledger_domain::common::Timestamp;
use devledger_domain::journal::{EntryInput, FollowUp, JournalEntry, Tag};
use devledger_domain::projects::{Project, ProjectName};
use devledger_domain::repositories::{Repository, RepositoryName};
use devledger_infrastructure::persistence::{SCHEMA_VERSION, SqliteStore};

fn at(ms: i64) -> Timestamp {
    Timestamp::from_unix_millis(ms)
}

fn store() -> SqliteStore {
    SqliteStore::open_in_memory().unwrap()
}

fn entry(title: &str, tags: &[&str], updated: i64) -> JournalEntry {
    JournalEntry::create(
        &EntryInput {
            title: title.to_owned(),
            body: format!("# {title}\n\nSome *Markdown*."),
            tags: tags.iter().map(|t| (*t).to_owned()).collect(),
            ..EntryInput::default()
        },
        at(updated),
    )
    .unwrap()
}

fn project(store: &SqliteStore) -> Project {
    let project = Project::new(ProjectName::new("Apollo").unwrap(), "", at(1));
    store.insert_project(&project).unwrap();
    project
}

fn repository(store: &SqliteStore) -> Repository {
    let repository = Repository::new_local(RepositoryName::new("moon").unwrap(), "", at(1));
    store.insert_repository(&repository).unwrap();
    repository
}

fn tag_names(entry: &JournalEntry) -> Vec<&str> {
    entry.tags.iter().map(Tag::as_str).collect()
}

#[test]
fn an_entry_round_trips_with_every_field_and_its_tags_in_order() {
    let store = store();
    let (project, repository) = (project(&store), repository(&store));
    let mut full = entry("Found it", &["zeta", "alpha", "mid"], 100);
    full.project = Some(project.id);
    full.repository = Some(repository.id);
    full.follow_up = FollowUp::Open;
    full = {
        let mut input = full.to_input();
        input.commit = Some("abcdef1234".to_owned());
        input.branch = Some("fix/it".to_owned());
        let mut revised = full.clone();
        revised.revise(&input, at(100)).unwrap();
        revised
    };

    store.insert_entry(&full).unwrap();
    let back = store.get_entry(full.id).unwrap().unwrap();

    assert_eq!(back, full);
    assert_eq!(
        tag_names(&back),
        ["zeta", "alpha", "mid"],
        "typed order, not alphabetical"
    );
}

#[test]
fn an_unknown_entry_is_none() {
    let missing = entry("x", &[], 1);
    assert!(store().get_entry(missing.id).unwrap().is_none());
}

#[test]
fn updating_replaces_content_and_tags_together() {
    let store = store();
    let mut note = entry("First", &["a", "b", "c"], 10);
    store.insert_entry(&note).unwrap();

    let mut input = note.to_input();
    input.title = "Second".to_owned();
    input.tags = vec!["c".to_owned(), "d".to_owned()];
    input.follow_up = FollowUp::Done;
    note.revise(&input, at(20)).unwrap();
    store.update_entry(&note).unwrap();

    let back = store.get_entry(note.id).unwrap().unwrap();
    assert_eq!(back, note);
    assert_eq!(tag_names(&back), ["c", "d"]);
    assert_eq!(back.created_at, at(10));
    assert_eq!(back.updated_at, at(20));
}

#[test]
fn updating_or_deleting_something_that_is_not_there_is_not_found() {
    let ghost = entry("ghost", &["t"], 1);
    let store = store();
    assert!(matches!(
        store.update_entry(&ghost),
        Err(StoreError::NotFound { .. })
    ));
    assert!(matches!(
        store.delete_entry(ghost.id),
        Err(StoreError::NotFound { .. })
    ));
    // A failed update leaves no stray tags behind.
    assert!(store.list_tags().unwrap().is_empty());
}

#[test]
fn deleting_removes_the_entry_and_its_tags_and_nothing_else() {
    let store = store();
    let (gone, kept) = (
        entry("gone", &["x", "shared"], 1),
        entry("kept", &["shared"], 2),
    );
    store.insert_entry(&gone).unwrap();
    store.insert_entry(&kept).unwrap();

    store.delete_entry(gone.id).unwrap();

    assert!(store.get_entry(gone.id).unwrap().is_none());
    assert_eq!(store.get_entry(kept.id).unwrap().unwrap(), kept);
    let tags = store.list_tags().unwrap();
    assert_eq!(
        tags,
        [TagCount {
            tag: Tag::new("shared").unwrap(),
            entries: 1
        }]
    );
}

#[test]
fn entries_are_listed_most_recently_changed_first_with_their_tags() {
    let store = store();
    let (old, new, middle) = (
        entry("old", &["o"], 10),
        entry("new", &["n1", "n2"], 30),
        entry("middle", &[], 20),
    );
    for e in [&old, &new, &middle] {
        store.insert_entry(e).unwrap();
    }

    let listed = store.list_entries().unwrap();

    let titles: Vec<_> = listed.iter().map(|e| e.title.as_str()).collect();
    assert_eq!(titles, ["new", "middle", "old"]);
    assert_eq!(tag_names(&listed[0]), ["n1", "n2"]);
    assert!(listed[1].tags.is_empty());
    assert_eq!(listed[2], old);
}

#[test]
fn tags_are_counted_most_used_first_then_alphabetically() {
    let store = store();
    for (i, tags) in [
        &["rust", "bug"][..],
        &["rust"],
        &["bug", "rust", "perf"],
        &["zed"],
    ]
    .iter()
    .enumerate()
    {
        store
            .insert_entry(&entry(&format!("e{i}"), tags, i64::try_from(i).unwrap()))
            .unwrap();
    }

    let counted: Vec<_> = store
        .list_tags()
        .unwrap()
        .into_iter()
        .map(|c| (c.tag.to_string(), c.entries))
        .collect();

    assert_eq!(
        counted,
        [
            ("rust".into(), 3),
            ("bug".into(), 2),
            ("perf".into(), 1),
            ("zed".into(), 1)
        ]
    );
}

#[test]
fn naming_a_project_or_repository_that_does_not_exist_is_refused_and_stores_nothing() {
    let store = store();
    let other = SqliteStore::open_in_memory().unwrap();
    let foreign_project = project(&other);
    let foreign_repository = repository(&other);

    let mut with_project = entry("p", &["t1"], 1);
    with_project.project = Some(foreign_project.id);
    assert!(matches!(
        store.insert_entry(&with_project),
        Err(StoreError::Conflict { .. })
    ));

    let mut with_repository = entry("r", &["t2"], 2);
    with_repository.repository = Some(foreign_repository.id);
    assert!(matches!(
        store.insert_entry(&with_repository),
        Err(StoreError::Conflict { .. })
    ));

    assert!(store.list_entries().unwrap().is_empty());
    assert!(
        store.list_tags().unwrap().is_empty(),
        "no tags without their entry"
    );
}

#[test]
fn a_failed_update_leaves_the_stored_entry_exactly_as_it_was() {
    let store = store();
    let original = entry("keep me", &["a", "b"], 5);
    store.insert_entry(&original).unwrap();

    let mut broken = original.clone();
    broken.title = devledger_domain::journal::EntryTitle::new("changed").unwrap();
    broken.tags = vec![Tag::new("new").unwrap()];
    broken.project = Some(project(&SqliteStore::open_in_memory().unwrap()).id); // not in this database

    assert!(store.update_entry(&broken).is_err());
    assert_eq!(store.get_entry(original.id).unwrap().unwrap(), original);
}

#[test]
fn deleting_a_project_or_repository_keeps_the_notes_written_about_it() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("db.sqlite");
    let store = SqliteStore::open(&path).unwrap();
    let (project, repository) = (project(&store), repository(&store));
    let mut note = entry("context", &["t"], 1);
    note.project = Some(project.id);
    note.repository = Some(repository.id);
    store.insert_entry(&note).unwrap();

    let raw = rusqlite::Connection::open(&path).unwrap();
    raw.pragma_update(None, "foreign_keys", true).unwrap();
    raw.execute("DELETE FROM projects", []).unwrap();
    raw.execute("DELETE FROM repositories", []).unwrap();

    let back = store.get_entry(note.id).unwrap().unwrap();
    assert_eq!(
        (back.project, back.repository),
        (None, None),
        "the links go away"
    );
    assert_eq!(
        (back.title.as_str(), back.body.as_str()),
        (note.title.as_str(), note.body.as_str())
    );
    assert_eq!(tag_names(&back), ["t"]);
}

#[test]
fn the_database_itself_refuses_what_the_domain_would_have_refused() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("db.sqlite");
    let _store = SqliteStore::open(&path).unwrap();
    let raw = rusqlite::Connection::open(&path).unwrap();
    let insert = |title: &str, body: &str, follow_up: &str, commit: Option<&str>| {
        raw.execute(
            "INSERT INTO journal_entries (id, title, body, follow_up, commit_id, created_at, updated_at) \
             VALUES (?1, ?2, ?3, ?4, ?5, 1, 1)",
            rusqlite::params![uuid_text(), title, body, follow_up, commit],
        )
    };
    assert!(insert("ok", "", "none", None).is_ok());
    assert!(insert("", "", "none", None).is_err(), "empty title");
    assert!(
        insert(&"t".repeat(201), "", "none", None).is_err(),
        "long title"
    );
    assert!(
        insert("ok", &"b".repeat(1_048_577), "none", None).is_err(),
        "huge body"
    );
    assert!(
        insert("ok", "", "later", None).is_err(),
        "unknown follow-up"
    );
    assert!(
        insert("ok", "", "none", Some("abc")).is_err(),
        "short commit"
    );
}

fn uuid_text() -> String {
    devledger_domain::journal::JournalEntryId::generate().to_string()
}

#[test]
fn a_version_four_database_upgrades_and_keeps_everything() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("v4.db");
    {
        let connection = rusqlite::Connection::open(&path).unwrap();
        for sql in [
            include_str!("../src/persistence/migrations/0001_initial.sql"),
            include_str!("../src/persistence/migrations/0002_discovery.sql"),
            include_str!("../src/persistence/migrations/0003_preferences.sql"),
            include_str!("../src/persistence/migrations/0004_remote_inventory.sql"),
        ] {
            connection.execute_batch(sql).unwrap();
        }
        connection
            .execute(
                "INSERT INTO projects (id, name, description, created_at, updated_at) \
                 VALUES ('00000000-0000-7000-8000-000000000001', 'Legacy', '', 1, 1)",
                [],
            )
            .unwrap();
        connection.pragma_update(None, "user_version", 4).unwrap();
    }

    let store = SqliteStore::open(&path).unwrap();

    assert_eq!(store.schema_version().unwrap(), SCHEMA_VERSION);
    assert_eq!(store.list_entries().unwrap(), []);
    let note = entry("first note after upgrade", &["new"], 9);
    store.insert_entry(&note).unwrap();
    assert_eq!(store.get_entry(note.id).unwrap().unwrap(), note);
}
