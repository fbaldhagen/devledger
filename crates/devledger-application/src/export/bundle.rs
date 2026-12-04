//! Turns a snapshot of the data into the files of an export.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt::Write as _;

use devledger_domain::common::Timestamp;
use devledger_domain::next_actions::NextAction;
use devledger_domain::projects::ProjectId;
use devledger_domain::repositories::RepositoryId;

use super::civil::{Civil, iso};
use super::manifest::{
    ActionRecord, Counts, DecisionRecord, FORMAT, FORMAT_VERSION, JournalRecord, Manifest,
    ProjectRecord, RepositoryRecord,
};
use super::names::{escape_markdown, folder_names, link_path, short_id, slug};
use super::render::{self, Layout, repository_label};
use crate::ports::{ExportBundle, ExportFile, ExportSnapshot};

/// Folder and file stem for things that belong to no project. It starts with
/// an underscore, which a slug never does, so no project can take its name.
const NO_PROJECT_DIR: &str = "_no-project";
const NO_PROJECT_TITLE: &str = "No project";

/// Gives `wanted` back, or `wanted` with a number added if it is taken.
fn unique(taken: &mut HashSet<String>, wanted: String) -> String {
    if taken.insert(wanted.clone()) {
        return wanted;
    }
    let (stem, extension) = match wanted.rsplit_once('.') {
        Some((stem, extension)) => (stem.to_owned(), format!(".{extension}")),
        None => (wanted.clone(), String::new()),
    };
    (2..=u32::MAX)
        .map(|n| format!("{stem}-{n}{extension}"))
        .find(|candidate| taken.insert(candidate.clone()))
        .unwrap_or(wanted)
}

fn layout(snapshot: &ExportSnapshot) -> Layout<'_> {
    let mut taken = HashSet::new();

    let project_keys: Vec<(ProjectId, String)> = snapshot
        .projects
        .iter()
        .map(|p| (p.id, slug(p.name.as_str(), "project")))
        .collect();
    let project_dirs = folder_names(&project_keys);
    let project_names = snapshot
        .projects
        .iter()
        .map(|p| (p.id, p.name.as_str()))
        .collect();

    let mut entry_files = HashMap::new();
    for entry in &snapshot.journal_entries {
        let date = Civil::from_timestamp(entry.created_at).date();
        let name = format!(
            "journal/{date}-{}-{}.md",
            slug(entry.title.as_str(), "entry"),
            short_id(&entry.id)
        );
        entry_files.insert(entry.id, unique(&mut taken, name));
    }

    let mut decision_files = HashMap::new();
    for decision in &snapshot.decisions {
        let dir = project_dirs
            .get(&decision.project)
            .map_or(NO_PROJECT_DIR, String::as_str);
        let name = format!(
            "decisions/{dir}/ADR-{:04}-{}.md",
            decision.number.get(),
            slug(decision.title.as_str(), "decision")
        );
        decision_files.insert(decision.id, unique(&mut taken, name));
    }

    // Only repositories a note refers to are listed (no provider cache).
    let mut referenced = HashSet::new();
    referenced.extend(snapshot.journal_entries.iter().filter_map(|e| e.repository));
    referenced.extend(snapshot.decisions.iter().filter_map(|d| d.repository));
    referenced.extend(snapshot.next_actions.iter().filter_map(|a| a.repository));
    let repositories = snapshot
        .repositories
        .iter()
        .filter(|r| referenced.contains(&r.id))
        .map(|r| (r.id, repository_label(r)))
        .collect();

    Layout {
        project_names,
        project_dirs,
        entries: snapshot.journal_entries.iter().map(|e| (e.id, e)).collect(),
        entry_files,
        decisions: snapshot.decisions.iter().map(|d| (d.id, d)).collect(),
        decision_files,
        repositories,
    }
}

fn action_file(layout: &Layout<'_>, project: Option<ProjectId>) -> String {
    let dir = project
        .and_then(|id| layout.project_dirs.get(&id))
        .map_or(NO_PROJECT_DIR, String::as_str);
    format!("next-actions/{dir}.md")
}

fn text(value: &str) -> Vec<u8> {
    value.as_bytes().to_vec()
}

fn folder_name(exported_at: Timestamp) -> String {
    format!(
        "devledger-export-{}",
        Civil::from_timestamp(exported_at).compact()
    )
}

/// Builds every file of the export. Pure: the same snapshot and time always
/// give the same bundle.
#[must_use]
pub fn build_bundle(
    snapshot: &ExportSnapshot,
    exported_at: Timestamp,
    application_version: &str,
) -> ExportBundle {
    let layout = layout(snapshot);
    let mut files: Vec<ExportFile> = Vec::new();
    let mut push = |path: &str, contents: String| {
        files.push(ExportFile {
            path: path.to_owned(),
            contents: text(&contents),
        });
    };

    // Journal entries, oldest first so a folder listing reads as a history.
    let mut entries: Vec<_> = snapshot.journal_entries.iter().collect();
    entries.sort_by_key(|e| (e.created_at, e.id.to_string()));
    for entry in entries {
        let path = &layout.entry_files[&entry.id];
        push(path, render::journal_entry(entry, &layout));
    }

    let mut decisions: Vec<_> = snapshot.decisions.iter().collect();
    decisions.sort_by_key(|d| (d.project.to_string(), d.number));
    for decision in decisions {
        let path = &layout.decision_files[&decision.id];
        push(path, render::decision(decision, path, &layout));
    }

    // One checklist file per project, plus one for actions with no project.
    // The store's order (open oldest first, done newest first) is kept.
    let mut by_project: BTreeMap<String, (Option<ProjectId>, Vec<&NextAction>)> = BTreeMap::new();
    for action in &snapshot.next_actions {
        let path = action_file(
            &layout,
            action
                .project
                .filter(|p| layout.project_dirs.contains_key(p)),
        );
        let known = action
            .project
            .filter(|p| layout.project_dirs.contains_key(p));
        by_project
            .entry(path)
            .or_insert_with(|| (known, Vec::new()))
            .1
            .push(action);
    }
    for (path, (project, actions)) in &by_project {
        let title = layout.project_name(*project).unwrap_or(NO_PROJECT_TITLE);
        push(path, render::action_list(title, actions, path, &layout));
    }

    let manifest = manifest(snapshot, &layout, exported_at, application_version);
    let readme = readme(
        snapshot,
        &layout,
        &by_project,
        exported_at,
        application_version,
    );
    // The index goes first and the manifest last: a folder without a manifest
    // is known to be unfinished.
    files.insert(
        0,
        ExportFile {
            path: "README.md".to_owned(),
            contents: text(&readme),
        },
    );
    let mut json = serde_json::to_string_pretty(&manifest).unwrap_or_default();
    json.push('\n');
    files.push(ExportFile {
        path: "manifest.json".to_owned(),
        contents: text(&json),
    });

    ExportBundle {
        folder_name: folder_name(exported_at),
        files,
    }
}

/// A project reference that points at a project present in the export.
fn known_project(layout: &Layout<'_>, id: Option<ProjectId>) -> Option<ProjectId> {
    id.filter(|p| layout.project_dirs.contains_key(p))
}

fn known_repository(layout: &Layout<'_>, id: Option<RepositoryId>) -> Option<String> {
    id.filter(|r| layout.repositories.contains_key(r))
        .map(|r| r.to_string())
}

fn repository_records(snapshot: &ExportSnapshot, layout: &Layout<'_>) -> Vec<RepositoryRecord> {
    let mut records: Vec<RepositoryRecord> = snapshot
        .repositories
        .iter()
        .filter(|r| layout.repositories.contains_key(&r.id))
        .map(|r| RepositoryRecord {
            id: r.id.to_string(),
            name: r.name.as_str().to_owned(),
            provider: r.remote.as_ref().map(|x| x.provider.as_str().to_owned()),
            owner: r.remote.as_ref().map(|x| x.owner.clone()),
        })
        .collect();
    records.sort_by(|a, b| a.id.cmp(&b.id));
    records
}

fn project_records(snapshot: &ExportSnapshot, layout: &Layout<'_>) -> Vec<ProjectRecord> {
    snapshot
        .projects
        .iter()
        .map(|p| ProjectRecord {
            id: p.id.to_string(),
            name: p.name.as_str().to_owned(),
            description: p.description.clone(),
            created_at: iso(p.created_at),
            updated_at: iso(p.updated_at),
            archived_at: p.archived_at.map(iso),
            folder: layout.project_dirs[&p.id].clone(),
        })
        .collect()
}

fn journal_records(snapshot: &ExportSnapshot, layout: &Layout<'_>) -> Vec<JournalRecord> {
    snapshot
        .journal_entries
        .iter()
        .map(|e| JournalRecord {
            id: e.id.to_string(),
            file: layout.entry_files[&e.id].clone(),
            title: e.title.as_str().to_owned(),
            project: known_project(layout, e.project).map(|p| p.to_string()),
            repository: known_repository(layout, e.repository),
            branch: e.branch.as_ref().map(|b| b.as_str().to_owned()),
            commit: e.commit.as_ref().map(|c| c.as_str().to_owned()),
            tags: e.tags.iter().map(|t| t.as_str().to_owned()).collect(),
            follow_up: e.follow_up.as_str().to_owned(),
            created_at: iso(e.created_at),
            updated_at: iso(e.updated_at),
        })
        .collect()
}

fn decision_records(snapshot: &ExportSnapshot, layout: &Layout<'_>) -> Vec<DecisionRecord> {
    snapshot
        .decisions
        .iter()
        .map(|d| DecisionRecord {
            id: d.id.to_string(),
            file: layout.decision_files[&d.id].clone(),
            number: d.number.get(),
            title: d.title.as_str().to_owned(),
            status: d.status.as_str().to_owned(),
            project: d.project.to_string(),
            repository: known_repository(layout, d.repository),
            superseded_by: d
                .superseded_by
                .filter(|id| layout.decisions.contains_key(id))
                .map(|id| id.to_string()),
            related_journal_entries: d
                .related_entries
                .iter()
                .filter(|id| layout.entries.contains_key(id))
                .map(ToString::to_string)
                .collect(),
            created_at: iso(d.created_at),
            updated_at: iso(d.updated_at),
        })
        .collect()
}

fn action_records(snapshot: &ExportSnapshot, layout: &Layout<'_>) -> Vec<ActionRecord> {
    snapshot
        .next_actions
        .iter()
        .map(|a| ActionRecord {
            id: a.id.to_string(),
            file: action_file(layout, known_project(layout, a.project)),
            title: a.title.as_str().to_owned(),
            description: a.description.clone(),
            status: a.status().as_str(),
            project: known_project(layout, a.project).map(|p| p.to_string()),
            repository: known_repository(layout, a.repository),
            journal_entry: a
                .journal_entry
                .filter(|id| layout.entries.contains_key(id))
                .map(|id| id.to_string()),
            decision: a
                .decision
                .filter(|id| layout.decisions.contains_key(id))
                .map(|id| id.to_string()),
            completed_at: a.completed_at.map(iso),
            created_at: iso(a.created_at),
            updated_at: iso(a.updated_at),
        })
        .collect()
}

fn manifest(
    snapshot: &ExportSnapshot,
    layout: &Layout<'_>,
    exported_at: Timestamp,
    application_version: &str,
) -> Manifest {
    let projects = project_records(snapshot, layout);
    let repositories = repository_records(snapshot, layout);
    let journal_entries = journal_records(snapshot, layout);
    let decisions = decision_records(snapshot, layout);
    let next_actions = action_records(snapshot, layout);
    Manifest {
        format: FORMAT,
        format_version: FORMAT_VERSION,
        exported_at: iso(exported_at),
        application_version: application_version.to_owned(),
        counts: Counts {
            projects: projects.len(),
            repositories: repositories.len(),
            journal_entries: journal_entries.len(),
            decisions: decisions.len(),
            next_actions: next_actions.len(),
        },
        projects,
        repositories,
        journal_entries,
        decisions,
        next_actions,
    }
}

fn readme(
    snapshot: &ExportSnapshot,
    layout: &Layout<'_>,
    action_files: &BTreeMap<String, (Option<ProjectId>, Vec<&NextAction>)>,
    exported_at: Timestamp,
    application_version: &str,
) -> String {
    let open = snapshot
        .next_actions
        .iter()
        .filter(|a| a.completed_at.is_none())
        .count();
    let mut out = String::from("# DevLedger export\n\n");
    let _ = writeln!(
        out,
        "Exported {} by DevLedger {}.\n",
        Civil::from_timestamp(exported_at).readable(),
        escape_markdown(application_version)
    );
    out.push_str(
        "This folder is a copy of your notes. Editing these files does not change\nDevLedger.\n\n",
    );
    let _ = writeln!(
        out,
        "- {} journal entries (`journal/`)",
        snapshot.journal_entries.len()
    );
    let _ = writeln!(
        out,
        "- {} decisions (`decisions/<project>/`)",
        snapshot.decisions.len()
    );
    let _ = writeln!(
        out,
        "- {} next actions, {open} open (`next-actions/`)",
        snapshot.next_actions.len()
    );
    out.push_str("- `manifest.json` lists everything with its identifiers and dates.\n\n");

    if !snapshot.projects.is_empty() {
        out.push_str("## Projects\n\n");
        for project in &snapshot.projects {
            let decisions = snapshot
                .decisions
                .iter()
                .filter(|d| d.project == project.id)
                .count();
            let file = action_file(layout, Some(project.id));
            let actions = action_files.get(&file).map_or(0, |(_, list)| list.len());
            let archived = if project.archived_at.is_some() {
                " (archived)"
            } else {
                ""
            };
            let _ = write!(
                out,
                "- {}{archived}: {decisions} decisions",
                escape_markdown(project.name.as_str())
            );
            if actions > 0 {
                let _ = write!(out, ", [{actions} next actions]({})", link_path(&file));
            }
            out.push('\n');
        }
    }
    out
}
