use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use devledger_domain::common::Timestamp;
use devledger_domain::decisions::{Decision, DecisionInput, DecisionNumber, DecisionStatus};
use devledger_domain::journal::{EntryInput, FollowUp, JournalEntry};
use devledger_domain::next_actions::{ActionStatus, NextAction, NextActionInput};
use devledger_domain::projects::{Project, ProjectName};
use devledger_domain::repositories::{Provider, RemoteRepository, Repository, RepositoryName};

use super::civil::Civil;
use super::names::{escape_markdown, folder_names, link_path, relative_link, short_id, slug};
use super::{ExportService, backup_file_name, build_bundle};
use crate::error::ApplicationError;
use crate::ports::{
    DatabaseBackup, ExportBundle, ExportError, ExportSnapshot, ExportStore, ExportWriter,
    StoreError,
};
use crate::testing::ManualClock;

const T0: i64 = 1_700_000_000_000; // 2023-11-14T22:13:20Z
const DAY: i64 = 86_400_000;

fn at(millis: i64) -> Timestamp {
    Timestamp::from_unix_millis(millis)
}

// ---------------------------------------------------------------- dates

#[test]
fn civil_dates_match_known_instants() {
    let cases = [
        (0, "1970-01-01T00:00:00.000Z"),
        (T0, "2023-11-14T22:13:20.000Z"),
        (1_709_208_000_000, "2024-02-29T12:00:00.000Z"),
        (951_782_400_000, "2000-02-29T00:00:00.000Z"),
        (4_107_542_400_000, "2100-03-01T00:00:00.000Z"),
        (-1, "1969-12-31T23:59:59.999Z"),
    ];
    for (millis, expected) in cases {
        assert_eq!(
            Civil::from_timestamp(at(millis)).iso(),
            expected,
            "{millis}"
        );
    }
}

#[test]
fn civil_text_forms() {
    let civil = Civil::from_timestamp(at(T0));
    assert_eq!(civil.date(), "2023-11-14");
    assert_eq!(civil.readable(), "2023-11-14 22:13:20 UTC");
    assert_eq!(civil.compact(), "20231114-221320");
    assert_eq!(
        backup_file_name(at(T0)),
        "devledger-backup-20231114-221320.sqlite3"
    );
}

// ---------------------------------------------------------------- names

#[test]
fn slugs_are_safe_file_name_parts() {
    assert_eq!(
        slug("Use SQLite, not Postgres!", "x"),
        "use-sqlite-not-postgres"
    );
    assert_eq!(slug("../../etc/passwd", "x"), "etc-passwd");
    assert_eq!(slug("Version 2 plan", "x"), "version-2-plan");
    assert_eq!(slug("..", "fallback"), "fallback");
    assert_eq!(slug("   ", "fallback"), "fallback");
    assert_eq!(slug("Rättelse av åäö", "x"), "rättelse-av-åäö");
    assert_eq!(slug("a/b\\c\0d", "x"), "a-b-c-d");
    let long = slug(&"word ".repeat(40), "x");
    assert!(long.chars().count() <= 50);
    assert!(!long.ends_with('-'));
}

#[test]
fn short_ids_are_the_last_eight_characters() {
    assert_eq!(
        short_id(&"0192a3b4-c5d6-7e8f-9a0b-1c2d3e4f5a6b"),
        "3e4f5a6b"
    );
    assert_eq!(short_id(&"abc"), "abc");
}

#[test]
fn shared_folder_names_get_ids_and_unique_ones_do_not() {
    let items = [
        ("a-1111aaaa", "alpha".to_owned()),
        ("b-2222bbbb", "alpha".to_owned()),
        ("c-3333cccc", "beta".to_owned()),
    ];
    let names = folder_names(&items);
    assert_eq!(names["a-1111aaaa"], "alpha-1111aaaa");
    assert_eq!(names["b-2222bbbb"], "alpha-2222bbbb");
    assert_eq!(names["c-3333cccc"], "beta");
}

#[test]
fn links_between_files_are_relative_and_encoded() {
    assert_eq!(
        relative_link("decisions/p/ADR-0001-a.md", "journal/2023-x.md"),
        "../../journal/2023-x.md"
    );
    assert_eq!(
        relative_link("decisions/p/ADR-0001-a.md", "decisions/p/ADR-0002-b.md"),
        "ADR-0002-b.md"
    );
    assert_eq!(
        relative_link("next-actions/p.md", "decisions/p/ADR-0001-a.md"),
        "../decisions/p/ADR-0001-a.md"
    );
    assert_eq!(
        link_path("journal/å b(1).md"),
        "journal/%C3%A5%20b%281%29.md"
    );
}

#[test]
fn markdown_in_titles_is_made_inert() {
    let escaped = escape_markdown("[click](http://evil) *bold* <b>x</b> a_b `c` | & ~");
    for risky in ['[', '*', '<', '`', '|', '&', '~', '_'] {
        for (index, ch) in escaped.char_indices() {
            if ch == risky {
                assert_eq!(
                    &escaped[..index].chars().last(),
                    &Some('\\'),
                    "{risky} in {escaped}"
                );
            }
        }
    }
    assert_eq!(escape_markdown("two\nlines\tx"), "two lines x");
}

// ------------------------------------------------------------- fixtures

struct Fixture {
    snapshot: ExportSnapshot,
    project_a: Project,
    project_b: Project,
    repository: Repository,
    first_entry: JournalEntry,
    second_entry: JournalEntry,
    new_decision: Decision,
}

fn project(name: &str, description: &str, now: i64) -> Project {
    Project::new(ProjectName::new(name).unwrap(), description, at(now))
}

fn entry(input: &EntryInput, now: i64) -> JournalEntry {
    JournalEntry::create(input, at(now)).unwrap()
}

#[allow(
    clippy::too_many_lines,
    reason = "one fixture builds the whole scenario"
)]
fn fixture() -> Fixture {
    let mut project_a = project("Dev Ledger", "The app", T0);
    let project_b = project("Dev Ledger", "A second project with the same name", T0 + 1);
    let mut archived = project("Old & Done", "", T0 + 2);
    archived.archived_at = Some(at(T0 + DAY));
    project_a.updated_at = at(T0 + 5);

    let mut repository =
        Repository::new_local(RepositoryName::new("devledger").unwrap(), "", at(T0));
    repository.remote = Some(RemoteRepository {
        provider: Provider::GitHub,
        remote_id: Some("42".to_owned()),
        owner: "acme".to_owned(),
        url: Some("https://github.com/acme/devledger".to_owned()),
        visibility: None,
        default_branch: None,
        last_synced_at: None,
        details: None,
    });
    let unreferenced =
        Repository::new_local(RepositoryName::new("never-mentioned").unwrap(), "", at(T0));

    let first_entry = entry(
        &EntryInput {
            title: "Why \"quotes\" and: colons # matter".to_owned(),
            body: "Body with `code`\n\n---\n\n# Heading\n<script>alert(1)</script>".to_owned(),
            project: Some(project_a.id),
            repository: Some(repository.id),
            branch: Some("feature/export".to_owned()),
            commit: Some("abc1234".to_owned()),
            tags: vec!["Bug Fix".to_owned(), "export".to_owned()],
            follow_up: FollowUp::Open,
        },
        T0 + DAY,
    );
    let second_entry = entry(
        &EntryInput {
            title: "../../etc/passwd".to_owned(),
            body: String::new(),
            ..EntryInput::default()
        },
        T0 + 2 * DAY,
    );

    let decision_input = DecisionInput {
        title: "Use SQLite [really]".to_owned(),
        context: "Need local storage.".to_owned(),
        decision: "SQLite.".to_owned(),
        rationale: String::new(),
        alternatives: "Files.".to_owned(),
        consequences: "One file.".to_owned(),
        status: DecisionStatus::Accepted,
        project: Some(project_a.id),
        repository: Some(repository.id),
        superseded_by: None,
        related_entries: vec![first_entry.id],
    };
    let mut new_decision = Decision::create(
        &decision_input,
        DecisionNumber::new(2).unwrap(),
        at(T0 + 3 * DAY),
    )
    .unwrap();
    let mut old_decision = Decision::create(
        &DecisionInput {
            title: "Old way".to_owned(),
            status: DecisionStatus::Superseded,
            superseded_by: Some(new_decision.id),
            related_entries: Vec::new(),
            repository: None,
            ..decision_input
        },
        DecisionNumber::new(1).unwrap(),
        at(T0 + DAY),
    )
    .unwrap();
    old_decision.superseded_by = Some(new_decision.id);
    new_decision.updated_at = at(T0 + 4 * DAY);

    let open_action = NextAction::create(
        &NextActionInput {
            title: "[Fix](http://evil) the *thing*".to_owned(),
            description: "Step 1\n```\nnot a fence end\n```\n- [ ] not an item".to_owned(),
            project: Some(project_a.id),
            repository: Some(repository.id),
            journal_entry: Some(first_entry.id),
            decision: Some(new_decision.id),
            task: None,
            status: ActionStatus::Open,
        },
        at(T0 + 5 * DAY),
    )
    .unwrap();
    let done_action = NextAction::create(
        &NextActionInput {
            title: "Already finished".to_owned(),
            status: ActionStatus::Done,
            project: Some(project_a.id),
            ..NextActionInput::default()
        },
        at(T0 + 6 * DAY),
    )
    .unwrap();
    let loose_action = NextAction::create(
        &NextActionInput {
            title: "Belongs nowhere".to_owned(),
            ..NextActionInput::default()
        },
        at(T0 + 7 * DAY),
    )
    .unwrap();

    let snapshot = ExportSnapshot {
        projects: vec![project_a.clone(), project_b.clone(), archived],
        repositories: vec![repository.clone(), unreferenced],
        journal_entries: vec![second_entry.clone(), first_entry.clone()],
        decisions: vec![new_decision.clone(), old_decision],
        next_actions: vec![open_action, done_action, loose_action],
    };
    Fixture {
        snapshot,
        project_a,
        project_b,
        repository,
        first_entry,
        second_entry,
        new_decision,
    }
}

fn bundle_of(snapshot: &ExportSnapshot) -> ExportBundle {
    build_bundle(snapshot, at(T0 + 10 * DAY), "9.9.9")
}

fn file<'a>(bundle: &'a ExportBundle, path: &str) -> &'a str {
    let found = bundle
        .files
        .iter()
        .find(|f| f.path == path)
        .unwrap_or_else(|| panic!("no {path} in {:?}", paths(bundle)));
    std::str::from_utf8(&found.contents).unwrap()
}

fn paths(bundle: &ExportBundle) -> Vec<&str> {
    bundle.files.iter().map(|f| f.path.as_str()).collect()
}

fn path_of(bundle: &ExportBundle, prefix: &str) -> String {
    let matching: Vec<_> = paths(bundle)
        .into_iter()
        .filter(|p| p.starts_with(prefix))
        .collect();
    assert_eq!(matching.len(), 1, "{prefix}: {matching:?}");
    matching[0].to_owned()
}

// --------------------------------------------------------------- bundle

#[test]
fn the_index_is_first_the_manifest_last_and_the_folder_is_named_by_time() {
    let bundle = bundle_of(&fixture().snapshot);
    let all = paths(&bundle);
    assert_eq!(all.first(), Some(&"README.md"));
    assert_eq!(all.last(), Some(&"manifest.json"));
    assert_eq!(bundle.folder_name, "devledger-export-20231124-221320");
}

#[test]
fn every_path_is_a_plain_relative_name_even_for_hostile_titles() {
    let bundle = bundle_of(&fixture().snapshot);
    let mut seen = std::collections::HashSet::new();
    for path in paths(&bundle) {
        assert!(!path.starts_with('/'), "{path}");
        assert!(!path.contains('\\'), "{path}");
        assert!(!path.contains("//"), "{path}");
        assert!(
            path.split('/')
                .all(|p| !p.is_empty() && p != "." && p != ".."),
            "{path}"
        );
        assert!(seen.insert(path), "duplicate {path}");
    }
    assert!(
        paths(&bundle).iter().any(|p| p.contains("etc-passwd")),
        "{:?}",
        paths(&bundle)
    );
}

#[test]
fn building_twice_gives_identical_files() {
    let data = fixture();
    assert_eq!(bundle_of(&data.snapshot), bundle_of(&data.snapshot));
}

#[test]
fn an_empty_snapshot_still_gives_an_index_and_a_manifest() {
    let bundle = bundle_of(&ExportSnapshot::default());
    assert_eq!(paths(&bundle), ["README.md", "manifest.json"]);
    let manifest: serde_json::Value = serde_json::from_str(file(&bundle, "manifest.json")).unwrap();
    assert_eq!(manifest["counts"]["journal_entries"], 0);
}

#[test]
fn journal_files_carry_metadata_and_the_body_exactly() {
    let data = fixture();
    let bundle = bundle_of(&data.snapshot);
    let path = path_of(&bundle, "journal/2023-11-15-");
    assert!(
        path.ends_with(&format!("-{}.md", short_id(&data.first_entry.id))),
        "{path}"
    );
    let text = file(&bundle, &path);

    assert!(text.starts_with("---\ntitle: \"Why \\\"quotes\\\" and: colons # matter\"\n"));
    assert!(text.contains(&format!("id: \"{}\"", data.first_entry.id)));
    assert!(text.contains("created: 2023-11-15T22:13:20.000Z"));
    assert!(text.contains("project: \"Dev Ledger\""));
    assert!(text.contains("repository: \"acme/devledger\""));
    assert!(text.contains("branch: \"feature/export\""));
    assert!(text.contains("commit: \"abc1234\""));
    assert!(text.contains("follow_up: open"));
    assert!(text.contains("tags: [\"bug-fix\", \"export\"]"));
    // The body is the person's own Markdown and is not altered.
    assert!(text.ends_with("<script>alert(1)</script>\n"));
    assert!(text.contains("Body with `code`\n\n---\n\n# Heading\n"));
    // The heading is escaped, because the export wrote it.
    assert!(text.contains("# Why \"quotes\" and: colons # matter\n"));
}

#[test]
fn optional_journal_fields_are_left_out_when_absent() {
    let data = fixture();
    let bundle = bundle_of(&data.snapshot);
    let path = path_of(&bundle, "journal/2023-11-16-");
    let text = file(&bundle, &path);
    for key in [
        "project:",
        "repository:",
        "branch:",
        "commit:",
        "follow_up:",
        "tags:",
    ] {
        assert!(!text.contains(key), "{key} in {text}");
    }
    assert!(text.ends_with("# ../../etc/passwd\n\n"), "{text:?}");
    assert!(text.contains(&format!("id: \"{}\"", data.second_entry.id)));
}

#[test]
fn decision_files_hold_number_status_five_texts_and_links() {
    let data = fixture();
    let bundle = bundle_of(&data.snapshot);
    // Two projects share a name, so their folders carry an id.
    let project_dir = format!("dev-ledger-{}", short_id(&data.project_a.id));
    let new_path = format!("decisions/{project_dir}/ADR-0002-use-sqlite-really.md");
    let old_path = format!("decisions/{project_dir}/ADR-0001-old-way.md");
    let new_text = file(&bundle, &new_path);
    let old_text = file(&bundle, &old_path);

    assert!(new_text.contains("adr: 2\n"));
    assert!(new_text.contains("status: accepted\n"));
    assert!(new_text.contains("# ADR 2: Use SQLite \\[really\\]"));
    for heading in [
        "## Context",
        "## Decision",
        "## Rationale",
        "## Alternatives considered",
        "## Consequences",
    ] {
        assert!(new_text.contains(heading), "{heading}");
    }
    assert!(new_text.contains("## Rationale\n\n_Not recorded._\n"));
    assert!(new_text.contains("## Context\n\nNeed local storage.\n"));
    // Related journal entry: relative, percent-encoded link.
    assert!(new_text.contains("## Related journal entries"));
    assert!(
        new_text.contains("](../../journal/2023-11-15-"),
        "{new_text}"
    );

    assert!(old_text.contains("superseded_by: 2\n"));
    assert!(old_text.contains("**Status:** superseded — replaced by [ADR 2: Use SQLite \\[really\\]](ADR-0002-use-sqlite-really.md)"), "{old_text}");
    assert!(!old_text.contains("Related journal entries"));
}

#[test]
fn projects_with_the_same_name_get_separate_folders() {
    let data = fixture();
    let bundle = bundle_of(&data.snapshot);
    let manifest: serde_json::Value = serde_json::from_str(file(&bundle, "manifest.json")).unwrap();
    let folders: Vec<&str> = manifest["projects"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["folder"].as_str().unwrap())
        .collect();
    assert_eq!(folders.len(), 3);
    assert!(folders.contains(&format!("dev-ledger-{}", short_id(&data.project_a.id)).as_str()));
    assert!(folders.contains(&format!("dev-ledger-{}", short_id(&data.project_b.id)).as_str()));
    assert!(folders.contains(&"old-done"));
}

#[test]
fn next_actions_become_checklists_grouped_by_project() {
    let data = fixture();
    let bundle = bundle_of(&data.snapshot);
    let path = format!(
        "next-actions/dev-ledger-{}.md",
        short_id(&data.project_a.id)
    );
    let text = file(&bundle, &path);

    let open_at = text.find("## Open").unwrap();
    let done_at = text.find("## Done").unwrap();
    assert!(open_at < done_at);
    let open_item = text.find("- [ ] \\[Fix\\]").unwrap();
    let done_item = text.find("- [x] Already finished").unwrap();
    assert!(
        open_at < open_item && open_item < done_at,
        "open items sit under Open"
    );
    assert!(done_at < done_item, "done items sit under Done");
    assert!(
        text.contains("- [ ] \\[Fix\\](http://evil) the \\*thing\\*\n"),
        "{text}"
    );
    assert!(text.contains("- [x] Already finished\n"));
    assert!(text.contains("Done 2023-11-20"));
    assert!(text.contains("Added 2023-11-19"));
    assert!(text.contains("Repository: acme/devledger"));
    assert!(
        text.contains("From [ADR 2: Use SQLite \\[really\\]](../decisions/"),
        "{text}"
    );
    assert!(
        text.contains("From [Why \"quotes\" and: colons # matter](../journal/"),
        "{text}"
    );
    // The description is kept exactly, in a fence longer than any backtick run in it.
    assert!(
        text.contains(
            "  ````text\n  Step 1\n  ```\n  not a fence end\n  ```\n  - [ ] not an item\n  ````\n"
        ),
        "{text}"
    );

    let loose = file(&bundle, "next-actions/_no-project.md");
    assert!(loose.contains("# Next actions: No project"));
    assert!(loose.contains("- [ ] Belongs nowhere"));
}

#[test]
fn the_manifest_describes_every_record_and_only_referenced_repositories() {
    let data = fixture();
    let bundle = bundle_of(&data.snapshot);
    let manifest: serde_json::Value = serde_json::from_str(file(&bundle, "manifest.json")).unwrap();

    assert_eq!(manifest["format"], "devledger-export");
    assert_eq!(manifest["format_version"], 1);
    assert_eq!(manifest["application_version"], "9.9.9");
    assert_eq!(manifest["exported_at"], "2023-11-24T22:13:20.000Z");
    let counts = &manifest["counts"];
    assert_eq!(counts["projects"], 3);
    assert_eq!(counts["repositories"], 1);
    assert_eq!(counts["journal_entries"], 2);
    assert_eq!(counts["decisions"], 2);
    assert_eq!(counts["next_actions"], 3);

    let repositories = manifest["repositories"].as_array().unwrap();
    assert_eq!(repositories.len(), 1);
    assert_eq!(repositories[0]["id"], data.repository.id.to_string());
    assert_eq!(repositories[0]["owner"], "acme");
    assert!(repositories[0].get("url").is_none(), "no provider cache");

    let old = manifest["decisions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|d| d["number"] == 1)
        .unwrap();
    assert_eq!(old["superseded_by"], data.new_decision.id.to_string());
    assert_eq!(old["status"], "superseded");

    let actions = manifest["next_actions"].as_array().unwrap();
    let open = actions
        .iter()
        .find(|a| a["title"].as_str().unwrap().contains("Fix"))
        .unwrap();
    assert_eq!(open["status"], "open");
    assert_eq!(open["decision"], data.new_decision.id.to_string());
    assert_eq!(open["journal_entry"], data.first_entry.id.to_string());
    assert!(
        open["description"]
            .as_str()
            .unwrap()
            .contains("not a fence end")
    );
    let done = actions
        .iter()
        .find(|a| a["title"] == "Already finished")
        .unwrap();
    assert_eq!(done["status"], "done");
    assert!(done["completed_at"].is_string());

    let archived = manifest["projects"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["name"] == "Old & Done")
        .unwrap();
    assert!(archived["archived_at"].is_string());
}

#[test]
fn files_named_in_the_manifest_exist_in_the_bundle() {
    let bundle = bundle_of(&fixture().snapshot);
    let manifest: serde_json::Value = serde_json::from_str(file(&bundle, "manifest.json")).unwrap();
    for list in ["journal_entries", "decisions", "next_actions"] {
        for record in manifest[list].as_array().unwrap() {
            let name = record["file"].as_str().unwrap();
            assert!(paths(&bundle).contains(&name), "{name} missing");
        }
    }
}

#[test]
fn references_to_records_missing_from_the_snapshot_are_dropped() {
    let mut data = fixture();
    // Simulate a link that points at something that is not in the export.
    data.snapshot
        .journal_entries
        .retain(|e| e.id != data.first_entry.id);
    let bundle = bundle_of(&data.snapshot);
    let manifest: serde_json::Value = serde_json::from_str(file(&bundle, "manifest.json")).unwrap();
    for decision in manifest["decisions"].as_array().unwrap() {
        assert_eq!(
            decision["related_journal_entries"]
                .as_array()
                .unwrap()
                .len(),
            0
        );
    }
    for action in manifest["next_actions"].as_array().unwrap() {
        assert!(action.get("journal_entry").is_none());
    }
    let path = format!(
        "decisions/dev-ledger-{}/ADR-0002-use-sqlite-really.md",
        short_id(&data.project_a.id)
    );
    assert!(!file(&bundle, &path).contains("Related journal entries"));
}

#[test]
fn the_index_lists_counts_and_projects() {
    let data = fixture();
    let readme = file(&bundle_of(&data.snapshot), "README.md").to_owned();
    assert!(readme.contains("Exported 2023-11-24 22:13:20 UTC by DevLedger 9.9.9."));
    assert!(readme.contains("- 2 journal entries"));
    assert!(readme.contains("- 3 next actions, 2 open"));
    assert!(readme.contains("Old \\& Done (archived)"), "{readme}");
}

// -------------------------------------------------------------- service

#[derive(Default)]
struct Fakes {
    written: Mutex<Vec<(PathBuf, ExportBundle)>>,
    backed_up: Mutex<Vec<(PathBuf, String)>>,
}

struct FakeStore(Result<ExportSnapshot, ()>);

impl ExportStore for FakeStore {
    fn snapshot(&self) -> Result<ExportSnapshot, StoreError> {
        self.0
            .clone()
            .map_err(|()| StoreError::NotFound { entity: "x" })
    }
}

struct FakeWriter(Arc<Fakes>, bool);

impl ExportWriter for FakeWriter {
    fn write(&self, parent: &Path, bundle: &ExportBundle) -> Result<PathBuf, ExportError> {
        if self.1 {
            return Err(ExportError::NamesTaken);
        }
        self.0
            .written
            .lock()
            .unwrap()
            .push((parent.to_path_buf(), bundle.clone()));
        Ok(parent.join(&bundle.folder_name))
    }
}

struct FakeBackup(Arc<Fakes>);

impl DatabaseBackup for FakeBackup {
    fn back_up(&self, folder: &Path, file_name: &str) -> Result<PathBuf, ExportError> {
        self.0
            .backed_up
            .lock()
            .unwrap()
            .push((folder.to_path_buf(), file_name.to_owned()));
        Ok(folder.join(file_name))
    }
}

fn service(
    snapshot: Result<ExportSnapshot, ()>,
    writer_fails: bool,
) -> (ExportService, Arc<Fakes>) {
    let fakes = Arc::new(Fakes::default());
    let service = ExportService::new(
        Arc::new(FakeStore(snapshot)),
        Arc::new(FakeWriter(fakes.clone(), writer_fails)),
        Arc::new(FakeBackup(fakes.clone())),
        Arc::new(ManualClock::at(T0)),
        "1.2.3",
    );
    (service, fakes)
}

#[test]
fn exporting_writes_the_bundle_and_reports_counts() {
    let (service, fakes) = service(Ok(fixture().snapshot), false);
    let report = service.export_notes(Path::new("/chosen")).unwrap();
    assert_eq!(
        report.folder,
        Path::new("/chosen/devledger-export-20231114-221320")
    );
    assert_eq!(
        (
            report.projects,
            report.journal_entries,
            report.decisions,
            report.next_actions
        ),
        (3, 2, 2, 3)
    );
    let written = fakes.written.lock().unwrap();
    assert_eq!(written.len(), 1);
    assert_eq!(written[0].0, Path::new("/chosen"));
    assert_eq!(report.files, written[0].1.files.len());
    assert!(file(&written[0].1, "manifest.json").contains("\"application_version\": \"1.2.3\""));
}

#[test]
fn a_failed_read_writes_nothing() {
    let (service, fakes) = service(Err(()), false);
    assert!(service.export_notes(Path::new("/chosen")).is_err());
    assert!(fakes.written.lock().unwrap().is_empty());
}

#[test]
fn a_failed_write_is_reported() {
    let (service, _) = service(Ok(ExportSnapshot::default()), true);
    let error = service.export_notes(Path::new("/chosen")).unwrap_err();
    assert!(matches!(
        error,
        ApplicationError::Export(ExportError::NamesTaken)
    ));
}

#[test]
fn a_backup_is_named_after_the_clock_and_goes_to_the_chosen_folder() {
    let (service, fakes) = service(Ok(ExportSnapshot::default()), false);
    let report = service.back_up_database(Path::new("/chosen")).unwrap();
    assert_eq!(
        report.file,
        Path::new("/chosen/devledger-backup-20231114-221320.sqlite3")
    );
    let calls = fakes.backed_up.lock().unwrap();
    assert_eq!(
        calls.as_slice(),
        [(
            PathBuf::from("/chosen"),
            "devledger-backup-20231114-221320.sqlite3".to_owned()
        )]
    );
}

#[test]
fn a_repository_is_listed_when_any_kind_of_note_refers_to_it() {
    let data = fixture();
    let local = |name: &str| Repository::new_local(RepositoryName::new(name).unwrap(), "", at(T0));
    let (by_entry, by_decision, by_action, by_nobody) = (
        local("by-entry"),
        local("by-decision"),
        local("by-action"),
        local("by-nobody"),
    );

    let mut snapshot = ExportSnapshot {
        projects: vec![data.project_a.clone()],
        repositories: vec![
            by_entry.clone(),
            by_decision.clone(),
            by_action.clone(),
            by_nobody,
        ],
        ..ExportSnapshot::default()
    };
    snapshot.journal_entries.push(entry(
        &EntryInput {
            title: "e".to_owned(),
            repository: Some(by_entry.id),
            ..EntryInput::default()
        },
        T0,
    ));
    snapshot.decisions.push(
        Decision::create(
            &DecisionInput {
                title: "d".to_owned(),
                project: Some(data.project_a.id),
                repository: Some(by_decision.id),
                ..DecisionInput::default()
            },
            DecisionNumber::FIRST,
            at(T0),
        )
        .unwrap(),
    );
    snapshot.next_actions.push(
        NextAction::create(
            &NextActionInput {
                title: "a".to_owned(),
                repository: Some(by_action.id),
                ..NextActionInput::default()
            },
            at(T0),
        )
        .unwrap(),
    );

    let manifest: serde_json::Value =
        serde_json::from_str(file(&bundle_of(&snapshot), "manifest.json")).unwrap();
    let mut listed: Vec<&str> = manifest["repositories"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["name"].as_str().unwrap())
        .collect();
    listed.sort_unstable();
    assert_eq!(listed, ["by-action", "by-decision", "by-entry"]);
}

#[test]
fn a_record_naming_a_project_that_is_not_in_the_export_is_filed_under_no_project() {
    let data = fixture();
    let lost = NextAction::create(
        &NextActionInput {
            title: "Orphan".to_owned(),
            project: Some(data.project_b.id),
            ..NextActionInput::default()
        },
        at(T0),
    )
    .unwrap();
    let snapshot = ExportSnapshot {
        next_actions: vec![lost],
        ..ExportSnapshot::default()
    };
    let bundle = bundle_of(&snapshot);
    assert!(file(&bundle, "next-actions/_no-project.md").contains("- [ ] Orphan"));
    let manifest: serde_json::Value = serde_json::from_str(file(&bundle, "manifest.json")).unwrap();
    let action = &manifest["next_actions"][0];
    assert!(action.get("project").is_none());
    assert_eq!(action["file"], "next-actions/_no-project.md");
}
