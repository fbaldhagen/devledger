//! Full-text search against real SQLite databases (FTS5, triggers, upgrade).

use devledger_application::ports::{
    DecisionStore, JournalStore, NextActionStore, ProjectStore, RepositoryStore, SearchHit,
    SearchKind, SearchStore, SearchTarget,
};
use devledger_application::search::SearchQuery;
use devledger_domain::common::Timestamp;
use devledger_domain::decisions::{Decision, DecisionInput};
use devledger_domain::journal::{EntryInput, JournalEntry};
use devledger_domain::next_actions::{NextAction, NextActionInput};
use devledger_domain::projects::{Project, ProjectName};
use devledger_domain::repositories::{Repository, RepositoryName};
use devledger_infrastructure::persistence::{SCHEMA_VERSION, SqliteStore};

fn at(ms: i64) -> Timestamp {
    Timestamp::from_unix_millis(ms)
}

fn project(store: &SqliteStore, name: &str, description: &str) -> Project {
    let project = Project::new(ProjectName::new(name).unwrap(), description, at(1));
    store.insert_project(&project).unwrap();
    project
}

fn entry(store: &SqliteStore, title: &str, body: &str, tags: &[&str]) -> JournalEntry {
    let entry = JournalEntry::create(
        &EntryInput {
            title: title.to_owned(),
            body: body.to_owned(),
            tags: tags.iter().map(|t| (*t).to_owned()).collect(),
            ..EntryInput::default()
        },
        at(1),
    )
    .unwrap();
    store.insert_entry(&entry).unwrap();
    entry
}

fn adr(store: &SqliteStore, project: &Project, input: DecisionInput) -> Decision {
    let number =
        devledger_application::ports::DecisionStore::next_decision_number(store, project.id)
            .unwrap();
    let decision = Decision::create(
        &DecisionInput {
            project: Some(project.id),
            ..input
        },
        number,
        at(1),
    )
    .unwrap();
    store.insert_decision(&decision).unwrap();
    decision
}

fn action(store: &SqliteStore, edit: impl FnOnce(&mut NextActionInput)) -> NextAction {
    let mut input = NextActionInput {
        title: "Do it".to_owned(),
        ..NextActionInput::default()
    };
    edit(&mut input);
    let action = NextAction::create(&input, at(1)).unwrap();
    store.insert_action(&action).unwrap();
    action
}

fn find(store: &SqliteStore, text: &str) -> Vec<SearchHit> {
    match SearchQuery::parse(text) {
        Some(query) => store.search(&query, 50).unwrap(),
        None => Vec::new(),
    }
}

fn titles(store: &SqliteStore, text: &str) -> Vec<String> {
    find(store, text).iter().map(|h| h.title.clone()).collect()
}

fn file_store() -> (tempfile::TempDir, std::path::PathBuf, SqliteStore) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("db.sqlite");
    let store = SqliteStore::open(&path).unwrap();
    (dir, path, store)
}

/// FTS5's own consistency check of an external-content index against its
/// table; errors if they disagree.
fn assert_indexes_consistent(path: &std::path::Path) {
    let raw = rusqlite::Connection::open(path).unwrap();
    for table in [
        "search_projects",
        "search_repositories",
        "search_journal",
        "search_decisions",
        "search_actions",
    ] {
        raw.execute(
            &format!("INSERT INTO {table} ({table}, rank) VALUES ('integrity-check', 1)"),
            [],
        )
        .unwrap_or_else(|e| panic!("{table} is out of step with its table: {e}"));
    }
}

#[test]
fn fts5_is_part_of_the_bundled_sqlite() {
    let raw = rusqlite::Connection::open_in_memory().unwrap();
    let used: bool = raw
        .query_row("SELECT sqlite_compileoption_used('ENABLE_FTS5')", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert!(used, "the bundled SQLite lacks FTS5");
    raw.execute_batch(
        "CREATE VIRTUAL TABLE t USING fts5(x, tokenize='unicode61 remove_diacritics 2')",
    )
    .unwrap();
}

#[test]
fn projects_are_found_by_name_and_description() {
    let store = SqliteStore::open_in_memory().unwrap();
    project(&store, "Apollo", "Moon landing tooling");
    project(&store, "Gemini", "Orbital rendezvous");
    assert_eq!(titles(&store, "apollo"), ["Apollo"]);
    assert_eq!(titles(&store, "rendezvous"), ["Gemini"]);
    assert_eq!(titles(&store, "moon landing"), ["Apollo"]);
    assert!(
        titles(&store, "moon rendezvous").is_empty(),
        "all words must match"
    );
    assert!(titles(&store, "mercury").is_empty());
}

#[test]
fn matching_ignores_case_and_accents_and_accepts_word_starts() {
    let store = SqliteStore::open_in_memory().unwrap();
    project(&store, "Café Planner", "");
    for text in ["cafe", "CAFÉ", "caf", "plan", "pLaNnEr"] {
        assert_eq!(titles(&store, text), ["Café Planner"], "{text}");
    }
    assert!(titles(&store, "lanner").is_empty(), "word starts only");
}

#[test]
fn renaming_a_project_moves_it_in_the_index() {
    let store = SqliteStore::open_in_memory().unwrap();
    let mut p = project(&store, "Apollo", "");
    p.rename(ProjectName::new("Artemis").unwrap(), at(2));
    store.update_project(&p).unwrap();
    assert!(titles(&store, "apollo").is_empty());
    assert_eq!(titles(&store, "artemis"), ["Artemis"]);
}

#[test]
fn an_archived_project_says_so() {
    let store = SqliteStore::open_in_memory().unwrap();
    let mut p = project(&store, "Apollo", "");
    p.archive(at(2));
    store.update_project(&p).unwrap();
    let hit = &find(&store, "apollo")[0];
    assert_eq!(hit.label.as_deref(), Some("Archived"));
    assert_eq!(hit.open, Some(SearchTarget::Project(p.id)));
}

#[test]
fn journal_entries_are_found_by_title_body_and_tags() {
    let store = SqliteStore::open_in_memory().unwrap();
    entry(
        &store,
        "Flaky test",
        "The scheduler races under load.",
        &["bug-fix", "ci"],
    );
    entry(&store, "Unrelated", "nothing here", &[]);
    assert_eq!(titles(&store, "flaky"), ["Flaky test"]);
    assert_eq!(titles(&store, "scheduler races"), ["Flaky test"]);
    assert_eq!(titles(&store, "ci"), ["Flaky test"]);
    assert_eq!(titles(&store, "#bug fix"), ["Flaky test"]);
}

#[test]
fn editing_an_entrys_tags_and_text_updates_the_index() {
    let (_dir, path, store) = file_store();
    let mut e = entry(&store, "Plan", "alpha", &["old-tag"]);
    assert_eq!(titles(&store, "old tag").len(), 1);

    let mut input = e.to_input();
    input.tags = vec!["fresh".to_owned()];
    input.body = "beta".to_owned();
    e.revise(&input, at(5)).unwrap();
    store.update_entry(&e).unwrap();

    assert!(titles(&store, "old").is_empty(), "removed tag is gone");
    assert!(titles(&store, "alpha").is_empty(), "old body is gone");
    assert_eq!(titles(&store, "fresh"), ["Plan"]);
    assert_eq!(titles(&store, "beta"), ["Plan"]);
    assert_indexes_consistent(&path);

    store.delete_entry(e.id).unwrap();
    assert!(titles(&store, "plan").is_empty());
    assert_indexes_consistent(&path);
}

#[test]
fn every_decision_text_is_searchable_and_the_hit_carries_its_number() {
    let store = SqliteStore::open_in_memory().unwrap();
    let apollo = project(&store, "Apollo", "");
    let decision = adr(
        &store,
        &apollo,
        DecisionInput {
            title: "Storage engine".to_owned(),
            context: "zebra context".to_owned(),
            decision: "yak decision".to_owned(),
            rationale: "walrus rationale".to_owned(),
            alternatives: "vole alternatives".to_owned(),
            consequences: "unicorn consequences".to_owned(),
            ..DecisionInput::default()
        },
    );
    for word in ["storage", "zebra", "yak", "walrus", "vole", "unicorn"] {
        let hits = find(&store, word);
        assert_eq!(hits.len(), 1, "{word}");
        assert_eq!(hits[0].kind, SearchKind::Decision);
        assert_eq!(hits[0].label.as_deref(), Some("ADR 1"));
        assert_eq!(hits[0].project, Some(apollo.id));
        assert_eq!(hits[0].open, Some(SearchTarget::Decision(decision.id)));
    }
}

#[test]
fn next_actions_open_the_most_specific_thing_they_belong_to() {
    let store = SqliteStore::open_in_memory().unwrap();
    let apollo = project(&store, "Apollo", "");
    let note = entry(&store, "Note", "", &[]);
    let decision = adr(
        &store,
        &apollo,
        DecisionInput {
            title: "Choice".to_owned(),
            ..DecisionInput::default()
        },
    );
    action(&store, |i| {
        i.title = "wombat with decision".to_owned();
        i.project = Some(apollo.id);
        i.journal_entry = Some(note.id);
        i.decision = Some(decision.id);
    });
    action(&store, |i| {
        i.title = "wombat with note".to_owned();
        i.project = Some(apollo.id);
        i.journal_entry = Some(note.id);
    });
    action(&store, |i| {
        i.title = "wombat with project".to_owned();
        i.project = Some(apollo.id);
    });
    action(&store, |i| i.title = "wombat alone".to_owned());
    let moon = devledger_domain::repositories::Repository::new_local(
        devledger_domain::repositories::RepositoryName::new("moon").unwrap(),
        "",
        at(1),
    );
    store.insert_repository(&moon).unwrap();
    action(&store, |i| {
        i.title = "wombat with repository".to_owned();
        i.repository = Some(moon.id);
    });
    // A project is the more general home, but still wins over a repository
    // when both are named, as before.
    action(&store, |i| {
        i.title = "wombat with both".to_owned();
        i.project = Some(apollo.id);
        i.repository = Some(moon.id);
    });

    let opens: std::collections::HashMap<String, Option<SearchTarget>> = find(&store, "wombat")
        .into_iter()
        .map(|h| (h.title, h.open))
        .collect();
    assert_eq!(
        opens["wombat with decision"],
        Some(SearchTarget::Decision(decision.id))
    );
    assert_eq!(
        opens["wombat with note"],
        Some(SearchTarget::JournalEntry(note.id))
    );
    assert_eq!(
        opens["wombat with project"],
        Some(SearchTarget::Project(apollo.id))
    );
    assert_eq!(opens["wombat alone"], None);
    assert_eq!(
        opens["wombat with repository"],
        Some(SearchTarget::Repository(moon.id))
    );
    assert_eq!(
        opens["wombat with both"],
        Some(SearchTarget::Project(apollo.id))
    );
}

#[test]
fn next_action_text_is_searchable_and_done_ones_say_so() {
    let store = SqliteStore::open_in_memory().unwrap();
    let mut done = action(&store, |i| {
        i.title = "Ship it".to_owned();
        i.description = "tag the release".to_owned();
    });
    let mut input = done.to_input();
    input.status = devledger_domain::next_actions::ActionStatus::Done;
    done.revise(&input, at(3)).unwrap();
    store.update_action(&done).unwrap();

    let hits = find(&store, "release");
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].label.as_deref(), Some("Done"));
    assert_eq!(hits[0].snippet, "tag the release");
}

#[test]
fn repository_provider_metadata_is_searchable_however_it_is_written() {
    let (_dir, path, store) = file_store();
    let repo = Repository::new_local(
        RepositoryName::new("moon-rover").unwrap(),
        "local words",
        at(1),
    );
    store.insert_repository(&repo).unwrap();
    assert_eq!(titles(&store, "rover"), ["moon-rover"]);
    assert_eq!(titles(&store, "local words"), ["moon-rover"]);

    // The remote sync writes with plain SQL; the triggers must cover it.
    let raw = rusqlite::Connection::open(&path).unwrap();
    raw.execute(
        "UPDATE repositories SET provider = 'github', remote_id = '42', owner = 'nasa', \
         remote_description = 'Lunar surface vehicle', remote_language = 'Rust'",
        [],
    )
    .unwrap();
    for word in ["nasa", "lunar vehicle", "rust"] {
        let hits = find(&store, word);
        assert_eq!(hits.len(), 1, "{word}");
        assert_eq!(hits[0].open, Some(SearchTarget::Repository(repo.id)));
        assert_eq!(hits[0].label.as_deref(), Some("nasa"));
    }
    assert_indexes_consistent(&path);

    store.delete_repository(repo.id).unwrap();
    assert!(titles(&store, "rover").is_empty());
    assert_indexes_consistent(&path);
}

#[test]
fn hostile_text_is_just_words() {
    let store = SqliteStore::open_in_memory().unwrap();
    project(&store, "Apollo", "NEAR things AND more");
    for text in [
        "\"",
        "\"\"",
        "apollo\"",
        "\"apollo",
        "a\"b",
        "NEAR(",
        "AND",
        "OR NOT",
        "-apollo",
        "name:apollo",
        "{name}: apollo",
        "apollo*",
        "^apollo",
        "(apollo",
        "apollo)",
        "*",
        "title:",
        "NEAR(apollo things, 2)",
        "'; DROP TABLE projects; --",
        "\u{0301}",
        "ａｐｏｌｌｏ",
    ] {
        // Must not fail; what it finds is unimportant here.
        let _ = find(&store, text);
    }
    assert_eq!(
        titles(&store, "apollo\""),
        ["Apollo"],
        "quotes are only punctuation"
    );
    assert_eq!(
        titles(&store, "NEAR things"),
        ["Apollo"],
        "operators are only words"
    );
    assert_eq!(titles(&store, "AND"), ["Apollo"]);
    assert!(
        titles(&store, "name:apollo").is_empty(),
        "no column filters: \"name:apollo\" is a phrase"
    );
}

#[test]
fn a_title_match_ranks_above_a_body_match() {
    let store = SqliteStore::open_in_memory().unwrap();
    // The body-only entry mentions the word far more often; only the extra
    // weight on titles puts the other one first.
    entry(
        &store,
        "Notes",
        "compiler compiler compiler compiler compiler",
        &[],
    );
    entry(
        &store,
        "Compiler",
        "a rather longer text about something else entirely and nothing more",
        &[],
    );
    assert_eq!(titles(&store, "compiler"), ["Compiler", "Notes"]);
}

#[test]
fn results_are_grouped_by_kind_and_limited_per_kind() {
    let store = SqliteStore::open_in_memory().unwrap();
    for i in 0..5 {
        entry(&store, &format!("note {i} common"), "", &[]);
        project(&store, &format!("project {i} common"), "");
    }
    let query = SearchQuery::parse("common").unwrap();
    let hits = store.search(&query, 3).unwrap();
    let kinds: Vec<SearchKind> = hits.iter().map(|h| h.kind).collect();
    assert_eq!(
        kinds,
        [
            SearchKind::Project,
            SearchKind::Project,
            SearchKind::Project,
            SearchKind::JournalEntry,
            SearchKind::JournalEntry,
            SearchKind::JournalEntry
        ]
    );
    assert!(store.search(&query, 0).unwrap().is_empty());
}

#[test]
fn a_snippet_is_one_line_and_never_just_the_title() {
    let store = SqliteStore::open_in_memory().unwrap();
    entry(
        &store,
        "Heron",
        "line one\n\nthe   needle sits\there\nline three",
        &[],
    );
    entry(&store, "Needle only", "", &[]);
    let hits = find(&store, "needle");
    let with_body = hits.iter().find(|h| h.title == "Heron").unwrap();
    assert!(
        with_body.snippet.contains("needle sits here"),
        "{}",
        with_body.snippet
    );
    assert!(!with_body.snippet.contains('\n') && !with_body.snippet.contains("  "));
    let title_only = hits.iter().find(|h| h.title == "Needle only").unwrap();
    assert_eq!(title_only.snippet, "");
}

#[test]
fn the_indexes_stay_consistent_through_churn_and_a_rebuild_changes_nothing() {
    let (_dir, path, store) = file_store();
    let apollo = project(&store, "Apollo", "one");
    let mut e = entry(&store, "A", "b", &["t"]);
    let d = adr(
        &store,
        &apollo,
        DecisionInput {
            title: "D".to_owned(),
            context: "c".to_owned(),
            ..DecisionInput::default()
        },
    );
    let a = action(&store, |i| i.title = "act".to_owned());
    for round in 0..3 {
        let mut input = e.to_input();
        input.body = format!("round {round}");
        input.tags = vec![format!("t{round}")];
        e.revise(&input, at(10 + round)).unwrap();
        store.update_entry(&e).unwrap();
    }
    store.delete_decision(d.id).unwrap();
    store.delete_action(a.id).unwrap();
    assert_indexes_consistent(&path);

    let before = (titles(&store, "round"), titles(&store, "apollo"));
    store.rebuild_index().unwrap();
    assert_indexes_consistent(&path);
    assert_eq!((titles(&store, "round"), titles(&store, "apollo")), before);
}

#[test]
fn a_version_seven_database_upgrades_with_everything_already_searchable() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("v7.db");
    let (project_id, entry_id) = (
        devledger_domain::projects::ProjectId::generate().to_string(),
        devledger_domain::journal::JournalEntryId::generate().to_string(),
    );
    {
        let c = rusqlite::Connection::open(&path).unwrap();
        for sql in [
            include_str!("../src/persistence/migrations/0001_initial.sql"),
            include_str!("../src/persistence/migrations/0002_discovery.sql"),
            include_str!("../src/persistence/migrations/0003_preferences.sql"),
            include_str!("../src/persistence/migrations/0004_remote_inventory.sql"),
            include_str!("../src/persistence/migrations/0005_journal.sql"),
            include_str!("../src/persistence/migrations/0006_decisions.sql"),
            include_str!("../src/persistence/migrations/0007_next_actions.sql"),
        ] {
            c.execute_batch(sql).unwrap();
        }
        c.execute(
            "INSERT INTO projects (id, name, description, created_at, updated_at) \
             VALUES (?1, 'Old Project', 'predates search', 1, 1)",
            [&project_id],
        )
        .unwrap();
        c.execute(
            "INSERT INTO journal_entries (id, title, body, created_at, updated_at) \
             VALUES (?1, 'Old note', 'predates too', 1, 1)",
            [&entry_id],
        )
        .unwrap();
        c.execute(
            "INSERT INTO journal_tags (entry_id, tag, position) VALUES (?1, 'legacy', 0), (?1, 'second-tag', 1)",
            [&entry_id],
        )
        .unwrap();
        c.pragma_update(None, "user_version", 7).unwrap();
    }

    let store = SqliteStore::open(&path).unwrap();
    assert_eq!(store.schema_version().unwrap(), SCHEMA_VERSION);
    assert_eq!(titles(&store, "predates search"), ["Old Project"]);
    assert_eq!(
        titles(&store, "legacy"),
        ["Old note"],
        "tags were backfilled"
    );
    assert_eq!(titles(&store, "second tag"), ["Old note"]);
    assert_indexes_consistent(&path);
}

/// Raw single-column writes, as any other writer could make them. The
/// store itself always rewrites several columns at once, which would hide a
/// trigger that forgot one of them.
#[test]
fn every_indexed_column_is_tracked_when_it_changes_alone() {
    let (_dir, path, store) = file_store();
    let apollo = project(&store, "Apollo", "");
    let note = entry(&store, "Note", "", &[]);
    let repo = Repository::new_local(RepositoryName::new("repo").unwrap(), "", at(1));
    store.insert_repository(&repo).unwrap();
    let decision = adr(
        &store,
        &apollo,
        DecisionInput {
            title: "Choice".to_owned(),
            ..DecisionInput::default()
        },
    );
    let act = action(&store, |_| {});
    let raw = rusqlite::Connection::open(&path).unwrap();
    raw.execute(
        "UPDATE repositories SET provider = 'github', remote_id = '1', owner = 'someone'",
        [],
    )
    .unwrap();

    let columns: [(&str, &str, String); 15] = [
        ("projects", "name", apollo.id.to_string()),
        ("projects", "description", apollo.id.to_string()),
        ("repositories", "name", repo.id.to_string()),
        ("repositories", "owner", repo.id.to_string()),
        ("repositories", "description", repo.id.to_string()),
        ("repositories", "remote_description", repo.id.to_string()),
        ("repositories", "remote_language", repo.id.to_string()),
        ("journal_entries", "title", note.id.to_string()),
        ("journal_entries", "body", note.id.to_string()),
        ("journal_entries", "tags_text", note.id.to_string()),
        (
            "architectural_decisions",
            "rationale",
            decision.id.to_string(),
        ),
        (
            "architectural_decisions",
            "alternatives",
            decision.id.to_string(),
        ),
        (
            "architectural_decisions",
            "consequences",
            decision.id.to_string(),
        ),
        ("next_actions", "title", act.id.to_string()),
        ("next_actions", "description", act.id.to_string()),
    ];
    for (n, (table, column, id)) in columns.iter().enumerate() {
        let word = format!("zz{n}word");
        raw.execute(
            &format!("UPDATE {table} SET {column} = ?1 WHERE id = ?2"),
            [&word, id],
        )
        .unwrap();
        assert_eq!(
            find(&store, &word).len(),
            1,
            "{table}.{column} is not indexed"
        );
    }
    // The decision's remaining columns (title, context, decision) too.
    for (n, column) in ["title", "context", "decision"].iter().enumerate() {
        let word = format!("yy{n}word");
        raw.execute(
            &format!("UPDATE architectural_decisions SET {column} = ?1 WHERE id = ?2"),
            [&word, &decision.id.to_string()],
        )
        .unwrap();
        assert_eq!(
            find(&store, &word).len(),
            1,
            "decision.{column} is not indexed"
        );
    }
    assert_indexes_consistent(&path);
}

#[test]
fn deleting_a_row_by_any_route_removes_it_from_its_index() {
    let (_dir, path, store) = file_store();
    let apollo = project(&store, "Apollo", "");
    let note = entry(&store, "Note", "", &[]);
    let repo = Repository::new_local(RepositoryName::new("repo").unwrap(), "", at(1));
    store.insert_repository(&repo).unwrap();
    let decision = adr(
        &store,
        &apollo,
        DecisionInput {
            title: "Choice".to_owned(),
            ..DecisionInput::default()
        },
    );
    let act = action(&store, |i| i.title = "Act".to_owned());
    assert_eq!(find(&store, "apollo note repo choice act").len(), 0);
    for word in ["apollo", "note", "repo", "choice", "act"] {
        assert_eq!(find(&store, word).len(), 1, "{word} before");
    }

    // A raw connection with foreign keys on, like the application's.
    let raw = rusqlite::Connection::open(&path).unwrap();
    raw.pragma_update(None, "foreign_keys", true).unwrap();
    raw.execute("DELETE FROM next_actions", []).unwrap();
    raw.execute("DELETE FROM journal_entries", []).unwrap();
    raw.execute("DELETE FROM architectural_decisions", [])
        .unwrap();
    raw.execute("DELETE FROM repositories", []).unwrap();
    raw.execute("DELETE FROM projects", []).unwrap();
    for word in ["apollo", "note", "repo", "choice", "act"] {
        assert!(find(&store, word).is_empty(), "{word} after");
    }
    let _ = (note, repo, decision, act);
    assert_indexes_consistent(&path);
}
