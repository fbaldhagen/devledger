//! Export and backup against a real SQLite database and a real filesystem.

use std::fs;
use std::os::unix::fs::PermissionsExt as _;
use std::path::Path;
use std::sync::Arc;

use devledger_application::ports::{
    ArchiveFilter, DatabaseBackup, DecisionStore, ExportBundle, ExportError, ExportFile,
    ExportStore, ExportWriter, JournalStore, NextActionStore, ProjectStore, RepositoryStore,
};
use devledger_domain::common::Timestamp;
use devledger_domain::decisions::{Decision, DecisionInput};
use devledger_domain::journal::{EntryInput, JournalEntry};
use devledger_domain::next_actions::{NextAction, NextActionInput};
use devledger_domain::projects::{Project, ProjectName};
use devledger_domain::repositories::{Repository, RepositoryName};
use devledger_infrastructure::export::FilesystemExporter;
use devledger_infrastructure::persistence::{SCHEMA_VERSION, SqliteStore};
use tempfile::TempDir;

fn at(ms: i64) -> Timestamp {
    Timestamp::from_unix_millis(ms)
}

fn seed(store: &SqliteStore) {
    let mut project = Project::new(ProjectName::new("Alpha").unwrap(), "first", at(1));
    store.insert_project(&project).unwrap();
    let mut archived = Project::new(ProjectName::new("Zed").unwrap(), "", at(2));
    archived.archived_at = Some(at(3));
    store.insert_project(&archived).unwrap();
    project.updated_at = at(4);

    let repository = Repository::new_local(RepositoryName::new("repo").unwrap(), "", at(1));
    store.insert_repository(&repository).unwrap();

    let entry = JournalEntry::create(
        &EntryInput {
            title: "Note".to_owned(),
            body: "Body".to_owned(),
            project: Some(project.id),
            repository: Some(repository.id),
            tags: vec!["one".to_owned(), "two".to_owned()],
            ..EntryInput::default()
        },
        at(5),
    )
    .unwrap();
    store.insert_entry(&entry).unwrap();

    let number = store.next_decision_number(project.id).unwrap();
    let decision = Decision::create(
        &DecisionInput {
            title: "Choice".to_owned(),
            project: Some(project.id),
            related_entries: vec![entry.id],
            ..DecisionInput::default()
        },
        number,
        at(6),
    )
    .unwrap();
    store.insert_decision(&decision).unwrap();

    let action = NextAction::create(
        &NextActionInput {
            title: "Do it".to_owned(),
            project: Some(project.id),
            decision: Some(decision.id),
            ..NextActionInput::default()
        },
        at(7),
    )
    .unwrap();
    store.insert_action(&action).unwrap();
}

// ------------------------------------------------------------- snapshot

#[test]
fn the_snapshot_holds_what_the_stores_hold_including_archived_projects() {
    let store = SqliteStore::open_in_memory().unwrap();
    seed(&store);
    let snapshot = store.snapshot().unwrap();

    assert_eq!(
        snapshot.projects.len(),
        2,
        "archived projects are exported too"
    );
    assert_eq!(
        snapshot.projects,
        store.list_projects(ArchiveFilter::IncludeArchived).unwrap()
    );
    assert_eq!(snapshot.repositories, store.list_repositories().unwrap());
    assert_eq!(snapshot.journal_entries, store.list_entries().unwrap());
    assert_eq!(snapshot.decisions, store.list_decisions().unwrap());
    assert_eq!(
        snapshot.next_actions,
        store
            .list_actions(devledger_application::ports::ActionScope::All)
            .unwrap()
    );
    assert_eq!(snapshot.journal_entries[0].tags.len(), 2);
    assert_eq!(snapshot.decisions[0].related_entries.len(), 1);
}

#[test]
fn an_empty_database_gives_an_empty_snapshot() {
    let store = SqliteStore::open_in_memory().unwrap();
    assert_eq!(
        store.snapshot().unwrap(),
        devledger_application::ports::ExportSnapshot::default()
    );
}

// --------------------------------------------------------------- writer

fn bundle(name: &str, files: &[(&str, &str)]) -> ExportBundle {
    ExportBundle {
        folder_name: name.to_owned(),
        files: files
            .iter()
            .map(|(path, text)| ExportFile {
                path: (*path).to_owned(),
                contents: text.as_bytes().to_vec(),
            })
            .collect(),
    }
}

fn names(dir: &Path) -> Vec<String> {
    let mut found: Vec<String> = fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    found.sort();
    found
}

#[test]
fn files_are_written_into_a_new_private_folder() {
    let parent = TempDir::new().unwrap();
    let out = FilesystemExporter::new()
        .write(
            parent.path(),
            &bundle(
                "export",
                &[
                    ("README.md", "hi"),
                    ("journal/å b.md", "note"),
                    ("manifest.json", "{}"),
                ],
            ),
        )
        .unwrap();

    assert_eq!(out, parent.path().join("export"));
    assert_eq!(fs::read_to_string(out.join("README.md")).unwrap(), "hi");
    assert_eq!(
        fs::read_to_string(out.join("journal/å b.md")).unwrap(),
        "note"
    );
    assert_eq!(fs::read_to_string(out.join("manifest.json")).unwrap(), "{}");
    let mode = |p: &Path| fs::metadata(p).unwrap().permissions().mode() & 0o077;
    assert_eq!(mode(&out), 0, "folder is owner-only");
    assert_eq!(mode(&out.join("journal")), 0);
    assert_eq!(mode(&out.join("README.md")), 0, "files are owner-only");
}

#[test]
fn an_existing_export_is_never_reused_or_changed() {
    let parent = TempDir::new().unwrap();
    let exporter = FilesystemExporter::new();
    let first = exporter
        .write(parent.path(), &bundle("export", &[("a.md", "first")]))
        .unwrap();
    let second = exporter
        .write(parent.path(), &bundle("export", &[("a.md", "second")]))
        .unwrap();
    let third = exporter
        .write(parent.path(), &bundle("export", &[("a.md", "third")]))
        .unwrap();

    assert_eq!(first, parent.path().join("export"));
    assert_eq!(second, parent.path().join("export-2"));
    assert_eq!(third, parent.path().join("export-3"));
    assert_eq!(fs::read_to_string(first.join("a.md")).unwrap(), "first");
    assert_eq!(fs::read_to_string(second.join("a.md")).unwrap(), "second");
}

#[test]
fn a_file_with_the_folder_name_is_left_alone() {
    let parent = TempDir::new().unwrap();
    fs::write(parent.path().join("export"), "precious").unwrap();
    let out = FilesystemExporter::new()
        .write(parent.path(), &bundle("export", &[("a.md", "x")]))
        .unwrap();
    assert_eq!(out, parent.path().join("export-2"));
    assert_eq!(
        fs::read_to_string(parent.path().join("export")).unwrap(),
        "precious"
    );
}

#[test]
fn running_out_of_names_stops_instead_of_overwriting() {
    let parent = TempDir::new().unwrap();
    fs::create_dir(parent.path().join("export")).unwrap();
    for n in 2..=99 {
        fs::create_dir(parent.path().join(format!("export-{n}"))).unwrap();
    }
    let error = FilesystemExporter::new()
        .write(parent.path(), &bundle("export", &[("a.md", "x")]))
        .unwrap_err();
    assert!(matches!(error, ExportError::NamesTaken), "{error:?}");
    assert_eq!(names(parent.path()).len(), 99);
}

#[test]
fn the_destination_must_be_an_existing_folder() {
    let parent = TempDir::new().unwrap();
    let exporter = FilesystemExporter::new();
    let missing = parent.path().join("nope");
    assert!(matches!(
        exporter.write(&missing, &bundle("e", &[("a.md", "x")])),
        Err(ExportError::NotAFolder)
    ));
    assert!(!missing.exists(), "a missing destination is not created");
    let file = parent.path().join("plain");
    fs::write(&file, "x").unwrap();
    assert!(matches!(
        exporter.write(&file, &bundle("e", &[("a.md", "x")])),
        Err(ExportError::NotAFolder)
    ));
}

#[test]
fn unsafe_paths_are_refused_and_leave_nothing_behind() {
    let bad_paths = [
        "../escape.md",
        "/abs.md",
        "a/../../b.md",
        "back\\slash.md",
        "",
        "./x.md",
    ];
    for bad in bad_paths {
        let parent = TempDir::new().unwrap();
        fs::write(parent.path().join("keep.txt"), "keep").unwrap();
        // A good file first, so cleanup of a half-written export is exercised.
        let error = FilesystemExporter::new()
            .write(
                parent.path(),
                &bundle("export", &[("good.md", "x"), (bad, "y")]),
            )
            .unwrap_err();
        assert!(
            matches!(error, ExportError::UnsafePath),
            "{bad:?}: {error:?}"
        );
        assert_eq!(names(parent.path()), ["keep.txt"], "{bad:?}");
        assert_eq!(
            fs::read_to_string(parent.path().join("keep.txt")).unwrap(),
            "keep"
        );
        assert!(!parent.path().parent().unwrap().join("escape.md").exists());
    }
}

#[test]
fn a_repeated_path_is_refused_and_cleaned_up() {
    let parent = TempDir::new().unwrap();
    let error = FilesystemExporter::new()
        .write(
            parent.path(),
            &bundle("export", &[("a.md", "1"), ("a.md", "2")]),
        )
        .unwrap_err();
    assert!(matches!(error, ExportError::UnsafePath));
    assert!(names(parent.path()).is_empty());
}

#[test]
fn the_folder_name_must_be_one_plain_name() {
    let parent = TempDir::new().unwrap();
    for bad in ["a/b", "..", "/abs", ""] {
        let error = FilesystemExporter::new()
            .write(parent.path(), &bundle(bad, &[("a.md", "x")]))
            .unwrap_err();
        assert!(
            matches!(error, ExportError::UnsafePath),
            "{bad:?}: {error:?}"
        );
    }
    assert!(names(parent.path()).is_empty());
}

// --------------------------------------------------------------- backup

fn file_store(dir: &Path) -> SqliteStore {
    SqliteStore::open(&dir.join("live").join("devledger.db")).unwrap()
}

#[test]
fn a_backup_of_a_live_database_opens_with_all_the_data() {
    let work = TempDir::new().unwrap();
    let store = file_store(work.path());
    seed(&store);
    let target = TempDir::new().unwrap();

    let copy = store.back_up(target.path(), "backup.sqlite3").unwrap();

    assert_eq!(copy, target.path().join("backup.sqlite3"));
    assert_eq!(
        names(target.path()),
        ["backup.sqlite3"],
        "no sidecar or partial files"
    );
    assert_eq!(fs::metadata(&copy).unwrap().permissions().mode() & 0o077, 0);

    // A backup is one self-contained file: it must not need a write-ahead log.
    let raw = rusqlite::Connection::open(&copy).unwrap();
    let mode: String = raw
        .query_row("PRAGMA journal_mode", [], |row| row.get(0))
        .unwrap();
    assert_eq!(mode, "delete");
    drop(raw);

    let restored = SqliteStore::open(&copy).unwrap();
    assert_eq!(restored.schema_version().unwrap(), SCHEMA_VERSION);
    assert_eq!(restored.snapshot().unwrap(), store.snapshot().unwrap());
    // Opening the copy must not have needed to repair or migrate anything.
    assert_eq!(restored.snapshot().unwrap().journal_entries.len(), 1);
}

#[test]
fn the_backup_contains_changes_still_in_the_write_ahead_log() {
    let work = TempDir::new().unwrap();
    let store = file_store(work.path());
    seed(&store);
    // Written after the last checkpoint: only the live connection sees it
    // unless the copy goes through SQLite.
    let late = JournalEntry::create(
        &EntryInput {
            title: "Late".to_owned(),
            ..EntryInput::default()
        },
        at(99),
    )
    .unwrap();
    store.insert_entry(&late).unwrap();
    let target = TempDir::new().unwrap();
    let copy = store.back_up(target.path(), "b.sqlite3").unwrap();
    let titles: Vec<String> = SqliteStore::open(&copy)
        .unwrap()
        .list_entries()
        .unwrap()
        .iter()
        .map(|e| e.title.as_str().to_owned())
        .collect();
    assert!(titles.contains(&"Late".to_owned()), "{titles:?}");
}

#[test]
fn an_in_memory_database_can_be_backed_up_too() {
    let store = SqliteStore::open_in_memory().unwrap();
    seed(&store);
    let target = TempDir::new().unwrap();
    let copy = store.back_up(target.path(), "m.sqlite3").unwrap();
    assert_eq!(
        SqliteStore::open(&copy).unwrap().snapshot().unwrap(),
        store.snapshot().unwrap()
    );
}

#[test]
fn a_backup_never_replaces_an_existing_file() {
    let work = TempDir::new().unwrap();
    let store = file_store(work.path());
    seed(&store);
    let target = TempDir::new().unwrap();
    fs::write(target.path().join("b.sqlite3"), "older backup").unwrap();

    let copy = store.back_up(target.path(), "b.sqlite3").unwrap();

    assert_eq!(copy, target.path().join("b-2.sqlite3"));
    assert_eq!(
        fs::read_to_string(target.path().join("b.sqlite3")).unwrap(),
        "older backup"
    );
    assert_eq!(names(target.path()), ["b-2.sqlite3", "b.sqlite3"]);
}

#[test]
fn a_backup_needs_an_existing_folder_and_a_plain_name() {
    let work = TempDir::new().unwrap();
    let store = file_store(work.path());
    let target = TempDir::new().unwrap();
    assert!(matches!(
        store.back_up(&target.path().join("missing"), "b.sqlite3"),
        Err(ExportError::NotAFolder)
    ));
    for bad in ["", "../b.sqlite3", "a/b", "a\\b"] {
        assert!(
            matches!(
                store.back_up(target.path(), bad),
                Err(ExportError::UnsafePath)
            ),
            "{bad:?}"
        );
    }
    assert!(names(target.path()).is_empty());
}

#[test]
fn a_copy_that_fails_its_check_is_discarded_completely() {
    let work = TempDir::new().unwrap();
    let store = file_store(work.path());
    seed(&store);
    // Make the live database report an unexpected schema version, which the
    // copy then carries: the check must reject it.
    let other = rusqlite::Connection::open(work.path().join("live").join("devledger.db")).unwrap();
    other.pragma_update(None, "user_version", 3).unwrap();
    drop(other);

    let target = TempDir::new().unwrap();
    let error = store.back_up(target.path(), "b.sqlite3").unwrap_err();

    assert!(matches!(error, ExportError::BackupInvalid), "{error:?}");
    assert!(
        names(target.path()).is_empty(),
        "{:?}",
        names(target.path())
    );
}

#[test]
fn backing_up_while_another_thread_writes_gives_a_consistent_copy() {
    let work = TempDir::new().unwrap();
    let store = Arc::new(file_store(work.path()));
    seed(&store);
    let writer = {
        let store = Arc::clone(&store);
        std::thread::spawn(move || {
            for n in 0..150 {
                let entry = JournalEntry::create(
                    &EntryInput {
                        title: format!("Busy {n}"),
                        ..EntryInput::default()
                    },
                    at(1_000 + n),
                )
                .unwrap();
                store.insert_entry(&entry).unwrap();
            }
        })
    };
    let target = TempDir::new().unwrap();
    let copy = store.back_up(target.path(), "busy.sqlite3").unwrap();
    writer.join().unwrap();

    let restored = SqliteStore::open(&copy).unwrap();
    let count = restored.list_entries().unwrap().len();
    assert!((1..=151).contains(&count), "{count}");
    assert_eq!(store.list_entries().unwrap().len(), 151);
}

#[test]
fn a_copy_with_inconsistent_data_is_discarded_completely() {
    let work = TempDir::new().unwrap();
    let store = file_store(work.path());
    seed(&store);
    // Store a row that breaks a CHECK constraint, as a damaged database could
    // hold. SQLite's integrity check reports it, so the copy must be refused.
    let other = rusqlite::Connection::open(work.path().join("live").join("devledger.db")).unwrap();
    other
        .pragma_update(None, "ignore_check_constraints", true)
        .unwrap();
    other
        .execute(
            "INSERT INTO next_actions (id, title, description, created_at, updated_at) \
             VALUES ('x', '', '', 1, 1)",
            [],
        )
        .unwrap();
    drop(other);

    let target = TempDir::new().unwrap();
    let error = store.back_up(target.path(), "b.sqlite3").unwrap_err();

    assert!(matches!(error, ExportError::BackupInvalid), "{error:?}");
    assert!(
        names(target.path()).is_empty(),
        "{:?}",
        names(target.path())
    );
}

// ---------------------------------------------------------- end to end

/// The relative targets of every Markdown link in `text`.
fn link_targets(text: &str) -> Vec<String> {
    let mut targets = Vec::new();
    let mut rest = text;
    while let Some(start) = rest.find("](") {
        rest = &rest[start + 2..];
        if let Some(end) = rest.find(')') {
            targets.push(rest[..end].to_owned());
            rest = &rest[end..];
        }
    }
    targets
}

fn decode(path: &str) -> String {
    let bytes = path.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            out.push(u8::from_str_radix(&path[i + 1..i + 3], 16).unwrap());
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).unwrap()
}

fn walk(dir: &Path, found: &mut Vec<std::path::PathBuf>) {
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            walk(&path, found);
        } else {
            found.push(path);
        }
    }
}

#[test]
fn a_real_export_is_complete_and_every_link_in_it_leads_to_a_file() {
    use devledger_application::export::ExportService;
    use devledger_infrastructure::clock::SystemClock;

    let work = TempDir::new().unwrap();
    let store = Arc::new(file_store(work.path()));
    seed(&store);
    let service = ExportService::new(
        store.clone(),
        Arc::new(FilesystemExporter::new()),
        store.clone(),
        Arc::new(SystemClock),
        "test",
    );
    let target = TempDir::new().unwrap();

    let report = service.export_notes(target.path()).unwrap();

    assert!(report.folder.starts_with(target.path()));
    assert_eq!(
        (
            report.projects,
            report.journal_entries,
            report.decisions,
            report.next_actions
        ),
        (2, 1, 1, 1)
    );
    let mut files = Vec::new();
    walk(&report.folder, &mut files);
    assert_eq!(files.len(), report.files);

    let manifest: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(report.folder.join("manifest.json")).unwrap())
            .unwrap();
    assert_eq!(manifest["counts"]["decisions"], 1);

    let mut checked = 0;
    for file in files
        .iter()
        .filter(|f| f.extension().is_some_and(|e| e == "md"))
    {
        let text = fs::read_to_string(file).unwrap();
        for target in link_targets(&text) {
            if target.starts_with("http") {
                continue;
            }
            let resolved = file.parent().unwrap().join(decode(&target));
            assert!(
                resolved.exists(),
                "{} links to missing {target}",
                file.display()
            );
            checked += 1;
        }
    }
    // The decision links to its journal entry, and the action to both.
    assert!(checked >= 3, "only {checked} links were found");
}
