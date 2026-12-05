use std::sync::Arc;

use devledger_domain::common::Timestamp;
use devledger_domain::decisions::{
    Decision, DecisionError, DecisionInput, DecisionNumber, DecisionStatus, TextField,
};
use devledger_domain::journal::{EntryInput, JournalEntry};
use devledger_domain::projects::{Project, ProjectId, ProjectName};
use devledger_domain::repositories::{Repository, RepositoryName};

use super::*;
use crate::error::ApplicationError;
use crate::ports::{Clock, DecisionStore, JournalStore, ProjectStore, RepositoryStore};
use crate::testing::{InMemoryStore, ManualClock};

struct World {
    service: DecisionService,
    store: Arc<InMemoryStore>,
    clock: Arc<ManualClock>,
}

fn world() -> World {
    let store = Arc::new(InMemoryStore::default());
    let clock = Arc::new(ManualClock::at(1_000));
    World {
        service: DecisionService::new(store.clone(), clock.clone()),
        store,
        clock,
    }
}

fn project(w: &World, name: &str) -> ProjectId {
    let project = Project::new(
        ProjectName::new(name).unwrap(),
        "",
        Timestamp::from_unix_millis(1),
    );
    w.store.insert_project(&project).unwrap();
    project.id
}

fn input(project: ProjectId, title: &str) -> DecisionInput {
    DecisionInput {
        title: title.to_owned(),
        decision: "Do it.".to_owned(),
        project: Some(project),
        ..DecisionInput::default()
    }
}

#[test]
fn creating_stamps_the_time_and_numbers_from_one_per_project() {
    let w = world();
    let (apollo, gemini) = (project(&w, "Apollo"), project(&w, "Gemini"));

    let a1 = w.service.create(&input(apollo, "  First ")).unwrap();
    let a2 = w.service.create(&input(apollo, "Second")).unwrap();
    let g1 = w.service.create(&input(gemini, "Other project")).unwrap();

    assert_eq!(a1.title.as_str(), "First");
    assert_eq!(a1.created_at, Timestamp::from_unix_millis(1_000));
    assert_eq!(
        (a1.number.get(), a2.number.get(), g1.number.get()),
        (1, 2, 1),
        "numbers run per project"
    );
    assert_eq!(w.service.get(a2.id).unwrap(), Some(a2));
}

#[test]
fn a_number_is_never_reused_after_a_delete() {
    let w = world();
    let apollo = project(&w, "Apollo");
    let first = w.service.create(&input(apollo, "One")).unwrap();
    let second = w.service.create(&input(apollo, "Two")).unwrap();

    w.service.delete(second.id).unwrap();
    let third = w.service.create(&input(apollo, "Three")).unwrap();
    assert_eq!(third.number.get(), 3, "2 was used, so it stays used");

    w.service.delete(first.id).unwrap();
    w.service.delete(third.id).unwrap();
    let fourth = w.service.create(&input(apollo, "Four")).unwrap();
    assert_eq!(fourth.number.get(), 4);
}

#[test]
fn a_rule_breaking_decision_stores_nothing_and_burns_no_number() {
    let w = world();
    let apollo = project(&w, "Apollo");

    let error = w.service.create(&input(apollo, "   ")).unwrap_err();
    assert!(matches!(
        error,
        ApplicationError::Decision(DecisionError::EmptyTitle)
    ));
    assert!(w.service.list().unwrap().is_empty());

    let ok = w.service.create(&input(apollo, "Fine")).unwrap();
    assert_eq!(ok.number, DecisionNumber::FIRST);
}

#[test]
fn a_missing_project_is_reported_as_such() {
    let w = world();
    let mut orphan = input(ProjectId::generate(), "Orphan");
    orphan.project = None;
    assert!(matches!(
        w.service.create(&orphan),
        Err(ApplicationError::Decision(DecisionError::MissingProject))
    ));
}

#[test]
fn a_project_that_does_not_exist_is_a_conflict() {
    let w = world();
    let error = w
        .service
        .create(&input(ProjectId::generate(), "Nowhere"))
        .unwrap_err();
    assert!(
        matches!(error, ApplicationError::Conflict { .. }),
        "{error:?}"
    );
    assert!(w.service.list().unwrap().is_empty());
}

#[test]
fn updating_keeps_number_and_project_and_moves_time_only_on_change() {
    let w = world();
    let apollo = project(&w, "Apollo");
    let created = w.service.create(&input(apollo, "Title")).unwrap();

    w.clock.set(5_000);
    let same = w.service.update(created.id, &created.to_input()).unwrap();
    assert_eq!(same.updated_at, created.updated_at, "nothing changed");
    assert_eq!(
        w.service.get(created.id).unwrap().unwrap().updated_at,
        created.updated_at
    );

    let mut edited = created.to_input();
    edited.status = DecisionStatus::Accepted;
    edited.set_text(TextField::Rationale, "Because.".to_owned());
    let changed = w.service.update(created.id, &edited).unwrap();
    assert_eq!(changed.updated_at, Timestamp::from_unix_millis(5_000));
    assert_eq!(changed.number, created.number);
    assert_eq!(changed.created_at, created.created_at);
    assert_eq!(w.service.get(created.id).unwrap(), Some(changed));
}

#[test]
fn updating_an_unknown_decision_is_not_found_and_a_bad_edit_changes_nothing() {
    let w = world();
    let apollo = project(&w, "Apollo");
    let created = w.service.create(&input(apollo, "Title")).unwrap();

    let missing = Decision::create(
        &input(apollo, "Ghost"),
        DecisionNumber::FIRST,
        w.clock.now(),
    )
    .unwrap();
    assert!(matches!(
        w.service.update(missing.id, &missing.to_input()),
        Err(ApplicationError::NotFound { .. })
    ));

    let mut bad = created.to_input();
    bad.title = String::new();
    assert!(w.service.update(created.id, &bad).is_err());
    assert_eq!(w.service.get(created.id).unwrap(), Some(created));
}

#[test]
fn the_project_cannot_be_changed_by_an_update() {
    let w = world();
    let (apollo, gemini) = (project(&w, "Apollo"), project(&w, "Gemini"));
    let created = w.service.create(&input(apollo, "Title")).unwrap();
    let mut moved = created.to_input();
    moved.project = Some(gemini);
    assert!(matches!(
        w.service.update(created.id, &moved),
        Err(ApplicationError::Decision(
            DecisionError::ProjectCannotChange
        ))
    ));
}

#[test]
fn a_replacement_must_exist_share_the_project_and_not_loop_back() {
    let w = world();
    let (apollo, gemini) = (project(&w, "Apollo"), project(&w, "Gemini"));
    let old = w.service.create(&input(apollo, "Old")).unwrap();
    let new = w.service.create(&input(apollo, "New")).unwrap();
    let foreign = w.service.create(&input(gemini, "Foreign")).unwrap();

    let supersede = |by| {
        let mut edited = old.to_input();
        edited.status = DecisionStatus::Superseded;
        edited.superseded_by = Some(by);
        edited
    };

    // Same project: fine.
    let replaced = w.service.update(old.id, &supersede(new.id)).unwrap();
    assert_eq!(replaced.superseded_by, Some(new.id));

    // Another project's decision: refused.
    assert!(matches!(
        w.service.update(old.id, &supersede(foreign.id)),
        Err(ApplicationError::Conflict { .. })
    ));

    // One that does not exist: refused.
    let ghost = Decision::create(
        &input(apollo, "Ghost"),
        DecisionNumber::FIRST,
        w.clock.now(),
    )
    .unwrap();
    assert!(matches!(
        w.service.update(old.id, &supersede(ghost.id)),
        Err(ApplicationError::NotFound { .. })
    ));

    // `new` replaced by `old` would close a circle (old -> new -> old).
    let mut back = new.to_input();
    back.status = DecisionStatus::Superseded;
    back.superseded_by = Some(old.id);
    let error = w.service.update(new.id, &back).unwrap_err();
    assert!(
        matches!(&error, ApplicationError::Conflict { reason } if reason.contains("circle")),
        "{error:?}"
    );

    // A longer circle is found too: old -> new -> third -> old.
    let third = w.service.create(&input(apollo, "Third")).unwrap();
    let mut chain = new.to_input();
    chain.status = DecisionStatus::Superseded;
    chain.superseded_by = Some(third.id);
    w.service.update(new.id, &chain).unwrap();
    let mut close = third.to_input();
    close.status = DecisionStatus::Superseded;
    close.superseded_by = Some(old.id);
    assert!(matches!(
        w.service.update(third.id, &close),
        Err(ApplicationError::Conflict { .. })
    ));
}

#[test]
fn deleting_a_replacement_keeps_the_old_status_and_drops_the_link() {
    let w = world();
    let apollo = project(&w, "Apollo");
    let old = w.service.create(&input(apollo, "Old")).unwrap();
    let new = w.service.create(&input(apollo, "New")).unwrap();
    let mut edited = old.to_input();
    edited.status = DecisionStatus::Superseded;
    edited.superseded_by = Some(new.id);
    w.service.update(old.id, &edited).unwrap();

    w.service.delete(new.id).unwrap();

    let old = w.service.get(old.id).unwrap().unwrap();
    assert_eq!(old.status, DecisionStatus::Superseded);
    assert_eq!(old.superseded_by, None);
}

#[test]
fn links_to_the_repository_and_journal_entries_must_exist_and_survive_their_deletion() {
    let w = world();
    let apollo = project(&w, "Apollo");
    let repository = Repository::new_local(
        RepositoryName::new("moon").unwrap(),
        "",
        Timestamp::from_unix_millis(1),
    );
    w.store.insert_repository(&repository).unwrap();
    let entry = JournalEntry::create(
        &EntryInput {
            title: "Spike".to_owned(),
            ..EntryInput::default()
        },
        Timestamp::from_unix_millis(1),
    )
    .unwrap();
    w.store.insert_entry(&entry).unwrap();

    let mut linked = input(apollo, "Linked");
    linked.repository = Some(repository.id);
    linked.related_entries = vec![entry.id];
    let created = w.service.create(&linked).unwrap();
    assert_eq!(created.related_entries, [entry.id]);

    // The decision outlives the note and the repository record.
    w.store.delete_entry(entry.id).unwrap();
    w.store.delete_repository(repository.id).unwrap();
    let after = w.service.get(created.id).unwrap().unwrap();
    assert!(after.related_entries.is_empty() && after.repository.is_none());

    // Linking to something that is gone is refused.
    assert!(matches!(
        w.service.create(&linked),
        Err(ApplicationError::Conflict { .. })
    ));
}

#[test]
fn the_list_shows_the_most_recently_changed_first() {
    let w = world();
    let apollo = project(&w, "Apollo");
    let first = w.service.create(&input(apollo, "First")).unwrap();
    w.clock.set(2_000);
    let second = w.service.create(&input(apollo, "Second")).unwrap();
    let ids: Vec<_> = w.service.list().unwrap().iter().map(|d| d.id).collect();
    assert_eq!(ids, [second.id, first.id]);

    w.clock.set(3_000);
    let mut edited = first.to_input();
    edited.status = DecisionStatus::Accepted;
    w.service.update(first.id, &edited).unwrap();
    let ids: Vec<_> = w.service.list().unwrap().iter().map(|d| d.id).collect();
    assert_eq!(ids, [first.id, second.id]);
}

#[test]
fn deleting_an_unknown_decision_is_not_found() {
    let w = world();
    let apollo = project(&w, "Apollo");
    let created = w.service.create(&input(apollo, "Gone soon")).unwrap();
    w.service.delete(created.id).unwrap();
    assert!(matches!(
        w.service.delete(created.id),
        Err(ApplicationError::NotFound { .. })
    ));
    assert!(w.store.get_decision(created.id).unwrap().is_none());
}

#[test]
fn a_new_decision_cannot_name_a_replacement_from_another_project() {
    let w = world();
    let (apollo, gemini) = (project(&w, "Apollo"), project(&w, "Gemini"));
    let foreign = w.service.create(&input(gemini, "Foreign")).unwrap();

    let mut born_superseded = input(apollo, "Born superseded");
    born_superseded.status = DecisionStatus::Superseded;
    born_superseded.superseded_by = Some(foreign.id);

    // The database would accept this (the decision exists); only the service
    // knows the projects must match.
    let error = w.service.create(&born_superseded).unwrap_err();
    assert!(
        matches!(&error, ApplicationError::Conflict { reason } if reason.contains("same project")),
        "{error:?}"
    );
    assert_eq!(w.service.list().unwrap().len(), 1, "nothing was stored");

    // The same project is fine.
    let same = w.service.create(&input(apollo, "Same project")).unwrap();
    born_superseded.superseded_by = Some(same.id);
    assert!(w.service.create(&born_superseded).is_ok());
}

#[test]
fn decisions_mentioning_an_entry_come_from_the_links_in_either_project() {
    let w = world();
    let (apollo, gemini) = (project(&w, "Apollo"), project(&w, "Gemini"));
    let entry = JournalEntry::create(
        &EntryInput {
            title: "Why".to_owned(),
            ..EntryInput::default()
        },
        Timestamp::from_unix_millis(1),
    )
    .unwrap();
    w.store.insert_entry(&entry).unwrap();
    let linked = |project, title: &str| DecisionInput {
        related_entries: vec![entry.id],
        ..input(project, title)
    };
    let a = w.service.create(&linked(apollo, "Apollo's")).unwrap();
    w.clock.set(2_000);
    let g = w.service.create(&linked(gemini, "Gemini's")).unwrap();
    w.service.create(&input(apollo, "Not linked")).unwrap();

    let found = w.service.mentioning_entry(entry.id).unwrap();

    let ids: Vec<_> = found.iter().map(|d| d.id).collect();
    assert_eq!(ids, [a.id, g.id].iter().rev().copied().collect::<Vec<_>>());
    assert_eq!(found[0].number, g.number);
    assert_eq!(found[1].project, apollo);
}
