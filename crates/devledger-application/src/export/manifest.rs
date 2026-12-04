//! `manifest.json`: the machine-readable index of an export.
//!
//! The Markdown files hold the text of journal entries and decisions; the
//! manifest holds every other fact about them, and the full record of each
//! next action, so nothing depends on parsing the Markdown.

use serde::Serialize;

/// Identifies the file format; changes only when the layout does.
pub const FORMAT: &str = "devledger-export";
pub const FORMAT_VERSION: u32 = 1;

#[derive(Debug, Serialize)]
pub struct Manifest {
    pub format: &'static str,
    pub format_version: u32,
    pub exported_at: String,
    pub application_version: String,
    pub counts: Counts,
    pub projects: Vec<ProjectRecord>,
    /// Only repositories that a note refers to.
    pub repositories: Vec<RepositoryRecord>,
    pub journal_entries: Vec<JournalRecord>,
    pub decisions: Vec<DecisionRecord>,
    pub next_actions: Vec<ActionRecord>,
}

#[derive(Debug, Serialize)]
pub struct Counts {
    pub projects: usize,
    pub repositories: usize,
    pub journal_entries: usize,
    pub decisions: usize,
    pub next_actions: usize,
}

#[derive(Debug, Serialize)]
pub struct ProjectRecord {
    pub id: String,
    pub name: String,
    pub description: String,
    pub created_at: String,
    pub updated_at: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub archived_at: Option<String>,
    /// Folder name used under `decisions/` and for the checklist file.
    pub folder: String,
}

#[derive(Debug, Serialize)]
pub struct RepositoryRecord {
    pub id: String,
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub provider: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub owner: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct JournalRecord {
    pub id: String,
    pub file: String,
    pub title: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub project: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub repository: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub commit: Option<String>,
    pub tags: Vec<String>,
    pub follow_up: String,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Serialize)]
pub struct DecisionRecord {
    pub id: String,
    pub file: String,
    pub number: u32,
    pub title: String,
    pub status: String,
    pub project: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub repository: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub superseded_by: Option<String>,
    pub related_journal_entries: Vec<String>,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Serialize)]
pub struct ActionRecord {
    pub id: String,
    /// The checklist file that lists it.
    pub file: String,
    pub title: String,
    pub description: String,
    pub status: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub project: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub repository: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub journal_entry: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub decision: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub completed_at: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}
