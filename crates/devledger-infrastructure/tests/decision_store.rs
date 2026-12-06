//! Decision persistence against real SQLite databases.

use devledger_application::ports::{
    DecisionStore, JournalStore, ProjectStore, RepositoryStore, StoreError,
};
use devledger_domain::common::Timestamp;
use devledger_domain::decisions::{
    Decision, DecisionId, DecisionInput, DecisionNumber, DecisionStatus, TextField,
};
use devledger_domain::journal::{EntryInput, JournalEntry};
use devledger_domain::projects::{Project, ProjectName};
use devledger_domain::repositories::{Repository, RepositoryName};
use devledger_infrastructure::persistence::{SCHEMA_VERSION, SqliteStore};

fn at(ms: i64) -> Timestamp {
    Timestamp::from_unix_millis(ms)
}

fn store() -> SqliteStore {
    SqliteStore::open_in_memory().unwrap()
}

fn project(store: &SqliteStore, name: &str) -> Project {
    let project = Project::new(ProjectName::new(name).unwrap(), "", at(1));
    store.insert_project(&project).unwrap();
    project
}

fn repository(store: &SqliteStore) -> Repository {
    let repository = Repository::new_local(RepositoryName::new("moon").unwrap(), "", at(1));
    store.insert_repository(&repository).unwrap();
    repository
}

fn note(store: &SqliteStore, title: &str) -> JournalEntry {
    let entry = JournalEntry::create(
        &EntryInput {
            title: title.to_owned(),
            ..EntryInput::default()
        },
        at(1),
    )
    .unwrap();
    store.insert_entry(&entry).unwrap();
    entry
}

/// Builds and stores the project's next decision, as the service does.
fn add(store: &SqliteStore, project: &Project, title: &str, updated: i64) -> Decision {
    let number = store.next_decision_number(project.id).unwrap();
    let decision = Decision::create(&input(project, title), number, at(updated)).unwrap();
    store.insert_decision(&decision).unwrap();
    decision
}

fn input(project: &Project, title: &str) -> DecisionInput {
    DecisionInput {
        title: title.to_owned(),
        context: format!("# {title}\n\nSome *context*."),
        decision: "Do it.".to_owned(),
        rationale: "Because.".to_owned(),
        alternatives: "- Not that".to_owned(),
        consequences: "Trade-offs.".to_owned(),
        project: Some(project.id),
        ..DecisionInput::default()
    }
}

#[test]
fn a_decision_round_trips_with_every_field_and_its_links_in_order() {
    let store = store();
    let (apollo, moon) = (project(&store, "Apollo"), repository(&store));
    let (first, second, third) = (note(&store, "a"), note(&store, "b"), note(&store, "c"));
    let replacement = add(&store, &apollo, "Newer", 5);

    let mut wanted = input(&apollo, "Use SQLite");
    wanted.status = DecisionStatus::Superseded;
    wanted.repository = Some(moon.id);
    wanted.superseded_by = Some(replacement.id);
    wanted.related_entries = vec![third.id, first.id, second.id];
    let number = store.next_decision_number(apollo.id).unwrap();
    let full = Decision::create(&wanted, number, at(100)).unwrap();

    store.insert_decision(&full).unwrap();
    let back = store.get_decision(full.id).unwrap().unwrap();

    assert_eq!(back, full);
    assert_eq!(
        back.related_entries,
        [third.id, first.id, second.id],
        "chosen order, not id order"
    );
    for field in TextField::ALL {
        assert_eq!(back.text(field), full.text(field), "{field}");
    }
}

#[test]
fn an_unknown_decision_is_none() {
    let store = store();
    let apollo = project(&store, "Apollo");
    let missing = Decision::create(&input(&apollo, "x"), DecisionNumber::FIRST, at(1)).unwrap();
    assert!(store.get_decision(missing.id).unwrap().is_none());
}

#[test]
fn numbers_run_per_project_and_are_never_handed_out_again() {
    let store = store();
    let (apollo, gemini) = (project(&store, "Apollo"), project(&store, "Gemini"));
    assert_eq!(store.next_decision_number(apollo.id).unwrap().get(), 1);

    let one = add(&store, &apollo, "One", 1);
    let two = add(&store, &apollo, "Two", 2);
    let other = add(&store, &gemini, "Other", 3);
    assert_eq!(
        (one.number.get(), two.number.get(), other.number.get()),
        (1, 2, 1)
    );

    // Deleting the newest decision does not free its number.
    store.delete_decision(two.id).unwrap();
    assert_eq!(store.next_decision_number(apollo.id).unwrap().get(), 3);
    store.delete_decision(one.id).unwrap();
    assert_eq!(store.next_decision_number(apollo.id).unwrap().get(), 3);
    assert_eq!(store.next_decision_number(gemini.id).unwrap().get(), 2);
}

#[test]
fn a_number_that_is_not_the_next_one_is_refused_and_stores_nothing() {
    let store = store();
    let apollo = project(&store, "Apollo");
    let linked = note(&store, "linked");
    add(&store, &apollo, "One", 1);

    for wrong in [1, 3, 9] {
        let mut wanted = input(&apollo, "Wrong");
        wanted.related_entries = vec![linked.id];
        let decision =
            Decision::create(&wanted, DecisionNumber::new(wrong).unwrap(), at(2)).unwrap();
        assert!(
            matches!(
                store.insert_decision(&decision),
                Err(StoreError::Conflict { .. })
            ),
            "number {wrong}"
        );
        assert!(store.get_decision(decision.id).unwrap().is_none());
    }
    assert_eq!(store.list_decisions().unwrap().len(), 1);
    assert_eq!(store.next_decision_number(apollo.id).unwrap().get(), 2);
}

#[test]
fn updating_replaces_content_and_links_together_but_never_number_or_project() {
    let store = store();
    let (apollo, gemini) = (project(&store, "Apollo"), project(&store, "Gemini"));
    let (a, b) = (note(&store, "a"), note(&store, "b"));
    let mut decision = add(&store, &apollo, "Original", 10);
    store
        .update_decision(&{
            let mut with_link = decision.clone();
            with_link.related_entries = vec![a.id];
            with_link
        })
        .unwrap();

    let mut edited = decision.to_input();
    edited.title = "Renamed".to_owned();
    edited.status = DecisionStatus::Accepted;
    edited.related_entries = vec![b.id];
    assert!(decision.revise(&edited, at(50)).unwrap());
    // A buggy caller that changes what must not change is not obeyed.
    decision.number = DecisionNumber::new(77).unwrap();
    decision.project = gemini.id;
    store.update_decision(&decision).unwrap();

    let back = store.get_decision(decision.id).unwrap().unwrap();
    assert_eq!(back.title.as_str(), "Renamed");
    assert_eq!(back.status, DecisionStatus::Accepted);
    assert_eq!(back.related_entries, [b.id], "old link replaced");
    assert_eq!(back.updated_at, at(50));
    assert_eq!(back.number.get(), 1);
    assert_eq!(back.project, apollo.id);
}

#[test]
fn updating_or_deleting_something_that_is_not_there_is_not_found() {
    let store = store();
    let apollo = project(&store, "Apollo");
    let ghost = Decision::create(&input(&apollo, "Ghost"), DecisionNumber::FIRST, at(1)).unwrap();
    assert!(matches!(
        store.update_decision(&ghost),
        Err(StoreError::NotFound { .. })
    ));
    assert!(matches!(
        store.delete_decision(ghost.id),
        Err(StoreError::NotFound { .. })
    ));
    assert!(store.list_decisions().unwrap().is_empty());
}

#[test]
fn deleting_removes_the_decision_and_its_links_and_not_the_notes() {
    let store = store();
    let apollo = project(&store, "Apollo");
    let linked = note(&store, "linked");
    let mut wanted = input(&apollo, "Doomed");
    wanted.related_entries = vec![linked.id];
    let decision = Decision::create(&wanted, DecisionNumber::FIRST, at(1)).unwrap();
    store.insert_decision(&decision).unwrap();

    store.delete_decision(decision.id).unwrap();

    assert!(store.get_decision(decision.id).unwrap().is_none());
    assert!(store.get_entry(linked.id).unwrap().is_some(), "note kept");
}

#[test]
fn decisions_are_listed_most_recently_changed_first_with_their_links() {
    let store = store();
    let apollo = project(&store, "Apollo");
    let (a, b) = (note(&store, "a"), note(&store, "b"));
    let old = add(&store, &apollo, "Old", 10);
    let mut wanted = input(&apollo, "New");
    wanted.related_entries = vec![b.id, a.id];
    let new = Decision::create(
        &wanted,
        store.next_decision_number(apollo.id).unwrap(),
        at(20),
    )
    .unwrap();
    store.insert_decision(&new).unwrap();

    let listed = store.list_decisions().unwrap();
    let ids: Vec<DecisionId> = listed.iter().map(|d| d.id).collect();
    assert_eq!(ids, [new.id, old.id]);
    assert_eq!(listed[0].related_entries, [b.id, a.id]);
    assert!(listed[1].related_entries.is_empty());
}

#[test]
fn naming_something_that_does_not_exist_is_refused_and_stores_nothing() {
    let store = store();
    let apollo = project(&store, "Apollo");
    let other = project(&store, "Gemini");
    let ghost_repository = Repository::new_local(RepositoryName::new("x").unwrap(), "", at(1));
    let ghost_entry = JournalEntry::create(
        &EntryInput {
            title: "never stored".to_owned(),
            ..EntryInput::default()
        },
        at(1),
    )
    .unwrap();
    let ghost_decision =
        Decision::create(&input(&apollo, "ghost"), DecisionNumber::FIRST, at(1)).unwrap();

    let mut cases: Vec<DecisionInput> = Vec::new();
    let mut c = input(&apollo, "repo");
    c.repository = Some(ghost_repository.id);
    cases.push(c);
    let mut c = input(&apollo, "entry");
    c.related_entries = vec![ghost_entry.id];
    cases.push(c);
    let mut c = input(&apollo, "replacement");
    c.status = DecisionStatus::Superseded;
    c.superseded_by = Some(ghost_decision.id);
    cases.push(c);

    for case in cases {
        let decision = Decision::create(&case, DecisionNumber::FIRST, at(1)).unwrap();
        assert!(
            matches!(
                store.insert_decision(&decision),
                Err(StoreError::Conflict { .. })
            ),
            "{}",
            case.title
        );
        assert!(store.get_decision(decision.id).unwrap().is_none());
    }
    // A project that does not exist.
    let mut orphan = input(&apollo, "orphan");
    orphan.project = Some(devledger_domain::projects::ProjectId::generate());
    let decision = Decision::create(&orphan, DecisionNumber::FIRST, at(1)).unwrap();
    assert!(matches!(
        store.insert_decision(&decision),
        Err(StoreError::Conflict { .. })
    ));

    // Nothing was stored and no number was used up.
    assert!(store.list_decisions().unwrap().is_empty());
    assert_eq!(store.next_decision_number(apollo.id).unwrap().get(), 1);
    assert_eq!(store.next_decision_number(other.id).unwrap().get(), 1);
}

#[test]
fn a_failed_update_leaves_the_stored_decision_exactly_as_it_was() {
    let store = store();
    let apollo = project(&store, "Apollo");
    let linked = note(&store, "linked");
    let mut decision = add(&store, &apollo, "Stable", 10);
    store
        .update_decision(&{
            let mut d = decision.clone();
            d.related_entries = vec![linked.id];
            d
        })
        .unwrap();
    decision.related_entries = vec![linked.id];
    let before = store.get_decision(decision.id).unwrap().unwrap();

    let mut broken = before.clone();
    broken.title = devledger_domain::decisions::DecisionTitle::new("Changed").unwrap();
    broken.repository =
        Some(Repository::new_local(RepositoryName::new("ghost").unwrap(), "", at(1)).id);
    broken.related_entries = Vec::new();
    assert!(matches!(
        store.update_decision(&broken),
        Err(StoreError::Conflict { .. })
    ));

    assert_eq!(store.get_decision(decision.id).unwrap().unwrap(), before);
}

#[test]
fn deleting_what_a_decision_mentions_keeps_the_decision() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("db.sqlite");
    let store = SqliteStore::open(&path).unwrap();
    let apollo = project(&store, "Apollo");
    let moon = repository(&store);
    let linked = note(&store, "linked");
    let newer = add(&store, &apollo, "Newer", 5);
    let mut wanted = input(&apollo, "Older");
    wanted.status = DecisionStatus::Superseded;
    wanted.repository = Some(moon.id);
    wanted.superseded_by = Some(newer.id);
    wanted.related_entries = vec![linked.id];
    let older = Decision::create(
        &wanted,
        store.next_decision_number(apollo.id).unwrap(),
        at(6),
    )
    .unwrap();
    store.insert_decision(&older).unwrap();

    let raw = rusqlite::Connection::open(&path).unwrap();
    raw.pragma_update(None, "foreign_keys", true).unwrap();
    raw.execute("DELETE FROM repositories", []).unwrap();
    raw.execute("DELETE FROM journal_entries", []).unwrap();
    store.delete_decision(newer.id).unwrap();

    let back = store.get_decision(older.id).unwrap().unwrap();
    assert_eq!(back.repository, None);
    assert!(back.related_entries.is_empty());
    assert_eq!(back.superseded_by, None);
    assert_eq!(back.status, DecisionStatus::Superseded, "status stays");
    assert_eq!(back.text(TextField::Rationale), "Because.");
    assert_eq!(back.number.get(), 2);
}

#[test]
fn a_project_that_still_holds_decisions_cannot_be_deleted() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("db.sqlite");
    let store = SqliteStore::open(&path).unwrap();
    let (kept, empty) = (project(&store, "Kept"), project(&store, "Empty"));
    add(&store, &kept, "Reasoning worth keeping", 1);

    let raw = rusqlite::Connection::open(&path).unwrap();
    raw.pragma_update(None, "foreign_keys", true).unwrap();
    assert!(
        raw.execute("DELETE FROM projects WHERE id = ?1", [kept.id.to_string()])
            .is_err(),
        "RESTRICT"
    );
    assert!(
        raw.execute("DELETE FROM projects WHERE id = ?1", [empty.id.to_string()])
            .is_ok()
    );
    assert_eq!(store.list_decisions().unwrap().len(), 1);
}

#[test]
fn the_database_itself_refuses_what_the_domain_would_have_refused() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("db.sqlite");
    let store = SqliteStore::open(&path).unwrap();
    let apollo = project(&store, "Apollo");
    let raw = rusqlite::Connection::open(&path).unwrap();
    raw.pragma_update(None, "foreign_keys", true).unwrap();

    let project_id = apollo.id.to_string();
    let insert = |number: i64,
                  title: &str,
                  context: &str,
                  status: &str,
                  superseded_by: Option<&str>,
                  id: &str| {
        raw.execute(
            "INSERT INTO architectural_decisions (id, project_id, number, title, context, \
             decision, rationale, alternatives, consequences, status, superseded_by, \
             created_at, updated_at) VALUES (?1, ?2, ?3, ?4, ?5, '', '', '', '', ?6, ?7, 1, 1)",
            rusqlite::params![
                id,
                project_id,
                number,
                title,
                context,
                status,
                superseded_by
            ],
        )
    };
    let fresh = || DecisionId::generate().to_string();

    let first = fresh();
    assert!(insert(1, "ok", "", "proposed", None, &first).is_ok());
    assert!(
        insert(1, "dup", "", "proposed", None, &fresh()).is_err(),
        "number reused"
    );
    assert!(
        insert(0, "zero", "", "proposed", None, &fresh()).is_err(),
        "number zero"
    );
    assert!(
        insert(2, "", "", "proposed", None, &fresh()).is_err(),
        "empty title"
    );
    assert!(insert(2, &"t".repeat(201), "", "proposed", None, &fresh()).is_err());
    assert!(
        insert(2, "big", &"c".repeat(262_145), "proposed", None, &fresh()).is_err(),
        "huge text"
    );
    assert!(
        insert(
            2,
            &"é".repeat(200),
            &"c".repeat(262_144),
            "proposed",
            None,
            &fresh()
        )
        .is_ok(),
        "limits are inclusive"
    );
    assert!(
        insert(3, "s", "", "rejected", None, &fresh()).is_err(),
        "unknown status"
    );
    assert!(
        insert(3, "r", "", "accepted", Some(&first), &fresh()).is_err(),
        "replacement needs superseded"
    );
    assert!(insert(3, "r", "", "superseded", Some(&first), &fresh()).is_ok());
    let myself = fresh();
    assert!(
        insert(4, "me", "", "superseded", Some(&myself), &myself).is_err(),
        "replaces itself"
    );
}

#[test]
fn a_version_five_database_upgrades_and_keeps_everything() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("v5.db");
    let entry_id = devledger_domain::journal::JournalEntryId::generate().to_string();
    {
        let connection = rusqlite::Connection::open(&path).unwrap();
        for sql in [
            include_str!("../src/persistence/migrations/0001_initial.sql"),
            include_str!("../src/persistence/migrations/0002_discovery.sql"),
            include_str!("../src/persistence/migrations/0003_preferences.sql"),
            include_str!("../src/persistence/migrations/0004_remote_inventory.sql"),
            include_str!("../src/persistence/migrations/0005_journal.sql"),
        ] {
            connection.execute_batch(sql).unwrap();
        }
        connection
            .execute(
                "INSERT INTO journal_entries (id, title, body, created_at, updated_at) \
                 VALUES (?1, 'Existing note', 'kept', 1, 1)",
                [&entry_id],
            )
            .unwrap();
        connection.pragma_update(None, "user_version", 5).unwrap();
    }

    let store = SqliteStore::open(&path).unwrap();

    assert_eq!(store.schema_version().unwrap(), SCHEMA_VERSION);
    assert_eq!(store.list_entries().unwrap().len(), 1, "journal untouched");
    let apollo = project(&store, "Apollo");
    let first = add(&store, &apollo, "First after upgrade", 9);
    assert_eq!(store.get_decision(first.id).unwrap().unwrap(), first);
}

#[test]
fn decisions_and_the_number_counter_survive_a_restart() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("db.sqlite");
    let (apollo, id) = {
        let store = SqliteStore::open(&path).unwrap();
        let apollo = project(&store, "Apollo");
        let decision = add(&store, &apollo, "Persistent", 1);
        let doomed = add(&store, &apollo, "Doomed", 2);
        store.delete_decision(doomed.id).unwrap();
        (apollo, decision.id)
    };

    let store = SqliteStore::open(&path).unwrap();
    assert_eq!(store.get_decision(id).unwrap().unwrap().number.get(), 1);
    assert_eq!(store.next_decision_number(apollo.id).unwrap().get(), 3);
}

#[test]
fn decisions_mentioning_an_entry_are_found_newest_first_and_only_those() {
    let store = store();
    let apollo = project(&store, "Apollo");
    let gemini = project(&store, "Gemini");
    let (wanted, other) = (note(&store, "Wanted"), note(&store, "Other"));

    let link = |decision: Decision, entries: Vec<_>| {
        let mut changed = decision;
        changed.related_entries = entries;
        store.update_decision(&changed).unwrap();
        changed
    };
    let old = link(add(&store, &apollo, "Old", 10), vec![wanted.id]);
    let new = link(add(&store, &gemini, "New", 30), vec![other.id, wanted.id]);
    let _unrelated = link(add(&store, &apollo, "Unrelated", 50), vec![other.id]);
    let _unlinked = add(&store, &apollo, "Unlinked", 60);

    let found = store.list_decisions_linking(wanted.id).unwrap();

    let ids: Vec<_> = found.iter().map(|d| d.id).collect();
    assert_eq!(ids, [new.id, old.id], "newest change first");
    assert_eq!(found[0].project, gemini.id);
    assert_eq!(found[0].number, new.number);
    assert_eq!(found[0].title, new.title);
    assert_eq!(found[0].status, new.status);
    assert_eq!(found[1].project, apollo.id);
}

#[test]
fn an_entry_nobody_mentions_or_that_does_not_exist_finds_nothing() {
    let store = store();
    let apollo = project(&store, "Apollo");
    let lonely = note(&store, "Lonely");
    add(&store, &apollo, "Something", 1);

    assert!(store.list_decisions_linking(lonely.id).unwrap().is_empty());
    let never_stored = JournalEntry::create(
        &EntryInput {
            title: "Never stored".to_owned(),
            ..EntryInput::default()
        },
        at(1),
    )
    .unwrap();
    assert!(
        store
            .list_decisions_linking(never_stored.id)
            .unwrap()
            .is_empty()
    );
}

#[test]
fn the_mentions_follow_edits_and_deletes() {
    let store = store();
    let apollo = project(&store, "Apollo");
    let (a, b) = (note(&store, "A"), note(&store, "B"));
    let mut decision = add(&store, &apollo, "Moves", 10);
    decision.related_entries = vec![a.id];
    store.update_decision(&decision).unwrap();
    assert_eq!(store.list_decisions_linking(a.id).unwrap().len(), 1);

    // Re-pointing the decision at another entry moves the mention.
    decision.related_entries = vec![b.id];
    store.update_decision(&decision).unwrap();
    assert!(store.list_decisions_linking(a.id).unwrap().is_empty());
    assert_eq!(store.list_decisions_linking(b.id).unwrap().len(), 1);

    // Deleting the decision removes it, and deleting the entry removes the
    // mention without touching the decision.
    store.delete_entry(b.id).unwrap();
    assert!(store.list_decisions_linking(b.id).unwrap().is_empty());
    assert!(store.get_decision(decision.id).unwrap().is_some());
}

#[test]
fn recent_decisions_are_the_newest_changes_first_across_projects_without_their_texts() {
    let store = store();
    let (a, b) = (project(&store, "A"), project(&store, "B"));
    add(&store, &a, "first", 10);
    let newest = add(&store, &b, "newest", 30);
    add(&store, &a, "middle", 20);

    let recent = store.list_recent_decisions(2).unwrap();

    let titles: Vec<_> = recent.iter().map(|d| d.summary.title.as_str()).collect();
    assert_eq!(titles, ["newest", "middle"]);
    assert_eq!(recent[0].summary.id, newest.id);
    assert_eq!(recent[0].summary.project, b.id);
    assert_eq!(recent[0].summary.number, newest.number);
    assert_eq!(recent[0].updated_at, at(30));
    assert_eq!(store.list_recent_decisions(10).unwrap().len(), 3);
    assert!(store.list_recent_decisions(0).unwrap().is_empty());
}

#[test]
fn a_projects_recent_decisions_are_only_its_own_newest_first() {
    let store = store();
    let (a, b) = (project(&store, "A"), project(&store, "B"));
    add(&store, &a, "a old", 10);
    add(&store, &b, "b newest", 50);
    let newest_a = add(&store, &a, "a new", 30);

    let recent = store.list_recent_decisions_in_project(a.id, 10).unwrap();

    let titles: Vec<_> = recent.iter().map(|d| d.summary.title.as_str()).collect();
    assert_eq!(titles, ["a new", "a old"]);
    assert_eq!(recent[0].summary.id, newest_a.id);
    assert_eq!(
        store
            .list_recent_decisions_in_project(a.id, 1)
            .unwrap()
            .len(),
        1
    );
    assert!(
        store
            .list_recent_decisions_in_project(a.id, 0)
            .unwrap()
            .is_empty()
    );
    // The unscoped list is unchanged.
    assert_eq!(store.list_recent_decisions(10).unwrap().len(), 3);
}
