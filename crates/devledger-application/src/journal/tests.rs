use std::sync::Arc;

use devledger_domain::common::Timestamp;
use devledger_domain::journal::{EntryInput, FollowUp, JournalError};
use devledger_domain::projects::{Project, ProjectName};
use devledger_domain::repositories::{Repository, RepositoryName};

use super::*;
use crate::error::ApplicationError;
use crate::ports::{JournalStore, ProjectStore, RepositoryStore};
use crate::testing::{InMemoryStore, ManualClock};

struct World {
    service: JournalService,
    store: Arc<InMemoryStore>,
    clock: Arc<ManualClock>,
}

fn world() -> World {
    let store = Arc::new(InMemoryStore::default());
    let clock = Arc::new(ManualClock::at(1_000));
    World {
        service: JournalService::new(store.clone(), clock.clone()),
        store,
        clock,
    }
}

fn input(title: &str) -> EntryInput {
    EntryInput {
        title: title.to_owned(),
        body: "Body".to_owned(),
        tags: vec!["Rust".to_owned()],
        ..EntryInput::default()
    }
}

#[test]
fn creating_stamps_the_time_and_stores_the_canonical_entry() {
    let w = world();

    let entry = w.service.create(&input("  First  ")).unwrap();

    assert_eq!(entry.title.as_str(), "First");
    assert_eq!(entry.tags[0].as_str(), "rust");
    assert_eq!(entry.created_at, Timestamp::from_unix_millis(1_000));
    assert_eq!(w.service.get(entry.id).unwrap(), Some(entry));
}

#[test]
fn a_rule_breaking_entry_stores_nothing_and_says_why() {
    let w = world();

    let error = w.service.create(&input("   ")).unwrap_err();

    assert!(matches!(
        error,
        ApplicationError::Journal(JournalError::EmptyTitle)
    ));
    assert!(w.service.list().unwrap().is_empty());
}

#[test]
fn an_entry_may_name_an_existing_project_and_repository_but_not_a_missing_one() {
    let w = world();
    let project = Project::new(
        ProjectName::new("P").unwrap(),
        "",
        Timestamp::from_unix_millis(1),
    );
    w.store.insert_project(&project).unwrap();
    let repository = Repository::new_local(
        RepositoryName::new("r").unwrap(),
        "",
        Timestamp::from_unix_millis(1),
    );
    w.store.insert_repository(&repository).unwrap();

    let mut linked = input("linked");
    linked.project = Some(project.id);
    linked.repository = Some(repository.id);
    let entry = w.service.create(&linked).unwrap();
    assert_eq!(
        (entry.project, entry.repository),
        (Some(project.id), Some(repository.id))
    );

    let mut dangling = input("dangling");
    dangling.project = Some(
        Project::new(
            ProjectName::new("X").unwrap(),
            "",
            Timestamp::from_unix_millis(1),
        )
        .id,
    );
    assert!(matches!(
        w.service.create(&dangling),
        Err(ApplicationError::Conflict { .. })
    ));
    assert_eq!(
        w.service.list().unwrap().len(),
        1,
        "the dangling one was not stored"
    );
}

#[test]
fn updating_keeps_the_creation_time_and_moves_the_changed_time() {
    let w = world();
    let created = w.service.create(&input("v1")).unwrap();
    w.clock.set(5_000);

    let mut edited = created.to_input();
    edited.title = "v2".to_owned();
    edited.follow_up = FollowUp::Open;
    let updated = w.service.update(created.id, &edited).unwrap();

    assert_eq!(updated.title.as_str(), "v2");
    assert_eq!(updated.created_at, Timestamp::from_unix_millis(1_000));
    assert_eq!(updated.updated_at, Timestamp::from_unix_millis(5_000));
    assert_eq!(w.service.get(created.id).unwrap(), Some(updated));
}

#[test]
fn saving_an_unchanged_entry_does_not_make_it_look_edited() {
    let w = world();
    let created = w.service.create(&input("same")).unwrap();
    w.clock.set(9_000);

    let again = w.service.update(created.id, &created.to_input()).unwrap();

    assert_eq!(again.updated_at, created.updated_at);
    assert_eq!(
        w.service.get(created.id).unwrap().unwrap().updated_at,
        created.updated_at
    );
}

#[test]
fn a_rejected_edit_leaves_the_stored_entry_alone() {
    let w = world();
    let created = w.service.create(&input("keep")).unwrap();
    let mut bad = created.to_input();
    bad.title = String::new();
    bad.body = "lost?".to_owned();

    assert!(w.service.update(created.id, &bad).is_err());

    assert_eq!(w.service.get(created.id).unwrap(), Some(created));
}

#[test]
fn updating_or_deleting_a_missing_entry_is_not_found() {
    let w = world();
    let ghost = w.service.create(&input("ghost")).unwrap();
    w.service.delete(ghost.id).unwrap();

    assert!(matches!(
        w.service.update(ghost.id, &input("x")),
        Err(ApplicationError::NotFound { .. })
    ));
    assert!(matches!(
        w.service.delete(ghost.id),
        Err(ApplicationError::NotFound { .. })
    ));
    assert_eq!(w.service.get(ghost.id).unwrap(), None);
}

#[test]
fn entries_list_newest_change_first_and_tags_are_counted() {
    let w = world();
    let first = w.service.create(&input("first")).unwrap();
    w.clock.set(2_000);
    let mut second_input = input("second");
    second_input.tags = vec!["rust".to_owned(), "bug".to_owned()];
    let second = w.service.create(&second_input).unwrap();
    w.clock.set(3_000);
    let mut touched = first.to_input();
    touched.body = "edited".to_owned();
    w.service.update(first.id, &touched).unwrap();

    let titles: Vec<_> = w
        .service
        .list()
        .unwrap()
        .iter()
        .map(|e| e.title.to_string())
        .collect();
    assert_eq!(titles, ["first", "second"], "an edit moves it to the top");
    let _ = second;

    let tags: Vec<_> = w
        .service
        .tags()
        .unwrap()
        .into_iter()
        .map(|t| (t.tag.to_string(), t.entries))
        .collect();
    assert_eq!(tags, [("rust".to_owned(), 2), ("bug".to_owned(), 1)]);
}

#[test]
fn deleting_removes_the_entry() {
    let w = world();
    let entry = w.service.create(&input("temp")).unwrap();
    w.service.delete(entry.id).unwrap();
    assert!(w.service.list().unwrap().is_empty());
    assert!(w.store.get_entry(entry.id).unwrap().is_none());
}

const FULL: &str = "0123456789abcdef0123456789abcdef01234567";

fn about(
    commit: &str,
    repository: Option<devledger_domain::repositories::RepositoryId>,
) -> EntryInput {
    EntryInput {
        commit: Some(commit.to_owned()),
        repository,
        ..input("About a commit")
    }
}

#[test]
fn notes_for_a_commit_are_the_entries_that_stored_the_start_of_its_hash() {
    let w = world();
    let short = w.service.create(&about("0123456", None)).unwrap();
    let _other = w.service.create(&about("fedcba9", None)).unwrap();
    let _none = w.service.create(&input("No commit")).unwrap();

    let found = w.service.notes_for_commit(FULL, None).unwrap();

    assert_eq!(found.len(), 1);
    assert_eq!(found[0].id, short.id);
    assert_eq!(found[0].title, short.title);
    assert_eq!(found[0].follow_up, FollowUp::None);
}

#[test]
fn text_that_is_not_a_hash_finds_nothing_instead_of_failing() {
    let w = world();
    w.service.create(&about("0123456", None)).unwrap();
    for text in [
        "",
        "abc",
        "not a hash at all",
        "0123456 --oops",
        "0123456\n",
    ] {
        // A seven-letter prefix is only searched for when the whole text is a
        // valid hash reference; "0123456\n" trims to one and is allowed.
        let found = w.service.notes_for_commit(text, None).unwrap();
        let expected = usize::from(text.trim() == "0123456");
        assert_eq!(found.len(), expected, "{text:?}");
    }
}

#[test]
fn notes_for_a_commit_respect_the_repository() {
    let w = world();
    let moon = Repository::new_local(
        RepositoryName::new("moon").unwrap(),
        "",
        Timestamp::from_unix_millis(1),
    );
    w.store.insert_repository(&moon).unwrap();
    let named = w.service.create(&about(FULL, Some(moon.id))).unwrap();
    let anywhere = w.service.create(&about(FULL, None)).unwrap();

    let in_moon = w.service.notes_for_commit(FULL, Some(moon.id)).unwrap();
    let nowhere = w.service.notes_for_commit(FULL, None).unwrap();

    assert_eq!(in_moon.len(), 2);
    assert!(in_moon.iter().any(|n| n.id == named.id));
    assert_eq!(nowhere.len(), 1);
    assert_eq!(nowhere[0].id, anywhere.id);
}
