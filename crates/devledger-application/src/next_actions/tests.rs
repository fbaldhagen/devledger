use std::sync::Arc;

use devledger_domain::common::Timestamp;
use devledger_domain::decisions::{Decision, DecisionId, DecisionInput, DecisionNumber};
use devledger_domain::journal::{EntryInput, JournalEntry, JournalEntryId};
use devledger_domain::kanban::{Column, Task, TaskId, TaskInput};
use devledger_domain::next_actions::{ActionStatus, NextActionError, NextActionInput};
use devledger_domain::projects::{Project, ProjectId, ProjectName};
use devledger_domain::repositories::{Repository, RepositoryName};

use super::*;
use crate::error::ApplicationError;
use crate::ports::{
    ActionScope, DecisionStore, JournalStore, KanbanStore, ProjectStore, RepositoryStore,
};
use crate::testing::{InMemoryStore, ManualClock};

struct World {
    service: NextActionService,
    store: Arc<InMemoryStore>,
    clock: Arc<ManualClock>,
}

fn world() -> World {
    let store = Arc::new(InMemoryStore::default());
    let clock = Arc::new(ManualClock::at(1_000));
    World {
        service: NextActionService::new(store.clone(), clock.clone()),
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

fn entry(w: &World) -> JournalEntryId {
    let entry = JournalEntry::create(
        &EntryInput {
            title: "Note".to_owned(),
            ..EntryInput::default()
        },
        at(1),
    )
    .unwrap();
    w.store.insert_entry(&entry).unwrap();
    entry.id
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

/// A task on `project`'s board (the board's first column is made on demand).
fn task(w: &World, project: ProjectId) -> TaskId {
    let column = Column::create(project, "To do", at(1)).unwrap();
    w.store
        .seed_columns(project, std::slice::from_ref(&column))
        .unwrap();
    let task = Task::create(
        column.id,
        &TaskInput {
            title: "Ship it".to_owned(),
            ..TaskInput::default()
        },
        at(1),
    )
    .unwrap();
    w.store.insert_task(&task).unwrap();
    task.id
}

fn input(title: &str) -> NextActionInput {
    NextActionInput {
        title: title.to_owned(),
        ..NextActionInput::default()
    }
}

#[test]
fn creating_stamps_the_time_and_stores_the_action() {
    let w = world();
    let action = w.service.create(&input("  Write tests ")).unwrap();
    assert_eq!(action.title.as_str(), "Write tests");
    assert_eq!(action.created_at, at(1_000));
    assert_eq!(w.service.get(action.id).unwrap(), Some(action));
}

#[test]
fn a_rule_breaking_input_stores_nothing() {
    let w = world();
    let error = w.service.create(&input("  ")).unwrap_err();
    assert!(matches!(
        error,
        ApplicationError::NextAction(NextActionError::EmptyTitle)
    ));
    assert!(w.service.list(ActionScope::All).unwrap().is_empty());
}

#[test]
fn naming_something_that_does_not_exist_is_refused() {
    let w = world();
    let mut bad = input("A");
    bad.project = Some(ProjectId::generate());
    assert!(matches!(
        w.service.create(&bad),
        Err(ApplicationError::Conflict { .. })
    ));
    let mut bad = input("A");
    bad.journal_entry = Some(JournalEntryId::generate());
    assert!(matches!(
        w.service.create(&bad),
        Err(ApplicationError::Conflict { .. })
    ));
    let mut bad = input("A");
    bad.decision = Some(DecisionId::generate());
    assert!(matches!(
        w.service.create(&bad),
        Err(ApplicationError::NotFound { entity: "decision" })
    ));
}

#[test]
fn a_decision_fills_in_a_missing_project() {
    let w = world();
    let apollo = project(&w, "Apollo");
    let mut linked = input("Follow up");
    linked.decision = Some(decision(&w, apollo));
    let action = w.service.create(&linked).unwrap();
    assert_eq!(action.project, Some(apollo));
}

#[test]
fn a_decision_and_a_different_project_are_refused_on_create() {
    let w = world();
    let (apollo, gemini) = (project(&w, "Apollo"), project(&w, "Gemini"));
    let mut mixed = input("Follow up");
    mixed.decision = Some(decision(&w, apollo));
    mixed.project = Some(gemini);
    assert!(matches!(
        w.service.create(&mixed),
        Err(ApplicationError::NextAction(
            NextActionError::DecisionInOtherProject
        ))
    ));
    assert!(w.service.list(ActionScope::All).unwrap().is_empty());
}

#[test]
fn a_decision_and_a_different_project_are_refused_on_update() {
    // Only the update path can refuse this: the action was valid when made.
    let w = world();
    let (apollo, gemini) = (project(&w, "Apollo"), project(&w, "Gemini"));
    let mut linked = input("Follow up");
    linked.decision = Some(decision(&w, apollo));
    let action = w.service.create(&linked).unwrap();

    let mut moved = action.to_input();
    moved.project = Some(gemini);
    assert!(matches!(
        w.service.update(action.id, &moved),
        Err(ApplicationError::NextAction(
            NextActionError::DecisionInOtherProject
        ))
    ));
    assert_eq!(
        w.service.get(action.id).unwrap().unwrap().project,
        Some(apollo)
    );
}

#[test]
fn a_journal_entry_in_another_project_is_allowed() {
    let w = world();
    let apollo = project(&w, "Apollo");
    let mut linked = input("From a note");
    linked.journal_entry = Some(entry(&w));
    linked.project = Some(apollo);
    assert!(w.service.create(&linked).is_ok());
}

#[test]
fn updating_keeps_creation_time_and_moves_changed_time_only_on_change() {
    let w = world();
    let action = w.service.create(&input("A")).unwrap();

    w.clock.set(2_000);
    let same = w.service.update(action.id, &action.to_input()).unwrap();
    assert_eq!(same.updated_at, at(1_000));

    w.clock.set(3_000);
    let mut changed = action.to_input();
    changed.description = "More detail".to_owned();
    let saved = w.service.update(action.id, &changed).unwrap();
    assert_eq!((saved.created_at, saved.updated_at), (at(1_000), at(3_000)));
    assert_eq!(w.service.get(action.id).unwrap(), Some(saved));
}

#[test]
fn updating_a_missing_action_is_not_found() {
    let w = world();
    let error = w
        .service
        .update(
            devledger_domain::next_actions::NextActionId::generate(),
            &input("A"),
        )
        .unwrap_err();
    assert!(matches!(
        error,
        ApplicationError::NotFound {
            entity: "next action"
        }
    ));
}

#[test]
fn setting_the_status_completes_and_reopens_without_touching_the_rest() {
    let w = world();
    let apollo = project(&w, "Apollo");
    let mut full = input("A");
    full.description = "Details".to_owned();
    full.project = Some(apollo);
    let action = w.service.create(&full).unwrap();

    w.clock.set(5_000);
    let done = w.service.set_status(action.id, ActionStatus::Done).unwrap();
    assert_eq!(done.completed_at, Some(at(5_000)));
    assert_eq!(done.description, "Details");
    assert_eq!(done.project, Some(apollo));

    w.clock.set(6_000);
    let again = w.service.set_status(action.id, ActionStatus::Done).unwrap();
    assert_eq!(again.completed_at, Some(at(5_000)), "not re-stamped");
    assert_eq!(again.updated_at, at(5_000));

    let open = w.service.set_status(action.id, ActionStatus::Open).unwrap();
    assert_eq!(open.completed_at, None);
}

#[test]
fn the_list_puts_open_actions_first_oldest_first_then_done_newest_first() {
    let w = world();
    let mut ids = Vec::new();
    for (created, title) in [
        (100, "first"),
        (200, "second"),
        (300, "third"),
        (400, "fourth"),
    ] {
        w.clock.set(created);
        ids.push(w.service.create(&input(title)).unwrap().id);
    }
    w.clock.set(1_000);
    w.service.set_status(ids[0], ActionStatus::Done).unwrap();
    w.clock.set(2_000);
    w.service.set_status(ids[2], ActionStatus::Done).unwrap();
    // Editing an open action must not reshuffle the checklist.
    w.clock.set(3_000);
    let mut edit = w.service.get(ids[1]).unwrap().unwrap().to_input();
    edit.description = "touched".to_owned();
    w.service.update(ids[1], &edit).unwrap();

    let titles: Vec<String> = w
        .service
        .list(ActionScope::All)
        .unwrap()
        .iter()
        .map(|a| a.title.to_string())
        .collect();
    assert_eq!(titles, ["second", "fourth", "third", "first"]);
}

#[test]
fn listing_by_scope_returns_only_that_scopes_actions() {
    let w = world();
    let (apollo, gemini) = (project(&w, "Apollo"), project(&w, "Gemini"));
    let note = entry(&w);
    let adr = decision(&w, apollo);
    let make = |title: &str, project: Option<ProjectId>, note, adr| {
        let mut i = input(title);
        i.project = project;
        i.journal_entry = note;
        i.decision = adr;
        w.service.create(&i).unwrap();
    };
    make("a", Some(apollo), None, None);
    make("b", Some(gemini), None, None);
    make("c", None, Some(note), None);
    make("d", None, None, Some(adr));

    let titles = |scope| -> Vec<String> {
        w.service
            .list(scope)
            .unwrap()
            .iter()
            .map(|a| a.title.to_string())
            .collect()
    };
    assert_eq!(titles(ActionScope::All).len(), 4);
    assert_eq!(titles(ActionScope::Project(apollo)), ["a", "d"]);
    assert_eq!(titles(ActionScope::Project(gemini)), ["b"]);
    assert_eq!(titles(ActionScope::JournalEntry(note)), ["c"]);
    assert_eq!(titles(ActionScope::Decision(adr)), ["d"]);
}

#[test]
fn deleting_an_entry_or_decision_keeps_the_action_and_drops_the_link() {
    let w = world();
    let apollo = project(&w, "Apollo");
    let (note, adr) = (entry(&w), decision(&w, apollo));
    let mut linked = input("Keep me");
    linked.journal_entry = Some(note);
    linked.decision = Some(adr);
    let action = w.service.create(&linked).unwrap();

    w.store.delete_entry(note).unwrap();
    w.store.delete_decision(adr).unwrap();
    let kept = w.service.get(action.id).unwrap().unwrap();
    assert_eq!((kept.journal_entry, kept.decision), (None, None));
    assert_eq!(kept.project, Some(apollo));
}

#[test]
fn deleting_a_repository_keeps_the_action() {
    let w = world();
    let repo = Repository::new_local(RepositoryName::new("moon").unwrap(), "", at(1));
    w.store.insert_repository(&repo).unwrap();
    let mut linked = input("Keep me");
    linked.repository = Some(repo.id);
    let action = w.service.create(&linked).unwrap();
    w.store.delete_repository(repo.id).unwrap();
    assert_eq!(w.service.get(action.id).unwrap().unwrap().repository, None);
}

#[test]
fn deleting_removes_the_action_and_a_second_delete_is_not_found() {
    let w = world();
    let action = w.service.create(&input("A")).unwrap();
    w.service.delete(action.id).unwrap();
    assert_eq!(w.service.get(action.id).unwrap(), None);
    assert!(matches!(
        w.service.delete(action.id),
        Err(ApplicationError::NotFound { .. })
    ));
}

/// Delegates to the in-memory store and counts writes.
struct CountingStore {
    inner: Arc<InMemoryStore>,
    updates: std::sync::atomic::AtomicUsize,
}

impl crate::ports::NextActionStore for CountingStore {
    fn insert_action(
        &self,
        a: &devledger_domain::next_actions::NextAction,
    ) -> crate::ports::StoreResult<()> {
        self.inner.insert_action(a)
    }
    fn update_action(
        &self,
        a: &devledger_domain::next_actions::NextAction,
    ) -> crate::ports::StoreResult<()> {
        self.updates
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        self.inner.update_action(a)
    }
    fn delete_action(
        &self,
        id: devledger_domain::next_actions::NextActionId,
    ) -> crate::ports::StoreResult<()> {
        self.inner.delete_action(id)
    }
    fn get_action(
        &self,
        id: devledger_domain::next_actions::NextActionId,
    ) -> crate::ports::StoreResult<Option<devledger_domain::next_actions::NextAction>> {
        self.inner.get_action(id)
    }
    fn list_actions(
        &self,
        scope: ActionScope,
    ) -> crate::ports::StoreResult<Vec<devledger_domain::next_actions::NextAction>> {
        self.inner.list_actions(scope)
    }
    fn decision_project(&self, d: DecisionId) -> crate::ports::StoreResult<Option<ProjectId>> {
        crate::ports::NextActionStore::decision_project(&*self.inner, d)
    }
    fn task_project(&self, t: TaskId) -> crate::ports::StoreResult<Option<ProjectId>> {
        self.inner.task_project(t)
    }
}

#[test]
fn saving_an_unchanged_action_writes_nothing() {
    let inner = Arc::new(InMemoryStore::default());
    let counting = Arc::new(CountingStore {
        inner,
        updates: std::sync::atomic::AtomicUsize::new(0),
    });
    let service = NextActionService::new(counting.clone(), Arc::new(ManualClock::at(1)));
    let action = service.create(&input("A")).unwrap();
    let writes = || counting.updates.load(std::sync::atomic::Ordering::SeqCst);

    service.update(action.id, &action.to_input()).unwrap();
    assert_eq!(writes(), 0, "same content, no write");

    let mut changed = action.to_input();
    changed.title = "B".to_owned();
    service.update(action.id, &changed).unwrap();
    assert_eq!(writes(), 1);

    service.set_status(action.id, ActionStatus::Done).unwrap();
    service.set_status(action.id, ActionStatus::Done).unwrap();
    assert_eq!(writes(), 2, "marking done twice writes once");
}

#[test]
fn a_task_fills_in_a_missing_project() {
    let w = world();
    let apollo = project(&w, "Apollo");
    let mut linked = input("Do the thing");
    linked.task = Some(task(&w, apollo));
    let action = w.service.create(&linked).unwrap();
    assert_eq!(action.project, Some(apollo));
    assert_eq!(action.task, linked.task);
}

#[test]
fn a_task_and_a_different_project_are_refused_on_create_and_update() {
    let w = world();
    let (apollo, gemini) = (project(&w, "Apollo"), project(&w, "Gemini"));
    let on_apollo = task(&w, apollo);

    let mut mixed = input("Do the thing");
    mixed.task = Some(on_apollo);
    mixed.project = Some(gemini);
    assert!(matches!(
        w.service.create(&mixed),
        Err(ApplicationError::NextAction(
            NextActionError::TaskInOtherProject
        ))
    ));
    assert!(w.service.list(ActionScope::All).unwrap().is_empty());

    // The update path: the action was valid when made.
    let mut linked = input("Do the thing");
    linked.task = Some(on_apollo);
    let action = w.service.create(&linked).unwrap();
    let mut moved = action.to_input();
    moved.project = Some(gemini);
    assert!(matches!(
        w.service.update(action.id, &moved),
        Err(ApplicationError::NextAction(
            NextActionError::TaskInOtherProject
        ))
    ));
    assert_eq!(
        w.service.get(action.id).unwrap().unwrap().project,
        Some(apollo)
    );
}

#[test]
fn a_task_that_does_not_exist_is_refused() {
    let w = world();
    let mut bad = input("A");
    bad.task = Some(TaskId::generate());
    assert!(matches!(
        w.service.create(&bad),
        Err(ApplicationError::NotFound { entity: "task" })
    ));
}

#[test]
fn a_decision_and_a_task_must_agree_on_the_project() {
    let w = world();
    let (apollo, gemini) = (project(&w, "Apollo"), project(&w, "Gemini"));
    let mut mixed = input("A");
    mixed.decision = Some(decision(&w, apollo));
    mixed.task = Some(task(&w, gemini));
    assert!(matches!(
        w.service.create(&mixed),
        Err(ApplicationError::NextAction(
            NextActionError::TaskInOtherProject
        ))
    ));
}

#[test]
fn listing_by_task_returns_only_its_actions() {
    let w = world();
    let apollo = project(&w, "Apollo");
    let on_task = task(&w, apollo);
    let mut linked = input("Linked");
    linked.task = Some(on_task);
    w.service.create(&linked).unwrap();
    w.service.create(&input("Loose")).unwrap();
    let titles: Vec<String> = w
        .service
        .list(ActionScope::Task(on_task))
        .unwrap()
        .iter()
        .map(|a| a.title.to_string())
        .collect();
    assert_eq!(titles, ["Linked"]);
}

#[test]
fn deleting_the_task_keeps_the_action_and_drops_the_link() {
    use crate::kanban::KanbanService;
    let w = world();
    let apollo = project(&w, "Apollo");
    let on_task = task(&w, apollo);
    let mut linked = input("Keep me");
    linked.task = Some(on_task);
    let action = w.service.create(&linked).unwrap();

    let kanban = KanbanService::new(w.store.clone(), w.clock.clone());
    kanban.delete_task(on_task).unwrap();

    let kept = w.service.get(action.id).unwrap().unwrap();
    assert_eq!(kept.task, None);
    assert_eq!(kept.project, Some(apollo), "only the link goes");
}

#[test]
fn changing_only_the_task_counts_as_a_change() {
    // A save that differs only in the task link must reach the store.
    let w = world();
    let apollo = project(&w, "Apollo");
    let action = w.service.create(&input("A")).unwrap();
    let mut changed = action.to_input();
    changed.project = Some(apollo);
    changed.task = Some(task(&w, apollo));
    let saved = w.service.update(action.id, &changed).unwrap();
    assert_eq!(saved.task, changed.task);
    assert_eq!(
        w.service.get(action.id).unwrap().unwrap().task,
        changed.task
    );
}
