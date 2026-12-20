use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use devledger_domain::common::Timestamp;
use devledger_domain::decisions::{Decision, DecisionId, DecisionInput, DecisionNumber};
use devledger_domain::journal::{EntryInput, JournalEntry, JournalEntryId};
use devledger_domain::kanban::{
    Column, ColumnColor, ColumnId, DEFAULT_COLUMNS, KanbanError, MAX_COLUMNS, Task, TaskId,
    TaskInput,
};
use devledger_domain::projects::{Project, ProjectId, ProjectName};
use devledger_domain::repositories::{Repository, RepositoryName};

use super::*;
use crate::error::{ApplicationError, ApplicationResult};
use crate::ports::{
    DecisionStore, JournalStore, KanbanStore, ProjectStore, RepositoryStore, StoreResult,
};
use crate::testing::{InMemoryStore, ManualClock};

struct World {
    service: KanbanService,
    store: Arc<InMemoryStore>,
    clock: Arc<ManualClock>,
}

fn world() -> World {
    let store = Arc::new(InMemoryStore::default());
    let clock = Arc::new(ManualClock::at(1_000));
    World {
        service: KanbanService::new(store.clone(), clock.clone()),
        store,
        clock,
    }
}

fn at(ms: i64) -> Timestamp {
    Timestamp::from_unix_millis(ms)
}

fn project(w: &World, name: &str) -> ProjectId {
    let project = Project::new(ProjectName::new(name).unwrap(), "", at(1));
    w.store.insert_project(&project).unwrap();
    project.id
}

fn decision(w: &World, project: ProjectId) -> DecisionId {
    let decision = Decision::create(
        &DecisionInput {
            title: "Use SQLite".to_owned(),
            project: Some(project),
            ..DecisionInput::default()
        },
        DecisionNumber::FIRST,
        at(1),
    )
    .unwrap();
    w.store.insert_decision(&decision).unwrap();
    decision.id
}

fn input(title: &str) -> TaskInput {
    TaskInput {
        title: title.to_owned(),
        ..TaskInput::default()
    }
}

fn column_names(board: &Board) -> Vec<&str> {
    board.columns.iter().map(|c| c.name.as_str()).collect()
}

fn titles(board: &Board, column: ColumnId) -> Vec<&str> {
    board.tasks_in(column).map(|t| t.title.as_str()).collect()
}

fn kanban_error(result: ApplicationResult<impl std::fmt::Debug>) -> KanbanError {
    match result {
        Err(ApplicationError::Kanban(error)) => error,
        other => panic!("expected a board rule error, got {other:?}"),
    }
}

#[test]
fn a_new_board_gets_the_default_columns_once() {
    let w = world();
    let p = project(&w, "App");
    let first = w.service.board(p).unwrap();
    assert_eq!(column_names(&first), DEFAULT_COLUMNS);
    assert!(first.tasks.is_empty());
    let second = w.service.board(p).unwrap();
    assert_eq!(first, second, "the same columns, not new ones");
}

#[test]
fn boards_are_per_project() {
    let w = world();
    let (a, b) = (project(&w, "A"), project(&w, "B"));
    let board_a = w.service.board(a).unwrap();
    w.service
        .add_task(board_a.columns[0].id, &input("only in A"))
        .unwrap();
    let board_b = w.service.board(b).unwrap();
    assert!(board_b.tasks.is_empty());
    assert!(board_a.columns.iter().all(|c| c.project == a));
    assert!(board_b.columns.iter().all(|c| c.project == b));
    assert_eq!(w.service.board(a).unwrap().tasks.len(), 1);
}

#[test]
fn a_board_for_a_missing_project_is_refused() {
    let w = world();
    assert!(w.service.board(ProjectId::generate()).is_err());
}

#[test]
fn columns_are_added_at_the_end_with_clean_names() {
    let w = world();
    let p = project(&w, "App");
    w.service.board(p).unwrap();
    let column = w.service.add_column(p, "  Review ").unwrap();
    assert_eq!(column.name.as_str(), "Review");
    let board = w.service.board(p).unwrap();
    assert_eq!(
        column_names(&board),
        ["To do", "In progress", "Done", "Review"]
    );
}

#[test]
fn a_column_name_must_be_valid_and_unique_ignoring_case() {
    let w = world();
    let p = project(&w, "App");
    w.service.board(p).unwrap();
    assert_eq!(
        kanban_error(w.service.add_column(p, "  ")),
        KanbanError::EmptyColumnName
    );
    assert_eq!(
        kanban_error(w.service.add_column(p, "DONE")),
        KanbanError::DuplicateColumnName
    );
    // Another project may use the same names.
    let other = project(&w, "Other");
    w.service.board(other).unwrap();
    assert!(w.service.add_column(other, "Review").is_ok());
    assert!(w.service.add_column(p, "Review").is_ok());
}

#[test]
fn a_board_has_at_most_twelve_columns() {
    let w = world();
    let p = project(&w, "App");
    w.service.board(p).unwrap();
    for n in DEFAULT_COLUMNS.len()..MAX_COLUMNS {
        w.service.add_column(p, &format!("Column {n}")).unwrap();
    }
    assert_eq!(w.service.board(p).unwrap().columns.len(), MAX_COLUMNS);
    assert_eq!(
        kanban_error(w.service.add_column(p, "One too many")),
        KanbanError::TooManyColumns { max: MAX_COLUMNS }
    );
}

#[test]
fn renaming_checks_the_name_against_the_other_columns_only() {
    let w = world();
    let p = project(&w, "App");
    let board = w.service.board(p).unwrap();
    let (todo, doing) = (board.columns[0].id, board.columns[1].id);
    assert_eq!(
        kanban_error(w.service.rename_column(todo, "in PROGRESS")),
        KanbanError::DuplicateColumnName
    );
    // Changing only the case of its own name is fine.
    let renamed = w.service.rename_column(doing, "IN PROGRESS").unwrap();
    assert_eq!(renamed.name.as_str(), "IN PROGRESS");
    assert_eq!(
        w.service.board(p).unwrap().columns[1].name.as_str(),
        "IN PROGRESS"
    );
}

#[test]
fn renaming_moves_the_changed_time_only_on_a_real_change() {
    let w = world();
    let p = project(&w, "App");
    let id = w.service.board(p).unwrap().columns[0].id;
    w.clock.set(5_000);
    let same = w.service.rename_column(id, " To do ").unwrap();
    assert_eq!(same.updated_at, at(1_000));
    let changed = w.service.rename_column(id, "Backlog").unwrap();
    assert_eq!(changed.updated_at, at(5_000));
    assert_eq!(changed.created_at, at(1_000));
}

#[test]
fn colouring_a_column_is_remembered_cleared_and_writes_only_on_a_change() {
    let w = world();
    let p = project(&w, "App");
    let board = w.service.board(p).unwrap();
    let (a, b) = (board.columns[0].id, board.columns[1].id);
    assert!(board.columns.iter().all(|c| c.color.is_none()));

    w.clock.set(5_000);
    let blue = w.service.color_column(a, Some(ColumnColor::Blue)).unwrap();
    assert_eq!(
        (blue.color, blue.updated_at),
        (Some(ColumnColor::Blue), at(5_000))
    );
    let columns = w.service.board(p).unwrap().columns;
    assert_eq!(columns[0].color, Some(ColumnColor::Blue));
    // Only the chosen column changed.
    assert_eq!(columns[1].color, None);
    assert_eq!(columns[1].id, b);

    w.clock.set(9_000);
    let same = w.service.color_column(a, Some(ColumnColor::Blue)).unwrap();
    assert_eq!(same.updated_at, at(5_000));
    let cleared = w.service.color_column(a, None).unwrap();
    assert_eq!((cleared.color, cleared.updated_at), (None, at(9_000)));
    assert_eq!(w.service.board(p).unwrap().columns[0].color, None);
}

#[test]
fn renaming_a_column_keeps_its_colour_and_colouring_keeps_its_name() {
    let w = world();
    let p = project(&w, "App");
    let id = w.service.board(p).unwrap().columns[0].id;
    w.service.color_column(id, Some(ColumnColor::Teal)).unwrap();
    let renamed = w.service.rename_column(id, "Backlog").unwrap();
    assert_eq!(renamed.color, Some(ColumnColor::Teal));
    w.service.color_column(id, Some(ColumnColor::Pink)).unwrap();
    let column = &w.service.board(p).unwrap().columns[0];
    assert_eq!(
        (column.name.as_str(), column.color),
        ("Backlog", Some(ColumnColor::Pink))
    );
}

#[test]
fn colouring_a_column_that_does_not_exist_is_refused() {
    let w = world();
    assert!(
        w.service
            .color_column(ColumnId::generate(), Some(ColumnColor::Red))
            .is_err()
    );
}

#[test]
fn columns_can_be_moved_and_an_index_past_the_end_means_last() {
    let w = world();
    let p = project(&w, "App");
    let board = w.service.board(p).unwrap();
    let ids: Vec<_> = board.columns.iter().map(|c| c.id).collect();
    w.service.move_column(ids[2], 0).unwrap();
    assert_eq!(
        column_names(&w.service.board(p).unwrap()),
        ["Done", "To do", "In progress"]
    );
    w.service.move_column(ids[2], 99).unwrap();
    assert_eq!(
        column_names(&w.service.board(p).unwrap()),
        ["To do", "In progress", "Done"]
    );
    assert!(matches!(
        w.service.move_column(ColumnId::generate(), 0),
        Err(ApplicationError::NotFound { entity: "column" })
    ));
}

#[test]
fn moving_a_column_leaves_other_projects_alone() {
    let w = world();
    let (a, b) = (project(&w, "A"), project(&w, "B"));
    let board_a = w.service.board(a).unwrap();
    w.service.board(b).unwrap();
    w.service.move_column(board_a.columns[0].id, 2).unwrap();
    assert_eq!(
        column_names(&w.service.board(b).unwrap()),
        ["To do", "In progress", "Done"]
    );
}

#[test]
fn an_empty_column_can_be_deleted_but_one_with_tasks_cannot() {
    let w = world();
    let p = project(&w, "App");
    let board = w.service.board(p).unwrap();
    let (todo, doing) = (board.columns[0].id, board.columns[1].id);
    w.service.add_task(todo, &input("Keep me")).unwrap();

    assert_eq!(
        kanban_error(w.service.delete_column(todo)),
        KanbanError::ColumnNotEmpty
    );
    assert_eq!(w.service.board(p).unwrap().tasks.len(), 1);

    w.service.delete_column(doing).unwrap();
    assert_eq!(
        column_names(&w.service.board(p).unwrap()),
        ["To do", "Done"]
    );
}

#[test]
fn another_columns_tasks_do_not_block_a_delete() {
    let w = world();
    let p = project(&w, "App");
    let board = w.service.board(p).unwrap();
    w.service
        .add_task(board.columns[0].id, &input("A"))
        .unwrap();
    w.service.delete_column(board.columns[2].id).unwrap();
    assert_eq!(w.service.board(p).unwrap().columns.len(), 2);
}

#[test]
fn the_last_column_cannot_be_deleted() {
    let w = world();
    let p = project(&w, "App");
    let board = w.service.board(p).unwrap();
    w.service.delete_column(board.columns[0].id).unwrap();
    w.service.delete_column(board.columns[1].id).unwrap();
    assert_eq!(
        kanban_error(w.service.delete_column(board.columns[2].id)),
        KanbanError::LastColumn
    );
    // And the board is not re-seeded behind the person's back.
    assert_eq!(column_names(&w.service.board(p).unwrap()), ["Done"]);
}

#[test]
fn tasks_are_added_at_the_bottom_in_the_order_given() {
    let w = world();
    let p = project(&w, "App");
    let board = w.service.board(p).unwrap();
    let todo = board.columns[0].id;
    for title in ["one", "two", "three"] {
        w.service.add_task(todo, &input(title)).unwrap();
    }
    let board = w.service.board(p).unwrap();
    assert_eq!(titles(&board, todo), ["one", "two", "three"]);
}

#[test]
fn a_task_is_validated_and_stamped() {
    let w = world();
    let p = project(&w, "App");
    let todo = w.service.board(p).unwrap().columns[0].id;
    assert_eq!(
        kanban_error(w.service.add_task(todo, &input("  "))),
        KanbanError::EmptyTitle
    );
    let task = w.service.add_task(todo, &input("  Ship ")).unwrap();
    assert_eq!(task.title.as_str(), "Ship");
    assert_eq!((task.created_at, task.updated_at), (at(1_000), at(1_000)));
    assert!(matches!(
        w.service.add_task(ColumnId::generate(), &input("x")),
        Err(ApplicationError::NotFound { entity: "column" })
    ));
}

#[test]
fn a_task_can_name_a_repository_a_note_and_a_decision_of_its_project() {
    let w = world();
    let p = project(&w, "App");
    let todo = w.service.board(p).unwrap().columns[0].id;
    let repo = Repository::new_local(RepositoryName::new("moon").unwrap(), "", at(1));
    w.store.insert_repository(&repo).unwrap();
    let entry = JournalEntry::create(
        &EntryInput {
            title: "Note".to_owned(),
            ..EntryInput::default()
        },
        at(1),
    )
    .unwrap();
    w.store.insert_entry(&entry).unwrap();
    let adr = decision(&w, p);
    let linked = TaskInput {
        repository: Some(repo.id),
        journal_entry: Some(entry.id),
        decision: Some(adr),
        ..input("Linked")
    };
    let task = w.service.add_task(todo, &linked).unwrap();
    assert_eq!(task.to_input(), linked);
}

#[test]
fn a_decision_from_another_project_is_refused_on_create_and_update() {
    let w = world();
    let (a, b) = (project(&w, "A"), project(&w, "B"));
    let todo = w.service.board(a).unwrap().columns[0].id;
    let foreign = decision(&w, b);
    let with_foreign = TaskInput {
        decision: Some(foreign),
        ..input("x")
    };
    assert_eq!(
        kanban_error(w.service.add_task(todo, &with_foreign)),
        KanbanError::DecisionInOtherProject
    );
    let task = w.service.add_task(todo, &input("fine")).unwrap();
    assert_eq!(
        kanban_error(w.service.update_task(task.id, &with_foreign)),
        KanbanError::DecisionInOtherProject
    );
    assert_eq!(w.service.board(a).unwrap().tasks[0].decision, None);
}

#[test]
fn a_missing_decision_is_not_found() {
    let w = world();
    let p = project(&w, "A");
    let todo = w.service.board(p).unwrap().columns[0].id;
    let ghost = TaskInput {
        decision: Some(DecisionId::generate()),
        ..input("x")
    };
    assert!(matches!(
        w.service.add_task(todo, &ghost),
        Err(ApplicationError::NotFound { entity: "decision" })
    ));
}

#[test]
fn a_missing_repository_or_note_is_refused_by_the_store() {
    let w = world();
    let p = project(&w, "A");
    let todo = w.service.board(p).unwrap().columns[0].id;
    let ghost_repo = TaskInput {
        repository: Some(devledger_domain::repositories::RepositoryId::generate()),
        ..input("x")
    };
    assert!(w.service.add_task(todo, &ghost_repo).is_err());
    let ghost_entry = TaskInput {
        journal_entry: Some(JournalEntryId::generate()),
        ..input("x")
    };
    assert!(w.service.add_task(todo, &ghost_entry).is_err());
    assert!(w.service.board(p).unwrap().tasks.is_empty());
}

#[test]
fn updating_changes_content_but_not_place_or_column() {
    let w = world();
    let p = project(&w, "App");
    let todo = w.service.board(p).unwrap().columns[0].id;
    let first = w.service.add_task(todo, &input("one")).unwrap();
    w.service.add_task(todo, &input("two")).unwrap();
    w.clock.set(9_000);
    let mut changed = first.to_input();
    changed.title = "ONE".to_owned();
    changed.description = "details".to_owned();
    let updated = w.service.update_task(first.id, &changed).unwrap();
    assert_eq!(updated.updated_at, at(9_000));
    assert_eq!(updated.created_at, at(1_000));
    let board = w.service.board(p).unwrap();
    assert_eq!(titles(&board, todo), ["ONE", "two"]);
    assert_eq!(board.tasks[0].description, "details");
}

#[test]
fn updating_to_the_same_content_writes_nothing() {
    let inner = Arc::new(InMemoryStore::default());
    let project = Project::new(ProjectName::new("App").unwrap(), "", at(1));
    inner.insert_project(&project).unwrap();
    let counting = Arc::new(CountingStore {
        inner,
        writes: AtomicUsize::new(0),
    });
    let service = KanbanService::new(counting.clone(), Arc::new(ManualClock::at(1)));
    let todo = service.board(project.id).unwrap().columns[0].id;
    let task = service.add_task(todo, &input("A")).unwrap();
    let writes = || counting.writes.load(Ordering::SeqCst);

    service.update_task(task.id, &task.to_input()).unwrap();
    assert_eq!(writes(), 0, "same task content, no write");
    service.rename_column(todo, " To do ").unwrap();
    assert_eq!(writes(), 0, "same column name, no write");

    let mut changed = task.to_input();
    changed.title = "B".to_owned();
    service.update_task(task.id, &changed).unwrap();
    assert_eq!(writes(), 1);
    service.rename_column(todo, "Backlog").unwrap();
    assert_eq!(writes(), 2);

    service.color_column(todo, None).unwrap();
    assert_eq!(writes(), 2, "already plain, no write");
    service
        .color_column(todo, Some(ColumnColor::Green))
        .unwrap();
    assert_eq!(writes(), 3);
    service
        .color_column(todo, Some(ColumnColor::Green))
        .unwrap();
    assert_eq!(writes(), 3, "same colour, no write");
    service.color_column(todo, None).unwrap();
    assert_eq!(writes(), 4);
}

#[test]
fn a_task_moves_to_a_chosen_place_in_another_column() {
    let w = world();
    let p = project(&w, "App");
    let board = w.service.board(p).unwrap();
    let (todo, doing) = (board.columns[0].id, board.columns[1].id);
    let a = w.service.add_task(todo, &input("a")).unwrap();
    w.service.add_task(todo, &input("b")).unwrap();
    for title in ["x", "y"] {
        w.service.add_task(doing, &input(title)).unwrap();
    }

    w.service.move_task(a.id, doing, 1).unwrap();
    let board = w.service.board(p).unwrap();
    assert_eq!(titles(&board, todo), ["b"]);
    assert_eq!(titles(&board, doing), ["x", "a", "y"]);
    assert_eq!(
        board.tasks_in(doing).nth(1).unwrap().column,
        doing,
        "the task knows its new column"
    );
}

#[test]
fn a_task_moves_within_its_column_and_an_index_past_the_end_means_last() {
    let w = world();
    let p = project(&w, "App");
    let todo = w.service.board(p).unwrap().columns[0].id;
    let ids: Vec<TaskId> = ["a", "b", "c"]
        .iter()
        .map(|t| w.service.add_task(todo, &input(t)).unwrap().id)
        .collect();
    w.service.move_task(ids[2], todo, 0).unwrap();
    assert_eq!(titles(&w.service.board(p).unwrap(), todo), ["c", "a", "b"]);
    w.service.move_task(ids[2], todo, 99).unwrap();
    assert_eq!(titles(&w.service.board(p).unwrap(), todo), ["a", "b", "c"]);
    w.service.move_task(ids[0], todo, 1).unwrap();
    assert_eq!(titles(&w.service.board(p).unwrap(), todo), ["b", "a", "c"]);
}

#[test]
fn moving_changes_neither_content_nor_changed_time() {
    let w = world();
    let p = project(&w, "App");
    let board = w.service.board(p).unwrap();
    let task = w
        .service
        .add_task(board.columns[0].id, &input("a"))
        .unwrap();
    w.clock.set(9_000);
    w.service
        .move_task(task.id, board.columns[2].id, 0)
        .unwrap();
    let moved = &w.service.board(p).unwrap().tasks[0];
    assert_eq!(moved.updated_at, at(1_000));
    assert_eq!(moved.title, task.title);
}

#[test]
fn a_task_cannot_move_to_another_projects_column() {
    let w = world();
    let (a, b) = (project(&w, "A"), project(&w, "B"));
    let board_a = w.service.board(a).unwrap();
    let board_b = w.service.board(b).unwrap();
    let task = w
        .service
        .add_task(board_a.columns[0].id, &input("x"))
        .unwrap();
    assert_eq!(
        kanban_error(w.service.move_task(task.id, board_b.columns[0].id, 0)),
        KanbanError::ColumnInOtherProject
    );
    assert_eq!(
        w.service.board(a).unwrap().tasks[0].column,
        board_a.columns[0].id
    );
    assert!(matches!(
        w.service.move_task(task.id, ColumnId::generate(), 0),
        Err(ApplicationError::NotFound { entity: "column" })
    ));
    assert!(matches!(
        w.service
            .move_task(TaskId::generate(), board_a.columns[0].id, 0),
        Err(ApplicationError::NotFound { entity: "task" })
    ));
}

#[test]
fn deleting_a_task_removes_only_that_task() {
    let w = world();
    let p = project(&w, "App");
    let todo = w.service.board(p).unwrap().columns[0].id;
    let a = w.service.add_task(todo, &input("a")).unwrap();
    w.service.add_task(todo, &input("b")).unwrap();
    w.service.delete_task(a.id).unwrap();
    assert_eq!(titles(&w.service.board(p).unwrap(), todo), ["b"]);
    assert!(w.service.delete_task(a.id).is_err());
}

#[test]
fn deleting_what_a_task_names_keeps_the_task() {
    let w = world();
    let p = project(&w, "App");
    let todo = w.service.board(p).unwrap().columns[0].id;
    let repo = Repository::new_local(RepositoryName::new("moon").unwrap(), "", at(1));
    w.store.insert_repository(&repo).unwrap();
    let adr = decision(&w, p);
    let task = w
        .service
        .add_task(
            todo,
            &TaskInput {
                repository: Some(repo.id),
                decision: Some(adr),
                ..input("Keep")
            },
        )
        .unwrap();
    w.store.delete_repository(repo.id).unwrap();
    w.store.delete_decision(adr).unwrap();
    let kept = w.store.get_task(task.id).unwrap().unwrap();
    assert_eq!((kept.repository, kept.decision), (None, None));
}

#[test]
fn a_board_read_lists_tasks_column_by_column() {
    let w = world();
    let p = project(&w, "App");
    let board = w.service.board(p).unwrap();
    let (todo, doing) = (board.columns[0].id, board.columns[1].id);
    w.service.add_task(doing, &input("d1")).unwrap();
    w.service.add_task(todo, &input("t1")).unwrap();
    w.service.add_task(doing, &input("d2")).unwrap();
    w.service.add_task(todo, &input("t2")).unwrap();
    let all: Vec<_> = w
        .service
        .board(p)
        .unwrap()
        .tasks
        .iter()
        .map(|t| t.title.to_string())
        .collect();
    assert_eq!(all, ["t1", "t2", "d1", "d2"]);
}

/// Counts the writes that change a stored column or task, to prove that an
/// unchanged save writes nothing (a fake alone would hide it).
struct CountingStore {
    inner: Arc<InMemoryStore>,
    writes: AtomicUsize,
}

impl KanbanStore for CountingStore {
    fn seed_columns(&self, project: ProjectId, columns: &[Column]) -> StoreResult<bool> {
        self.inner.seed_columns(project, columns)
    }
    fn list_columns(&self, project: ProjectId) -> StoreResult<Vec<Column>> {
        self.inner.list_columns(project)
    }
    fn get_column(&self, id: ColumnId) -> StoreResult<Option<Column>> {
        self.inner.get_column(id)
    }
    fn insert_column(&self, column: &Column) -> StoreResult<()> {
        self.inner.insert_column(column)
    }
    fn update_column(&self, column: &Column) -> StoreResult<()> {
        self.writes.fetch_add(1, Ordering::SeqCst);
        self.inner.update_column(column)
    }
    fn move_column(&self, id: ColumnId, index: usize) -> StoreResult<()> {
        self.inner.move_column(id, index)
    }
    fn delete_column(&self, id: ColumnId) -> StoreResult<()> {
        self.inner.delete_column(id)
    }
    fn list_tasks(&self, project: ProjectId) -> StoreResult<Vec<Task>> {
        self.inner.list_tasks(project)
    }
    fn get_task(&self, id: TaskId) -> StoreResult<Option<Task>> {
        self.inner.get_task(id)
    }
    fn insert_task(&self, task: &Task) -> StoreResult<()> {
        self.inner.insert_task(task)
    }
    fn update_task(&self, task: &Task) -> StoreResult<()> {
        self.writes.fetch_add(1, Ordering::SeqCst);
        self.inner.update_task(task)
    }
    fn move_task(&self, id: TaskId, column: ColumnId, index: usize) -> StoreResult<()> {
        self.inner.move_task(id, column, index)
    }
    fn delete_task(&self, id: TaskId) -> StoreResult<()> {
        self.inner.delete_task(id)
    }
    fn decision_project(&self, decision: DecisionId) -> StoreResult<Option<ProjectId>> {
        self.inner.decision_project(decision)
    }
}

#[test]
fn a_single_task_can_be_read_back_or_is_absent() {
    let w = world();
    let apollo = project(&w, "Apollo");
    let board = w.service.board(apollo).unwrap();
    let task = w
        .service
        .add_task(board.columns[0].id, &input("Ship"))
        .unwrap();
    assert_eq!(w.service.get_task(task.id).unwrap(), Some(task));
    assert_eq!(w.service.get_task(TaskId::generate()).unwrap(), None);
}
