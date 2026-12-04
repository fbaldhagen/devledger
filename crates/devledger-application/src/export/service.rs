use std::path::{Path, PathBuf};
use std::sync::Arc;

use devledger_domain::common::Timestamp;

use super::bundle::build_bundle;
use super::civil::Civil;
use crate::error::ApplicationResult;
use crate::ports::{Clock, DatabaseBackup, ExportStore, ExportWriter};

/// What an export wrote.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExportReport {
    /// The new folder holding the export.
    pub folder: PathBuf,
    pub projects: usize,
    pub journal_entries: usize,
    pub decisions: usize,
    pub next_actions: usize,
    /// Number of files written, the manifest and index included.
    pub files: usize,
}

/// What a backup wrote.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BackupReport {
    pub file: PathBuf,
}

/// The proposed name of a backup file, e.g.
/// `devledger-backup-20261203-140509.sqlite3` (UTC).
#[must_use]
pub fn backup_file_name(now: Timestamp) -> String {
    format!(
        "devledger-backup-{}.sqlite3",
        Civil::from_timestamp(now).compact()
    )
}

/// Use cases for exporting notes and backing up the database. Synchronous:
/// call from the UI through the blocking-work helper.
#[derive(Clone)]
pub struct ExportService {
    store: Arc<dyn ExportStore>,
    writer: Arc<dyn ExportWriter>,
    backup: Arc<dyn DatabaseBackup>,
    clock: Arc<dyn Clock>,
    application_version: String,
}

impl std::fmt::Debug for ExportService {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ExportService").finish_non_exhaustive()
    }
}

impl ExportService {
    #[must_use]
    pub fn new(
        store: Arc<dyn ExportStore>,
        writer: Arc<dyn ExportWriter>,
        backup: Arc<dyn DatabaseBackup>,
        clock: Arc<dyn Clock>,
        application_version: impl Into<String>,
    ) -> Self {
        Self {
            store,
            writer,
            backup,
            clock,
            application_version: application_version.into(),
        }
    }

    /// Writes journal entries, decisions and next actions (with the names of
    /// their projects) as Markdown files plus a manifest, into a new folder
    /// inside `parent`. Nothing existing is overwritten.
    pub fn export_notes(&self, parent: &Path) -> ApplicationResult<ExportReport> {
        let snapshot = self.store.snapshot()?;
        let bundle = build_bundle(&snapshot, self.clock.now(), &self.application_version);
        let folder = self.writer.write(parent, &bundle)?;
        Ok(ExportReport {
            folder,
            projects: snapshot.projects.len(),
            journal_entries: snapshot.journal_entries.len(),
            decisions: snapshot.decisions.len(),
            next_actions: snapshot.next_actions.len(),
            files: bundle.files.len(),
        })
    }

    /// Writes a verified copy of the whole database as a new file inside
    /// `folder`. Nothing existing is overwritten.
    pub fn back_up_database(&self, folder: &Path) -> ApplicationResult<BackupReport> {
        let name = backup_file_name(self.clock.now());
        let file = self.backup.back_up(folder, &name)?;
        Ok(BackupReport { file })
    }
}
