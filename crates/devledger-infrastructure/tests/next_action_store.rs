//! Next-action persistence against real SQLite databases.

use devledger_application::ports::{
    ActionScope, DecisionStore, JournalStore, KanbanStore, NextActionStore, ProjectStore,
    RepositoryStore, StoreError,
};
use devledger_domain::common::Timestamp;
use devledger_domain::decisions::{Decision, DecisionInput};
use devledger_domain::journal::{EntryInput, JournalEntry};
use devledger_domain::kanban::{Column, Task, TaskId, TaskInput};
use devledger_domain::next_actions::{ActionStatus, NextAction, NextActionId, NextActionInput};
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

fn note(store: &SqliteStore) -> JournalEntry {
    let entry = JournalEntry::create(
        &EntryInput {
            title: "Note".to_owned(),
            ..EntryInput::default()
        },
        at(1),
    )
    .unwrap();
    store.insert_entry(&entry).unwrap();
    entry
}

fn adr(store: &SqliteStore, project: &Project) -> Decision {
    let number = store.next_decision_number(project.id).unwrap();
    let decision = Decision::create(
        &DecisionInput {
            title: "Use SQLite".to_owned(),
            project: Some(project.id),
            ..DecisionInput::default()
        },
        number,
        at(1),
    )
    .unwrap();
    store.insert_decision(&decision).unwrap();
    decision
}

/// A task on a new board of `project`.
fn board_task(store: &SqliteStore, project: &Project) -> TaskId {
    let column = Column::create(project.id, "To do", at(1)).unwrap();
    assert!(
        store
            .seed_columns(project.id, std::slice::from_ref(&column))
            .unwrap()
    );
    let task = Task::create(
        column.id,
        &TaskInput {
            title: "Ship it".to_owned(),
            ..TaskInput::default()
        },
        at(1),
    )
    .unwrap();
    store.insert_task(&task).unwrap();
    task.id
}

fn action(title: &str, created: i64) -> NextAction {
    NextAction::create(
        &NextActionInput {
            title: title.to_owned(),
            description: "Some\ndetails".to_owned(),
            ..NextActionInput::default()
        },
        at(created),
    )
    .unwrap()
}

fn titles(store: &SqliteStore, scope: ActionScope) -> Vec<String> {
    store
        .list_actions(scope)
        .unwrap()
        .iter()
        .map(|a| a.title.to_string())
        .collect()
}

#[test]
fn an_action_round_trips_with_every_field() {
    let store = store();
    let apollo = project(&store, "Apollo");
    let (repo, entry, decision) = (repository(&store), note(&store), adr(&store, &apollo));
    let mut input = action("Full", 10).to_input();
    input.project = Some(apollo.id);
    input.repository = Some(repo.id);
    input.journal_entry = Some(entry.id);
    input.decision = Some(decision.id);
    input.task = Some(board_task(&store, &apollo));
    input.status = ActionStatus::Done;
    let full = NextAction::create(&input, at(10)).unwrap();

    store.insert_action(&full).unwrap();
    assert_eq!(store.get_action(full.id).unwrap().unwrap(), full);
    assert_eq!(store.get_action(NextActionId::generate()).unwrap(), None);
}

#[test]
fn updating_replaces_the_content_and_reopening_clears_completion() {
    let store = store();
    let mut a = action("Before", 10);
    store.insert_action(&a).unwrap();

    let mut done = a.to_input();
    done.status = ActionStatus::Done;
    done.title = "After".to_owned();
    a.revise(&done, at(20)).unwrap();
    store.update_action(&a).unwrap();
    let stored = store.get_action(a.id).unwrap().unwrap();
    assert_eq!(
        (stored.title.as_str(), stored.completed_at),
        ("After", Some(at(20)))
    );

    let mut open = a.to_input();
    open.status = ActionStatus::Open;
    a.revise(&open, at(30)).unwrap();
    store.update_action(&a).unwrap();
    assert_eq!(store.get_action(a.id).unwrap().unwrap().completed_at, None);
}

#[test]
fn updating_or_deleting_a_missing_action_is_not_found() {
    let store = store();
    let ghost = action("Ghost", 1);
    assert!(matches!(
        store.update_action(&ghost),
        Err(StoreError::NotFound { .. })
    ));
    assert!(matches!(
        store.delete_action(ghost.id),
        Err(StoreError::NotFound { .. })
    ));
}

#[test]
fn naming_something_that_does_not_exist_is_a_conflict() {
    let store = store();
    let other = SqliteStore::open_in_memory().unwrap();
    let (p, r, e) = (
        project(&other, "Elsewhere"),
        repository(&other),
        note(&other),
    );
    let apollo = project(&other, "Again");
    let d = adr(&other, &apollo);
    for edit in [
        (|i: &mut NextActionInput, p: &Project, _: &Repository, _: &JournalEntry, _: &Decision| {
            i.project = Some(p.id);
        }) as fn(&mut NextActionInput, &Project, &Repository, &JournalEntry, &Decision),
        |i, _, r, _, _| i.repository = Some(r.id),
        |i, _, _, e, _| i.journal_entry = Some(e.id),
        |i, _, _, _, d| i.decision = Some(d.id),
    ] {
        let mut input = action("Dangling", 1).to_input();
        edit(&mut input, &p, &r, &e, &d);
        let dangling = NextAction::create(&input, at(1)).unwrap();
        assert!(matches!(
            store.insert_action(&dangling),
            Err(StoreError::Conflict { .. })
        ));
        assert!(store.get_action(dangling.id).unwrap().is_none());
    }
}

#[test]
fn listing_orders_open_oldest_first_then_done_newest_first() {
    let store = store();
    let mut made = Vec::new();
    for (created, title) in [
        (100, "first"),
        (200, "second"),
        (300, "third"),
        (400, "fourth"),
    ] {
        let a = action(title, created);
        store.insert_action(&a).unwrap();
        made.push(a);
    }
    for (index, when) in [(0, 1_000), (2, 2_000)] {
        let mut a = made[index].clone();
        let mut input = a.to_input();
        input.status = ActionStatus::Done;
        a.revise(&input, at(when)).unwrap();
        store.update_action(&a).unwrap();
    }
    assert_eq!(
        titles(&store, ActionScope::All),
        ["second", "fourth", "third", "first"]
    );
}

#[test]
fn listing_filters_by_every_scope() {
    let store = store();
    let apollo = project(&store, "Apollo");
    let gemini = project(&store, "Gemini");
    let (repo, entry, decision) = (repository(&store), note(&store), adr(&store, &apollo));
    let add = |title: &str, edit: &dyn Fn(&mut NextActionInput)| {
        let mut input = action(title, 1).to_input();
        edit(&mut input);
        store
            .insert_action(&NextAction::create(&input, at(1)).unwrap())
            .unwrap();
    };
    add("p", &|i| i.project = Some(apollo.id));
    add("q", &|i| i.project = Some(gemini.id));
    add("r", &|i| i.repository = Some(repo.id));
    add("e", &|i| i.journal_entry = Some(entry.id));
    add("d", &|i| i.decision = Some(decision.id));

    assert_eq!(titles(&store, ActionScope::All).len(), 5);
    assert_eq!(titles(&store, ActionScope::Project(apollo.id)), ["p"]);
    assert_eq!(titles(&store, ActionScope::Project(gemini.id)), ["q"]);
    assert_eq!(titles(&store, ActionScope::Repository(repo.id)), ["r"]);
    assert_eq!(titles(&store, ActionScope::JournalEntry(entry.id)), ["e"]);
    assert_eq!(titles(&store, ActionScope::Decision(decision.id)), ["d"]);
}

#[test]
fn deleting_what_an_action_names_keeps_the_action() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("db.sqlite");
    let store = SqliteStore::open(&path).unwrap();
    let apollo = project(&store, "Apollo");
    let (repo, entry, decision) = (repository(&store), note(&store), adr(&store, &apollo));
    let mut input = action("Survivor", 1).to_input();
    input.project = Some(apollo.id);
    input.repository = Some(repo.id);
    input.journal_entry = Some(entry.id);
    input.decision = Some(decision.id);
    let a = NextAction::create(&input, at(1)).unwrap();
    store.insert_action(&a).unwrap();

    store.delete_entry(entry.id).unwrap();
    store.delete_decision(decision.id).unwrap();
    store.delete_repository(repo.id).unwrap();
    // Projects are archived, never deleted, but the schema still says what
    // would happen: the link goes, the action stays.
    let raw = rusqlite::Connection::open(&path).unwrap();
    raw.pragma_update(None, "foreign_keys", true).unwrap();
    raw.execute("DELETE FROM projects", []).unwrap();

    let kept = store.get_action(a.id).unwrap().unwrap();
    assert_eq!(
        (
            kept.project,
            kept.repository,
            kept.journal_entry,
            kept.decision
        ),
        (None, None, None, None)
    );
    assert_eq!(kept.title.as_str(), "Survivor");
}

#[test]
fn the_decision_project_lookup_finds_the_project_or_nothing() {
    let store = store();
    let apollo = project(&store, "Apollo");
    let decision = adr(&store, &apollo);
    assert_eq!(
        NextActionStore::decision_project(&store, decision.id).unwrap(),
        Some(apollo.id)
    );
    store.delete_decision(decision.id).unwrap();
    assert_eq!(
        NextActionStore::decision_project(&store, decision.id).unwrap(),
        None
    );
}

#[test]
fn the_database_itself_refuses_bad_rows() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("db.sqlite");
    drop(SqliteStore::open(&path).unwrap());
    let raw = rusqlite::Connection::open(&path).unwrap();
    let insert = |title: &str, description: &str| {
        raw.execute(
            "INSERT INTO next_actions (id, title, description, created_at, updated_at) \
             VALUES (hex(randomblob(8)), ?1, ?2, 1, 1)",
            [title, description],
        )
    };
    assert!(insert("ok", "fine").is_ok());
    assert!(insert("", "").is_err(), "empty title");
    assert!(insert(&"x".repeat(201), "").is_err(), "long title");
    assert!(
        insert("ok", &"x".repeat(16 * 1024 + 1)).is_err(),
        "big text"
    );
    assert!(insert("ok", &"x".repeat(16 * 1024)).is_ok());
}

#[test]
fn a_version_six_database_upgrades_and_keeps_everything() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("v6.db");
    let entry_id = devledger_domain::journal::JournalEntryId::generate().to_string();
    {
        let connection = rusqlite::Connection::open(&path).unwrap();
        for sql in [
            include_str!("../src/persistence/migrations/0001_initial.sql"),
            include_str!("../src/persistence/migrations/0002_discovery.sql"),
            include_str!("../src/persistence/migrations/0003_preferences.sql"),
            include_str!("../src/persistence/migrations/0004_remote_inventory.sql"),
            include_str!("../src/persistence/migrations/0005_journal.sql"),
            include_str!("../src/persistence/migrations/0006_decisions.sql"),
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
        connection.pragma_update(None, "user_version", 6).unwrap();
    }

    let store = SqliteStore::open(&path).unwrap();
    assert_eq!(store.schema_version().unwrap(), SCHEMA_VERSION);
    assert_eq!(store.list_entries().unwrap().len(), 1, "journal untouched");
    let a = action("After upgrade", 5);
    store.insert_action(&a).unwrap();
    assert_eq!(store.get_action(a.id).unwrap().unwrap(), a);
}

#[test]
fn actions_survive_a_restart() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("db.sqlite");
    let a = action("Persistent", 1);
    {
        let store = SqliteStore::open(&path).unwrap();
        store.insert_action(&a).unwrap();
    }
    let store = SqliteStore::open(&path).unwrap();
    assert_eq!(store.get_action(a.id).unwrap().unwrap(), a);
}

#[test]
fn an_action_naming_a_missing_task_is_a_conflict() {
    let store = store();
    let mut input = action("Orphan", 10).to_input();
    input.task = Some(TaskId::generate());
    let orphan = NextAction::create(&input, at(10)).unwrap();
    assert!(matches!(
        store.insert_action(&orphan),
        Err(StoreError::Conflict { .. })
    ));
    // And on update, where the action existed without it.
    let plain = action("Plain", 11);
    store.insert_action(&plain).unwrap();
    let mut with_task = plain.clone();
    with_task.task = Some(TaskId::generate());
    assert!(matches!(
        store.update_action(&with_task),
        Err(StoreError::Conflict { .. })
    ));
    assert_eq!(store.get_action(plain.id).unwrap().unwrap().task, None);
}

#[test]
fn actions_are_listed_by_task_and_the_link_updates() {
    let store = store();
    let apollo = project(&store, "Apollo");
    let task = board_task(&store, &apollo);
    let mut linked = action("Linked", 10);
    linked.task = Some(task);
    store.insert_action(&linked).unwrap();
    store.insert_action(&action("Loose", 11)).unwrap();
    assert_eq!(titles(&store, ActionScope::Task(task)), ["Linked"]);

    linked.task = None;
    store.update_action(&linked).unwrap();
    assert!(titles(&store, ActionScope::Task(task)).is_empty());
}

#[test]
fn deleting_the_task_keeps_the_action_and_clears_the_link() {
    let store = store();
    let apollo = project(&store, "Apollo");
    let task = board_task(&store, &apollo);
    let mut linked = action("Keep me", 10);
    linked.task = Some(task);
    linked.project = Some(apollo.id);
    store.insert_action(&linked).unwrap();

    store.delete_task(task).unwrap();
    let kept = store.get_action(linked.id).unwrap().unwrap();
    assert_eq!(kept.task, None);
    assert_eq!(kept.project, Some(apollo.id));
}

#[test]
fn a_tasks_project_is_the_project_of_its_boards_column() {
    let store = store();
    let (apollo, gemini) = (project(&store, "Apollo"), project(&store, "Gemini"));
    let (on_apollo, on_gemini) = (board_task(&store, &apollo), board_task(&store, &gemini));
    assert_eq!(store.task_project(on_apollo).unwrap(), Some(apollo.id));
    assert_eq!(store.task_project(on_gemini).unwrap(), Some(gemini.id));
    assert_eq!(store.task_project(TaskId::generate()).unwrap(), None);
}

#[test]
fn a_database_from_before_the_link_gets_the_column_on_upgrade() {
    // Build a version-9 database by hand, add an action, then open it.
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("old.db");
    {
        let first = SqliteStore::open(&path).unwrap();
        let a = action("Old", 10);
        first.insert_action(&a).unwrap();
    }
    {
        // Rewind: undo migrations 11 and 10 and the version, as a slice-29 file
        // would be (a later migration's column must go too, or it would be
        // added twice on the way back up).
        let conn = rusqlite::Connection::open(&path).unwrap();
        conn.execute_batch(
            "ALTER TABLE repositories DROP COLUMN pinned_at; \
             ALTER TABLE board_columns DROP COLUMN color; \
             DROP INDEX idx_actions_task; ALTER TABLE next_actions DROP COLUMN task_id; \
             PRAGMA user_version = 9;",
        )
        .unwrap();
    }
    let upgraded = SqliteStore::open(&path).unwrap();
    assert_eq!(upgraded.schema_version().unwrap(), SCHEMA_VERSION);
    let all = upgraded.list_actions(ActionScope::All).unwrap();
    assert_eq!(all.len(), 1);
    assert_eq!(all[0].task, None);
}
