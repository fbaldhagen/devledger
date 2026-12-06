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

/// An entry about `commit` (any hash length), optionally in a repository.
fn about_commit(
    store: &SqliteStore,
    title: &str,
    commit: &str,
    repository: Option<&Repository>,
    updated: i64,
) -> JournalEntry {
    let entry = JournalEntry::create(
        &EntryInput {
            title: title.to_owned(),
            commit: Some(commit.to_owned()),
            repository: repository.map(|r| r.id),
            ..EntryInput::default()
        },
        at(updated),
    )
    .unwrap();
    store.insert_entry(&entry).unwrap();
    entry
}

const FULL: &str = "0123456789abcdef0123456789abcdef01234567";

#[test]
fn an_entry_is_about_a_commit_when_it_stored_the_start_of_its_hash() {
    let store = store();
    let short = about_commit(&store, "Short", "0123456", None, 10);
    let long = about_commit(&store, "Long", &FULL[..30], None, 20);
    let whole = about_commit(&store, "Whole", FULL, None, 30);
    let _elsewhere = about_commit(&store, "Elsewhere", "fedcba9876", None, 40);
    // Same start, but the middle differs: not a prefix of the hash.
    let _near = about_commit(&store, "Near", "0123456789abcdee", None, 50);
    // Longer than the hash itself can never be its start.
    let _too_long = about_commit(&store, "Too long", &format!("{FULL}0"), None, 60);
    store
        .insert_entry(
            &JournalEntry::create(
                &EntryInput {
                    title: "No commit".to_owned(),
                    ..EntryInput::default()
                },
                at(70),
            )
            .unwrap(),
        )
        .unwrap();

    let found = store.list_entries_for_commit(FULL, None).unwrap();

    let ids: Vec<_> = found.iter().map(|e| e.id).collect();
    assert_eq!(ids, [whole.id, long.id, short.id], "newest change first");
    assert_eq!(found[2].title.as_str(), "Short");
    assert_eq!(found[0].updated_at, at(30));
}

#[test]
fn the_hash_is_compared_without_regard_to_case() {
    let store = store();
    let entry = about_commit(&store, "Upper", "ABCDEF1", None, 1);
    let found = store
        .list_entries_for_commit("abcdef1234567890abcdef1234567890abcdef12", None)
        .unwrap();
    assert_eq!(found[0].id, entry.id);
    let found = store
        .list_entries_for_commit("ABCDEF1234567890ABCDEF1234567890ABCDEF12", None)
        .unwrap();
    assert_eq!(found.len(), 1);
}

#[test]
fn an_entry_naming_a_repository_is_only_about_commits_in_that_repository() {
    let store = store();
    let moon = repository(&store);
    let sun = {
        let sun = Repository::new_local(RepositoryName::new("sun").unwrap(), "", at(1));
        store.insert_repository(&sun).unwrap();
        sun
    };
    let in_moon = about_commit(&store, "In moon", FULL, Some(&moon), 10);
    let in_sun = about_commit(&store, "In sun", FULL, Some(&sun), 20);
    let anywhere = about_commit(&store, "Anywhere", FULL, None, 30);

    let ids = |repo: Option<&Repository>| -> Vec<_> {
        store
            .list_entries_for_commit(FULL, repo.map(|r| r.id))
            .unwrap()
            .iter()
            .map(|e| e.id)
            .collect()
    };

    assert_eq!(ids(Some(&moon)), [anywhere.id, in_moon.id]);
    assert_eq!(ids(Some(&sun)), [anywhere.id, in_sun.id]);
    assert_eq!(
        ids(None),
        [anywhere.id],
        "a checkout of no known repository only sees entries naming none"
    );
}

#[test]
fn hostile_commit_text_is_data_not_a_pattern() {
    let store = store();
    about_commit(&store, "Some", FULL, None, 1);
    for text in [
        "%",
        "_",
        "'; DROP TABLE journal_entries; --",
        "",
        "0123456%",
    ] {
        assert!(
            store
                .list_entries_for_commit(text, None)
                .unwrap()
                .is_empty(),
            "{text:?}"
        );
    }
    assert_eq!(store.list_entries().unwrap().len(), 1);
}

#[test]
fn a_commit_lists_at_most_the_limit_newest_first() {
    use devledger_application::ports::MAX_NOTES_PER_COMMIT;
    let store = store();
    let total = i64::try_from(MAX_NOTES_PER_COMMIT).unwrap() + 5;
    for n in 1..=total {
        about_commit(&store, &format!("Note {n}"), FULL, None, n);
    }
    let found = store.list_entries_for_commit(FULL, None).unwrap();
    assert_eq!(found.len(), MAX_NOTES_PER_COMMIT);
    assert_eq!(found[0].updated_at, at(total), "the newest is first");
    assert_eq!(
        found.last().unwrap().updated_at,
        at(total - i64::try_from(MAX_NOTES_PER_COMMIT).unwrap() + 1),
        "the oldest ones are cut"
    );
}

#[test]
fn a_deleted_or_rewritten_entry_stops_being_about_the_commit() {
    let store = store();
    let entry = about_commit(&store, "Soon gone", FULL, None, 1);
    let mut moved = entry.clone();
    let mut input = moved.to_input();
    input.commit = Some("fedcba9".to_owned());
    moved.revise(&input, at(2)).unwrap();
    store.update_entry(&moved).unwrap();
    assert!(
        store
            .list_entries_for_commit(FULL, None)
            .unwrap()
            .is_empty()
    );

    store.delete_entry(entry.id).unwrap();
    assert!(
        store
            .list_entries_for_commit("fedcba9000", None)
            .unwrap()
            .is_empty()
    );
}

// ---- the cheap lists the Overview reads --------------------------------------

fn with_follow_up(title: &str, follow_up: FollowUp, updated: i64) -> JournalEntry {
    let mut input = entry(title, &[], updated).to_input();
    input.follow_up = follow_up;
    JournalEntry::create(&input, at(updated)).unwrap()
}

fn titles(list: &[devledger_application::ports::EntrySummary]) -> Vec<&str> {
    list.iter().map(|e| e.title.as_str()).collect()
}

#[test]
fn recent_entries_are_the_newest_changes_first_up_to_the_limit() {
    let store = store();
    for (title, changed) in [("old", 10), ("newest", 30), ("middle", 20)] {
        store.insert_entry(&entry(title, &[], changed)).unwrap();
    }

    assert_eq!(
        titles(&store.list_recent_entries(2).unwrap()),
        ["newest", "middle"]
    );
    assert_eq!(store.list_recent_entries(10).unwrap().len(), 3);
    assert!(store.list_recent_entries(0).unwrap().is_empty());
}

#[test]
fn open_follow_ups_are_only_the_open_ones() {
    let store = store();
    for e in [
        with_follow_up("open old", FollowUp::Open, 10),
        with_follow_up("settled", FollowUp::Done, 20),
        with_follow_up("plain", FollowUp::None, 30),
        with_follow_up("open new", FollowUp::Open, 40),
    ] {
        store.insert_entry(&e).unwrap();
    }

    let open = store.list_open_follow_ups(10).unwrap();

    assert_eq!(titles(&open), ["open new", "open old"]);
    assert!(open.iter().all(|e| e.follow_up == FollowUp::Open));
    assert_eq!(
        titles(&store.list_open_follow_ups(1).unwrap()),
        ["open new"]
    );
}

#[test]
fn the_lists_never_read_a_body_and_follow_edits() {
    let store = store();
    let mut huge = entry("big", &[], 5).to_input();
    huge.body = "x".repeat(900_000);
    let big = JournalEntry::create(&huge, at(5)).unwrap();
    store.insert_entry(&big).unwrap();

    // An edit that opens a follow-up moves the entry into the open list.
    assert!(store.list_open_follow_ups(5).unwrap().is_empty());
    let mut input = big.to_input();
    input.follow_up = FollowUp::Open;
    let mut revised = big.clone();
    revised.revise(&input, at(6)).unwrap();
    store.update_entry(&revised).unwrap();

    assert_eq!(titles(&store.list_open_follow_ups(5).unwrap()), ["big"]);
    assert_eq!(store.list_recent_entries(5).unwrap()[0].updated_at, at(6));
}

// ---- the lists of one project ------------------------------------------------

fn named_repository(store: &SqliteStore, name: &str) -> Repository {
    let repository = Repository::new_local(RepositoryName::new(name).unwrap(), "", at(1));
    store.insert_repository(&repository).unwrap();
    repository
}

fn link_to(store: &SqliteStore, project: &Project, repository: &Repository) {
    use devledger_application::ports::ProjectLinkStore;
    use devledger_domain::projects::ProjectRepositoryLink;
    store
        .insert_link(&ProjectRepositoryLink {
            project_id: project.id,
            repository_id: repository.id,
            role: None,
            position: 0,
        })
        .unwrap();
}

fn placed(
    title: &str,
    follow_up: FollowUp,
    changed: i64,
    project: Option<&Project>,
    repository: Option<&Repository>,
) -> JournalEntry {
    let mut input = with_follow_up(title, follow_up, changed).to_input();
    input.project = project.map(|p| p.id);
    input.repository = repository.map(|r| r.id);
    JournalEntry::create(&input, at(changed)).unwrap()
}

#[test]
fn a_projects_notes_are_those_naming_it_or_a_repository_linked_to_it() {
    let store = store();
    let mine = project(&store);
    let other = Project::new(ProjectName::new("Gemini").unwrap(), "", at(1));
    store.insert_project(&other).unwrap();
    let (linked, foreign, loose) = (
        named_repository(&store, "linked"),
        named_repository(&store, "foreign"),
        named_repository(&store, "loose"),
    );
    link_to(&store, &mine, &linked);
    link_to(&store, &other, &foreign);
    for e in [
        placed("names project", FollowUp::None, 10, Some(&mine), None),
        placed("names linked", FollowUp::None, 11, None, Some(&linked)),
        placed("other project", FollowUp::None, 12, Some(&other), None),
        placed("foreign", FollowUp::None, 13, None, Some(&foreign)),
        placed("loose", FollowUp::None, 14, None, Some(&loose)),
        placed("nothing", FollowUp::None, 15, None, None),
    ] {
        store.insert_entry(&e).unwrap();
    }

    let found = store.list_recent_entries_in_project(mine.id, 10).unwrap();

    assert_eq!(titles(&found), ["names linked", "names project"]);
    assert_eq!(
        titles(&store.list_recent_entries_in_project(mine.id, 1).unwrap()),
        ["names linked"]
    );
    assert!(
        store
            .list_recent_entries_in_project(mine.id, 0)
            .unwrap()
            .is_empty()
    );
}

#[test]
fn a_repository_linked_to_two_projects_serves_both_without_duplicates() {
    let store = store();
    let (a, b) = (project(&store), {
        let p = Project::new(ProjectName::new("Gemini").unwrap(), "", at(1));
        store.insert_project(&p).unwrap();
        p
    });
    let shared = named_repository(&store, "shared");
    link_to(&store, &a, &shared);
    link_to(&store, &b, &shared);
    store
        .insert_entry(&placed(
            "shared note",
            FollowUp::None,
            10,
            Some(&a),
            Some(&shared),
        ))
        .unwrap();

    assert_eq!(
        store
            .list_recent_entries_in_project(a.id, 10)
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        store
            .list_recent_entries_in_project(b.id, 10)
            .unwrap()
            .len(),
        1
    );
}

#[test]
fn a_projects_follow_ups_are_only_its_open_ones() {
    let store = store();
    let mine = project(&store);
    let linked = named_repository(&store, "linked");
    link_to(&store, &mine, &linked);
    for e in [
        placed("open old", FollowUp::Open, 10, Some(&mine), None),
        placed("settled", FollowUp::Done, 20, Some(&mine), None),
        placed("plain", FollowUp::None, 30, Some(&mine), None),
        placed("open via repo", FollowUp::Open, 40, None, Some(&linked)),
        placed("open elsewhere", FollowUp::Open, 50, None, None),
    ] {
        store.insert_entry(&e).unwrap();
    }

    let open = store.list_open_follow_ups_in_project(mine.id, 10).unwrap();

    assert_eq!(titles(&open), ["open via repo", "open old"]);
    assert_eq!(
        titles(&store.list_open_follow_ups_in_project(mine.id, 1).unwrap()),
        ["open via repo"]
    );
}

#[test]
fn unlinking_a_repository_takes_its_notes_out_of_the_projects_list() {
    use devledger_application::ports::ProjectLinkStore;
    let store = store();
    let mine = project(&store);
    let linked = named_repository(&store, "linked");
    link_to(&store, &mine, &linked);
    store
        .insert_entry(&placed("via repo", FollowUp::None, 10, None, Some(&linked)))
        .unwrap();
    assert_eq!(
        store
            .list_recent_entries_in_project(mine.id, 5)
            .unwrap()
            .len(),
        1
    );

    store.delete_link(mine.id, linked.id).unwrap();

    assert!(
        store
            .list_recent_entries_in_project(mine.id, 5)
            .unwrap()
            .is_empty()
    );
}
