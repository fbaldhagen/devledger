//! The Markdown text of each exported file.

use std::collections::HashMap;
use std::fmt::Write as _;

use devledger_domain::decisions::{Decision, DecisionId, TextField};
use devledger_domain::journal::{FollowUp, JournalEntry, JournalEntryId};
use devledger_domain::next_actions::NextAction;
use devledger_domain::projects::ProjectId;
use devledger_domain::repositories::{Repository, RepositoryId};

use super::civil::{Civil, iso};
use super::names::{escape_markdown, quoted, relative_link};

/// Where everything is going to be written, worked out before any file is
/// rendered so files can link to each other.
pub(super) struct Layout<'a> {
    pub project_names: HashMap<ProjectId, &'a str>,
    pub project_dirs: HashMap<ProjectId, String>,
    pub entries: HashMap<JournalEntryId, &'a JournalEntry>,
    pub entry_files: HashMap<JournalEntryId, String>,
    pub decisions: HashMap<DecisionId, &'a Decision>,
    pub decision_files: HashMap<DecisionId, String>,
    pub repositories: HashMap<RepositoryId, String>,
}

impl Layout<'_> {
    pub fn project_name(&self, id: Option<ProjectId>) -> Option<&str> {
        id.and_then(|id| self.project_names.get(&id).copied())
    }

    pub fn repository(&self, id: Option<RepositoryId>) -> Option<&str> {
        id.and_then(|id| self.repositories.get(&id).map(String::as_str))
    }
}

/// How a repository is named in an export: `owner/name` when it has a remote.
pub(super) fn repository_label(repository: &Repository) -> String {
    match &repository.remote {
        Some(remote) => format!("{}/{}", remote.owner, repository.name.as_str()),
        None => repository.name.as_str().to_owned(),
    }
}

fn line(out: &mut String, text: &str) {
    out.push_str(text);
    out.push('\n');
}

fn field(out: &mut String, key: &str, value: &str) {
    let _ = writeln!(out, "{key}: {}", quoted(value));
}

fn ensure_newline(text: &str) -> String {
    if text.ends_with('\n') {
        text.to_owned()
    } else {
        format!("{text}\n")
    }
}

pub(super) fn journal_entry(entry: &JournalEntry, layout: &Layout<'_>) -> String {
    let mut out = String::from("---\n");
    field(&mut out, "title", entry.title.as_str());
    field(&mut out, "id", &entry.id.to_string());
    let _ = writeln!(out, "created: {}", iso(entry.created_at));
    let _ = writeln!(out, "updated: {}", iso(entry.updated_at));
    if let Some(project) = layout.project_name(entry.project) {
        field(&mut out, "project", project);
    }
    if let Some(repository) = layout.repository(entry.repository) {
        field(&mut out, "repository", repository);
    }
    if let Some(branch) = &entry.branch {
        field(&mut out, "branch", branch.as_str());
    }
    if let Some(commit) = &entry.commit {
        field(&mut out, "commit", commit.as_str());
    }
    if entry.follow_up != FollowUp::None {
        let _ = writeln!(out, "follow_up: {}", entry.follow_up.as_str());
    }
    if !entry.tags.is_empty() {
        let tags: Vec<String> = entry.tags.iter().map(|t| quoted(t.as_str())).collect();
        let _ = writeln!(out, "tags: [{}]", tags.join(", "));
    }
    out.push_str("---\n\n");
    let _ = writeln!(out, "# {}\n", escape_markdown(entry.title.as_str()));
    if !entry.body.trim().is_empty() {
        out.push_str(&ensure_newline(&entry.body));
    }
    out
}

fn decision_heading(decision: &Decision) -> String {
    format!(
        "ADR {}: {}",
        decision.number,
        escape_markdown(decision.title.as_str())
    )
}

pub(super) fn decision(decision: &Decision, file: &str, layout: &Layout<'_>) -> String {
    let mut out = String::from("---\n");
    let _ = writeln!(out, "adr: {}", decision.number);
    field(&mut out, "title", decision.title.as_str());
    field(&mut out, "id", &decision.id.to_string());
    let _ = writeln!(out, "status: {}", decision.status.as_str());
    if let Some(project) = layout.project_name(Some(decision.project)) {
        field(&mut out, "project", project);
    }
    if let Some(repository) = layout.repository(decision.repository) {
        field(&mut out, "repository", repository);
    }
    let replaced_by = decision
        .superseded_by
        .and_then(|id| layout.decisions.get(&id).copied());
    if let Some(next) = replaced_by {
        let _ = writeln!(out, "superseded_by: {}", next.number);
    }
    let _ = writeln!(out, "created: {}", iso(decision.created_at));
    let _ = writeln!(out, "updated: {}", iso(decision.updated_at));
    out.push_str("---\n\n");
    let _ = writeln!(out, "# {}\n", decision_heading(decision));

    let mut status = format!("**Status:** {}", decision.status.as_str());
    if let Some(next) = replaced_by {
        if let Some(target) = layout.decision_files.get(&next.id) {
            let _ = write!(
                status,
                " — replaced by [{}]({})",
                decision_heading(next),
                relative_link(file, target)
            );
        }
    }
    line(&mut out, &status);
    out.push('\n');

    for text_field in TextField::ALL {
        let heading = match text_field {
            TextField::Context => "Context",
            TextField::Decision => "Decision",
            TextField::Rationale => "Rationale",
            TextField::Alternatives => "Alternatives considered",
            TextField::Consequences => "Consequences",
        };
        let _ = writeln!(out, "## {heading}\n");
        let body = decision.text(text_field);
        if body.trim().is_empty() {
            line(&mut out, "_Not recorded._");
        } else {
            out.push_str(&ensure_newline(body));
        }
        out.push('\n');
    }

    let related: Vec<(&JournalEntry, &String)> = decision
        .related_entries
        .iter()
        .filter_map(|id| Some((*layout.entries.get(id)?, layout.entry_files.get(id)?)))
        .collect();
    if !related.is_empty() {
        line(&mut out, "## Related journal entries\n");
        for (entry, target) in related {
            let _ = writeln!(
                out,
                "- [{}]({})",
                escape_markdown(entry.title.as_str()),
                relative_link(file, target)
            );
        }
    }
    out
}

/// A fenced block that holds `text` exactly as written, however many
/// backticks it contains, indented by `indent`.
fn fenced(text: &str, indent: &str) -> String {
    let mut longest = 0;
    let mut run = 0;
    for ch in text.chars() {
        if ch == '`' {
            run += 1;
            longest = longest.max(run);
        } else {
            run = 0;
        }
    }
    let fence = "`".repeat((longest + 1).max(3));
    let mut out = format!("{indent}{fence}text\n");
    for text_line in text.trim_end_matches('\n').split('\n') {
        if text_line.is_empty() {
            out.push('\n');
        } else {
            let _ = writeln!(out, "{indent}{text_line}");
        }
    }
    let _ = writeln!(out, "{indent}{fence}");
    out
}

fn action_item(action: &NextAction, file: &str, layout: &Layout<'_>) -> String {
    let mark = if action.completed_at.is_some() {
        'x'
    } else {
        ' '
    };
    let mut out = format!("- [{mark}] {}\n", escape_markdown(action.title.as_str()));

    let mut facts: Vec<String> = Vec::new();
    match action.completed_at {
        Some(done) => facts.push(format!("Done {}", Civil::from_timestamp(done).date())),
        None => facts.push(format!(
            "Added {}",
            Civil::from_timestamp(action.created_at).date()
        )),
    }
    if let Some(repository) = layout.repository(action.repository) {
        facts.push(format!("Repository: {}", escape_markdown(repository)));
    }
    if let Some(decision) = action
        .decision
        .and_then(|id| Some((layout.decisions.get(&id)?, layout.decision_files.get(&id)?)))
    {
        facts.push(format!(
            "From [{}]({})",
            decision_heading(decision.0),
            relative_link(file, decision.1)
        ));
    }
    if let Some(entry) = action
        .journal_entry
        .and_then(|id| Some((layout.entries.get(&id)?, layout.entry_files.get(&id)?)))
    {
        facts.push(format!(
            "From [{}]({})",
            escape_markdown(entry.0.title.as_str()),
            relative_link(file, entry.1)
        ));
    }
    let _ = writeln!(out, "  _{}_", facts.join(" · "));

    if !action.description.trim().is_empty() {
        out.push('\n');
        out.push_str(&fenced(&action.description, "  "));
    }
    out
}

/// The checklist file of one project (or of the actions with no project).
pub(super) fn action_list(
    title: &str,
    actions: &[&NextAction],
    file: &str,
    layout: &Layout<'_>,
) -> String {
    let mut out = String::from("---\n");
    field(&mut out, "project", title);
    out.push_str("---\n\n");
    let _ = writeln!(out, "# Next actions: {}\n", escape_markdown(title));

    let (done, open): (Vec<&&NextAction>, Vec<&&NextAction>) =
        actions.iter().partition(|a| a.completed_at.is_some());
    for (heading, group) in [("Open", open), ("Done", done)] {
        if group.is_empty() {
            continue;
        }
        let _ = writeln!(out, "## {heading}\n");
        for action in group {
            out.push_str(&action_item(action, file, layout));
            out.push('\n');
        }
    }
    out
}
