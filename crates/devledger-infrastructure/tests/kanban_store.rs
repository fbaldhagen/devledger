//! Board persistence against real SQLite databases.

use devledger_application::ports::{
    DecisionStore, JournalStore, KanbanStore, ProjectStore, RepositoryStore, StoreError,
};
use devledger_domain::common::Timestamp;
use devledger_domain::decisions::{Decision, DecisionInput};
use devledger_domain::journal::{EntryInput, JournalEntry};
use devledger_domain::kanban::{Column, ColumnColor, ColumnId, Task, TaskId, TaskInput};
use devledger_domain::projects::{Project, ProjectId, ProjectName};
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

fn column(project: ProjectId, name: &str) -> Column {
    Column::create(project, name, at(1)).unwrap()
}

fn task(column: ColumnId, title: &str) -> Task {
    Task::create(
        column,
        &TaskInput {
            title: title.to_owned(),
            description: "Some\ndetails".to_owned(),
            ..TaskInput::default()
        },
        at(1),
    )
    .unwrap()
}

/// A project with columns A, B, C (in that order).
fn board(store: &SqliteStore) -> (Project, Vec<Column>) {
    let p = project(store, "App");
    let columns: Vec<_> = ["A", "B", "C"].iter().map(|n| column(p.id, n)).collect();
    for c in &columns {
        store.insert_column(c).unwrap();
    }
    (p, columns)
}

fn names(store: &SqliteStore, project: ProjectId) -> Vec<String> {
    store
        .list_columns(project)
        .unwrap()
        .iter()
        .map(|c| c.name.to_string())
        .collect()
}

fn titles_in(store: &SqliteStore, project: ProjectId, column: ColumnId) -> Vec<String> {
    store
        .list_tasks(project)
        .unwrap()
        .iter()
        .filter(|t| t.column == column)
        .map(|t| t.title.to_string())
        .collect()
}

fn conflict<T: std::fmt::Debug>(result: &Result<T, StoreError>) {
    assert!(
        matches!(result, Err(StoreError::Conflict { .. })),
        "expected a conflict, got {result:?}"
    );
}

#[test]
fn seeding_stores_the_columns_in_order_once() {
    let s = store();
    let p = project(&s, "App");
    let defaults: Vec<_> = ["To do", "Doing", "Done"]
        .iter()
        .map(|n| column(p.id, n))
        .collect();
    assert!(s.seed_columns(p.id, &defaults).unwrap());
    assert_eq!(names(&s, p.id), ["To do", "Doing", "Done"]);

    let others = vec![column(p.id, "Other")];
    assert!(
        !s.seed_columns(p.id, &others).unwrap(),
        "already has columns"
    );
    assert_eq!(names(&s, p.id), ["To do", "Doing", "Done"]);
}

#[test]
fn seeding_for_a_missing_project_stores_nothing() {
    let s = store();
    let ghost = ProjectId::generate();
    conflict(&s.seed_columns(ghost, &[column(ghost, "A")]));
    assert!(s.list_columns(ghost).unwrap().is_empty());
}

#[test]
fn a_failed_seed_leaves_no_partial_board() {
    let s = store();
    let p = project(&s, "App");
    // The second column repeats a name, so the whole seed must roll back.
    let result = s.seed_columns(p.id, &[column(p.id, "A"), column(p.id, "A")]);
    conflict(&result);
    assert!(s.list_columns(p.id).unwrap().is_empty());
}

#[test]
fn columns_are_added_at_the_end_and_round_trip() {
    let s = store();
    let (p, columns) = board(&s);
    assert_eq!(names(&s, p.id), ["A", "B", "C"]);
    assert_eq!(s.get_column(columns[1].id).unwrap().unwrap(), columns[1]);
    assert_eq!(s.get_column(ColumnId::generate()).unwrap(), None);
}

/// An id that sorts before every id the application would generate, so that
/// only the stored position can put the item last.
fn lowest_id<T>() -> devledger_domain::common::Id<T> {
    "00000000-0000-7000-8000-000000000000".parse().unwrap()
}

#[test]
fn a_columns_colour_is_stored_changed_and_cleared_without_touching_its_place() {
    let s = store();
    let (p, columns) = board(&s);
    assert!(
        s.list_columns(p.id)
            .unwrap()
            .iter()
            .all(|c| c.color.is_none())
    );

    // Every colour in the palette round-trips.
    for (column, color) in columns.iter().zip(ColumnColor::ALL) {
        let mut coloured = column.clone();
        coloured.color = Some(color);
        s.update_column(&coloured).unwrap();
        assert_eq!(s.get_column(column.id).unwrap().unwrap().color, Some(color));
    }
    for color in ColumnColor::ALL {
        let mut middle = columns[1].clone();
        middle.color = Some(color);
        s.update_column(&middle).unwrap();
        assert_eq!(s.list_columns(p.id).unwrap()[1].color, Some(color));
    }
    assert_eq!(names(&s, p.id), ["A", "B", "C"]);

    let mut plain = columns[1].clone();
    plain.color = None;
    s.update_column(&plain).unwrap();
    assert_eq!(s.list_columns(p.id).unwrap()[1].color, None);
    // The other columns kept theirs.
    assert_eq!(
        s.list_columns(p.id).unwrap()[0].color,
        Some(ColumnColor::ALL[0])
    );
}

#[test]
fn a_column_inserted_with_a_colour_keeps_it() {
    let s = store();
    let p = project(&s, "App");
    let mut c = column(p.id, "Blocked");
    c.color = Some(ColumnColor::Red);
    s.insert_column(&c).unwrap();
    assert_eq!(
        s.get_column(c.id).unwrap().unwrap().color,
        Some(ColumnColor::Red)
    );
}

#[test]
fn a_damaged_colour_cannot_be_stored_and_one_found_in_the_file_is_not_read() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("board.db");
    let s = SqliteStore::open(&path).unwrap();
    let (p, columns) = board(&s);
    let raw = rusqlite::Connection::open(&path).unwrap();
    // The database itself refuses a colour that is not in the list.
    assert!(
        raw.execute(
            "UPDATE board_columns SET color = 'chartreuse' WHERE name = 'A'",
            [],
        )
        .is_err()
    );
    // And if one got in anyway, reading says so rather than guessing.
    raw.execute_batch("PRAGMA ignore_check_constraints = ON;")
        .unwrap();
    raw.execute(
        "UPDATE board_columns SET color = 'chartreuse' WHERE name = 'A'",
        [],
    )
    .unwrap();
    assert!(s.get_column(columns[0].id).is_err());
    assert!(s.list_columns(p.id).is_err());
    assert!(s.get_column(columns[1].id).unwrap().is_some());
}

#[test]
fn a_column_in_a_file_from_before_colours_opens_plain() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("old.db");
    let (project_id, column_id);
    {
        let s = SqliteStore::open(&path).unwrap();
        let (p, columns) = board(&s);
        (project_id, column_id) = (p.id, columns[0].id);
    }
    {
        let raw = rusqlite::Connection::open(&path).unwrap();
        raw.execute_batch(
            "ALTER TABLE repositories DROP COLUMN pinned_at; \
             ALTER TABLE board_columns DROP COLUMN color; PRAGMA user_version = 10;",
        )
        .unwrap();
    }
    let s = SqliteStore::open(&path).unwrap();
    assert_eq!(s.list_columns(project_id).unwrap().len(), 3);
    assert_eq!(s.get_column(column_id).unwrap().unwrap().color, None);
}

#[test]
fn a_column_or_task_added_later_goes_last_even_if_its_id_sorts_first() {
    let s = store();
    let (p, c) = board(&s);
    let late = Column {
        id: lowest_id(),
        ..column(p.id, "Late")
    };
    s.insert_column(&late).unwrap();
    assert_eq!(names(&s, p.id), ["A", "B", "C", "Late"]);

    s.insert_task(&task(c[0].id, "first")).unwrap();
    let later = Task {
        id: lowest_id(),
        ..task(c[0].id, "later")
    };
    s.insert_task(&later).unwrap();
    assert_eq!(titles_in(&s, p.id, c[0].id), ["first", "later"]);
}

#[test]
fn a_column_name_is_unique_within_a_project_only() {
    let s = store();
    let (p, _) = board(&s);
    conflict(&s.insert_column(&column(p.id, "A")));
    let other = project(&s, "Other");
    s.insert_column(&column(other.id, "A")).unwrap();
    conflict(&s.insert_column(&column(ProjectId::generate(), "A")));
}

#[test]
fn renaming_changes_only_the_name_and_time() {
    let s = store();
    let (p, columns) = board(&s);
    let mut renamed = columns[0].clone();
    renamed.rename("Backlog", at(5)).unwrap();
    s.update_column(&renamed).unwrap();
    assert_eq!(names(&s, p.id), ["Backlog", "B", "C"], "place kept");
    let stored = s.get_column(renamed.id).unwrap().unwrap();
    assert_eq!((stored.updated_at, stored.created_at), (at(5), at(1)));

    // A changed project in the argument is ignored.
    let mut moved = renamed.clone();
    moved.project = ProjectId::generate();
    s.update_column(&moved).unwrap();
    assert_eq!(s.get_column(renamed.id).unwrap().unwrap().project, p.id);

    conflict(&s.update_column(&Column {
        name: columns[1].name.clone(),
        ..renamed
    }));
    assert!(matches!(
        s.update_column(&column(p.id, "Ghost")),
        Err(StoreError::NotFound { entity: "column" })
    ));
}

#[test]
fn columns_move_and_other_projects_are_untouched() {
    let s = store();
    let (p, c) = board(&s);
    let q = project(&s, "Q");
    for n in ["A", "B", "C"] {
        s.insert_column(&column(q.id, n)).unwrap();
    }
    s.move_column(c[2].id, 0).unwrap();
    assert_eq!(names(&s, p.id), ["C", "A", "B"]);
    s.move_column(c[2].id, 99).unwrap();
    assert_eq!(names(&s, p.id), ["A", "B", "C"]);
    s.move_column(c[0].id, 1).unwrap();
    assert_eq!(names(&s, p.id), ["B", "A", "C"]);
    assert_eq!(names(&s, q.id), ["A", "B", "C"]);
    assert!(matches!(
        s.move_column(ColumnId::generate(), 0),
        Err(StoreError::NotFound { entity: "column" })
    ));
}

#[test]
fn a_column_added_after_a_gap_still_goes_last() {
    let s = store();
    let (p, c) = board(&s);
    s.delete_column(c[0].id).unwrap();
    s.insert_column(&column(p.id, "D")).unwrap();
    assert_eq!(names(&s, p.id), ["B", "C", "D"]);
}

#[test]
fn a_column_with_tasks_cannot_be_deleted_and_keeps_them() {
    let s = store();
    let (p, c) = board(&s);
    let t = task(c[0].id, "Keep");
    s.insert_task(&t).unwrap();
    conflict(&s.delete_column(c[0].id));
    assert_eq!(s.list_tasks(p.id).unwrap(), [t]);
    s.delete_column(c[1].id).unwrap();
    assert!(matches!(
        s.delete_column(c[1].id),
        Err(StoreError::NotFound { entity: "column" })
    ));
}

#[test]
fn tasks_are_added_at_the_bottom_and_listed_column_by_column() {
    let s = store();
    let (p, c) = board(&s);
    for (col, title) in [(1, "b1"), (0, "a1"), (1, "b2"), (0, "a2"), (2, "c1")] {
        s.insert_task(&task(c[col].id, title)).unwrap();
    }
    let all: Vec<_> = s
        .list_tasks(p.id)
        .unwrap()
        .iter()
        .map(|t| t.title.to_string())
        .collect();
    assert_eq!(all, ["a1", "a2", "b1", "b2", "c1"]);
    // A reordered column list reorders the tasks with it.
    s.move_column(c[2].id, 0).unwrap();
    let all: Vec<_> = s
        .list_tasks(p.id)
        .unwrap()
        .iter()
        .map(|t| t.title.to_string())
        .collect();
    assert_eq!(all, ["c1", "a1", "a2", "b1", "b2"]);
}

#[test]
fn another_projects_tasks_are_not_listed() {
    let s = store();
    let (p, c) = board(&s);
    let q = project(&s, "Q");
    let qc = column(q.id, "A");
    s.insert_column(&qc).unwrap();
    s.insert_task(&task(c[0].id, "mine")).unwrap();
    s.insert_task(&task(qc.id, "theirs")).unwrap();
    assert_eq!(titles_in(&s, p.id, c[0].id), ["mine"]);
    assert_eq!(s.list_tasks(q.id).unwrap().len(), 1);
}

#[test]
fn a_task_round_trips_with_its_links() {
    let s = store();
    let (p, c) = board(&s);
    let repo = Repository::new_local(RepositoryName::new("moon").unwrap(), "", at(1));
    s.insert_repository(&repo).unwrap();
    let entry = JournalEntry::create(
        &EntryInput {
            title: "Note".to_owned(),
            ..EntryInput::default()
        },
        at(1),
    )
    .unwrap();
    s.insert_entry(&entry).unwrap();
    let number = s.next_decision_number(p.id).unwrap();
    let adr = Decision::create(
        &DecisionInput {
            title: "Use SQLite".to_owned(),
            project: Some(p.id),
            ..DecisionInput::default()
        },
        number,
        at(1),
    )
    .unwrap();
    s.insert_decision(&adr).unwrap();

    let linked = Task::create(
        c[0].id,
        &TaskInput {
            title: "Ünïcode ✓".to_owned(),
            description: "line1\nline2".to_owned(),
            repository: Some(repo.id),
            journal_entry: Some(entry.id),
            decision: Some(adr.id),
        },
        at(7),
    )
    .unwrap();
    s.insert_task(&linked).unwrap();
    assert_eq!(s.get_task(linked.id).unwrap().unwrap(), linked);
    assert_eq!(s.decision_project(adr.id).unwrap(), Some(p.id));
    assert_eq!(
        s.decision_project(devledger_domain::decisions::DecisionId::generate())
            .unwrap(),
        None
    );

    // Deleting what it names keeps the task and only drops the link.
    s.delete_repository(repo.id).unwrap();
    s.delete_entry(entry.id).unwrap();
    s.delete_decision(adr.id).unwrap();
    let kept = s.get_task(linked.id).unwrap().unwrap();
    assert_eq!(
        (kept.repository, kept.journal_entry, kept.decision),
        (None, None, None)
    );
    assert_eq!(kept.title, linked.title);
}

#[test]
fn a_task_cannot_name_something_that_does_not_exist() {
    let s = store();
    let (_, c) = board(&s);
    conflict(&s.insert_task(&task(ColumnId::generate(), "orphan")));
    for input in [
        TaskInput {
            repository: Some(devledger_domain::repositories::RepositoryId::generate()),
            ..TaskInput::default()
        },
        TaskInput {
            journal_entry: Some(devledger_domain::journal::JournalEntryId::generate()),
            ..TaskInput::default()
        },
        TaskInput {
            decision: Some(devledger_domain::decisions::DecisionId::generate()),
            ..TaskInput::default()
        },
    ] {
        let t = Task::create(
            c[0].id,
            &TaskInput {
                title: "x".to_owned(),
                ..input
            },
            at(1),
        )
        .unwrap();
        conflict(&s.insert_task(&t));
    }
}

#[test]
fn updating_changes_content_but_never_column_or_place() {
    let s = store();
    let (p, c) = board(&s);
    let first = task(c[0].id, "one");
    s.insert_task(&first).unwrap();
    s.insert_task(&task(c[0].id, "two")).unwrap();

    let mut edited = first.clone();
    edited
        .revise(
            &TaskInput {
                title: "ONE".to_owned(),
                description: "new".to_owned(),
                ..TaskInput::default()
            },
            at(9),
        )
        .unwrap();
    // Even if the argument names another column, the stored column stays.
    edited.column = c[2].id;
    s.update_task(&edited).unwrap();

    assert_eq!(titles_in(&s, p.id, c[0].id), ["ONE", "two"]);
    let stored = s.get_task(first.id).unwrap().unwrap();
    assert_eq!(
        (
            stored.column,
            stored.description.as_str(),
            stored.updated_at
        ),
        (c[0].id, "new", at(9))
    );
    assert!(matches!(
        s.update_task(&task(c[0].id, "ghost")),
        Err(StoreError::NotFound { entity: "task" })
    ));
}

#[test]
fn tasks_move_within_and_between_columns() {
    let s = store();
    let (p, c) = board(&s);
    let ids: Vec<TaskId> = ["a", "b", "c"]
        .iter()
        .map(|t| {
            let t = task(c[0].id, t);
            s.insert_task(&t).unwrap();
            t.id
        })
        .collect();
    for t in ["x", "y"] {
        s.insert_task(&task(c[1].id, t)).unwrap();
    }

    s.move_task(ids[2], c[0].id, 0).unwrap();
    assert_eq!(titles_in(&s, p.id, c[0].id), ["c", "a", "b"]);
    s.move_task(ids[2], c[0].id, 99).unwrap();
    assert_eq!(titles_in(&s, p.id, c[0].id), ["a", "b", "c"]);

    s.move_task(ids[0], c[1].id, 1).unwrap();
    assert_eq!(titles_in(&s, p.id, c[0].id), ["b", "c"]);
    assert_eq!(titles_in(&s, p.id, c[1].id), ["x", "a", "y"]);
    assert_eq!(s.get_task(ids[0]).unwrap().unwrap().column, c[1].id);

    // The column it left has a gap in its numbering; new tasks still go last.
    s.insert_task(&task(c[0].id, "d")).unwrap();
    assert_eq!(titles_in(&s, p.id, c[0].id), ["b", "c", "d"]);
    s.move_task(ids[1], c[0].id, 0).unwrap();
    assert_eq!(titles_in(&s, p.id, c[0].id), ["b", "c", "d"]);
}

#[test]
fn moving_leaves_content_and_changed_time_alone() {
    let s = store();
    let (_, c) = board(&s);
    let t = task(c[0].id, "a");
    s.insert_task(&t).unwrap();
    s.move_task(t.id, c[2].id, 0).unwrap();
    let moved = s.get_task(t.id).unwrap().unwrap();
    assert_eq!(
        Task {
            column: t.column,
            ..moved
        },
        t
    );
}

#[test]
fn a_refused_move_changes_nothing() {
    let s = store();
    let (p, c) = board(&s);
    let t = task(c[0].id, "a");
    s.insert_task(&t).unwrap();
    conflict(&s.move_task(t.id, ColumnId::generate(), 0));
    assert!(matches!(
        s.move_task(TaskId::generate(), c[0].id, 0),
        Err(StoreError::NotFound { entity: "task" })
    ));
    assert_eq!(s.list_tasks(p.id).unwrap(), [t]);
}

#[test]
fn deleting_a_task_removes_only_it() {
    let s = store();
    let (p, c) = board(&s);
    let (gone, kept) = (task(c[0].id, "a"), task(c[0].id, "b"));
    s.insert_task(&gone).unwrap();
    s.insert_task(&kept).unwrap();
    s.delete_task(gone.id).unwrap();
    assert_eq!(titles_in(&s, p.id, c[0].id), ["b"]);
    assert!(matches!(
        s.delete_task(gone.id),
        Err(StoreError::NotFound { entity: "task" })
    ));
}

#[test]
fn a_large_column_stays_in_order_after_a_move() {
    let s = store();
    let (p, c) = board(&s);
    let ids: Vec<TaskId> = (0..500)
        .map(|n| {
            let t = task(c[0].id, &format!("t{n:03}"));
            s.insert_task(&t).unwrap();
            t.id
        })
        .collect();
    s.move_task(ids[10], c[0].id, 250).unwrap();
    let titles = titles_in(&s, p.id, c[0].id);
    assert_eq!(titles.len(), 500);
    assert_eq!(titles[250], "t010");
    assert_eq!(titles[9], "t009");
    assert_eq!(titles[10], "t011");
}

/// Raw access with foreign keys on, to prove what the database itself refuses.
fn raw(path: &std::path::Path) -> rusqlite::Connection {
    let connection = rusqlite::Connection::open(path).unwrap();
    connection
        .pragma_update(None, "foreign_keys", true)
        .unwrap();
    connection
}

#[test]
fn the_database_refuses_bad_rows_whatever_the_application_does() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("db.sqlite");
    let s = SqliteStore::open(&path).unwrap();
    let (p, c) = board(&s);
    let connection = raw(&path);
    let insert = |title: &str, description: &str, position: i64| {
        connection.execute(
            "INSERT INTO board_tasks (id, column_id, title, description, position, \
             created_at, updated_at) VALUES (?1, ?2, ?3, ?4, ?5, 1, 1)",
            rusqlite::params![
                TaskId::generate().to_string(),
                c[0].id.to_string(),
                title,
                description,
                position
            ],
        )
    };
    assert!(insert(&"x".repeat(200), "", 0).is_ok());
    assert!(insert(&"x".repeat(201), "", 0).is_err());
    assert!(insert("", "", 0).is_err());
    assert!(insert("ok", &"x".repeat(16 * 1024), 0).is_ok());
    assert!(insert("ok", &"x".repeat(16 * 1024 + 1), 0).is_err());
    assert!(insert("ok", "", -1).is_err());

    let column_insert = |name: &str| {
        connection.execute(
            "INSERT INTO board_columns (id, project_id, name, position, created_at, updated_at) \
             VALUES (?1, ?2, ?3, 9, 1, 1)",
            rusqlite::params![ColumnId::generate().to_string(), p.id.to_string(), name],
        )
    };
    assert!(column_insert(&"x".repeat(40)).is_ok());
    assert!(column_insert(&"y".repeat(41)).is_err());
    assert!(column_insert("").is_err());
}

#[test]
fn a_project_with_a_board_cannot_be_removed() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("db.sqlite");
    let s = SqliteStore::open(&path).unwrap();
    let (p, _) = board(&s);
    let connection = raw(&path);
    let result = connection.execute("DELETE FROM projects WHERE id = ?1", [p.id.to_string()]);
    assert!(
        result.is_err(),
        "the board must not vanish with its project"
    );
    assert_eq!(s.list_columns(p.id).unwrap().len(), 3);
}

#[test]
fn boards_survive_a_restart() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("db.sqlite");
    let (p, c) = {
        let s = SqliteStore::open(&path).unwrap();
        let (p, c) = board(&s);
        s.insert_task(&task(c[1].id, "persistent")).unwrap();
        s.move_column(c[2].id, 0).unwrap();
        (p, c)
    };
    let s = SqliteStore::open(&path).unwrap();
    assert_eq!(names(&s, p.id), ["C", "A", "B"]);
    assert_eq!(titles_in(&s, p.id, c[1].id), ["persistent"]);
}

#[test]
fn a_version_eight_database_upgrades_and_keeps_everything() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("v8.db");
    let project_id = ProjectId::generate().to_string();
    {
        let connection = rusqlite::Connection::open(&path).unwrap();
        for sql in [
            include_str!("../src/persistence/migrations/0001_initial.sql"),
            include_str!("../src/persistence/migrations/0002_discovery.sql"),
            include_str!("../src/persistence/migrations/0003_preferences.sql"),
            include_str!("../src/persistence/migrations/0004_remote_inventory.sql"),
            include_str!("../src/persistence/migrations/0005_journal.sql"),
            include_str!("../src/persistence/migrations/0006_decisions.sql"),
            include_str!("../src/persistence/migrations/0007_next_actions.sql"),
            include_str!("../src/persistence/migrations/0008_search.sql"),
        ] {
            connection.execute_batch(sql).unwrap();
        }
        connection
            .execute(
                "INSERT INTO projects (id, name, description, created_at, updated_at) \
                 VALUES (?1, 'Old project', '', 1, 1)",
                [&project_id],
            )
            .unwrap();
        connection.pragma_update(None, "user_version", 8).unwrap();
    }
    let s = SqliteStore::open(&path).unwrap();
    assert_eq!(s.schema_version().unwrap(), SCHEMA_VERSION);
    let id: ProjectId = project_id.parse().unwrap();
    assert!(s.get_project(id).unwrap().is_some(), "project untouched");
    let col = column(id, "After upgrade");
    s.insert_column(&col).unwrap();
    assert_eq!(s.list_columns(id).unwrap(), [col]);
}
