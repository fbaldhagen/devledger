use std::path::{Path, PathBuf};

use devledger_domain::decisions::Decision;
use devledger_domain::journal::JournalEntry;
use devledger_domain::next_actions::NextAction;
use devledger_domain::projects::Project;
use devledger_domain::repositories::Repository;

use super::StoreError;

/// Everything an export needs, read at one moment.
///
/// The adapter reads all of it in a single transaction, so a note deleted
/// while the export runs cannot leave a dangling reference in it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ExportSnapshot {
    /// Every project, archived ones included, ordered by name.
    pub projects: Vec<Project>,
    /// Every repository record. The export keeps only those a note refers to.
    pub repositories: Vec<Repository>,
    pub journal_entries: Vec<JournalEntry>,
    pub decisions: Vec<Decision>,
    pub next_actions: Vec<NextAction>,
}

/// Reads a consistent [`ExportSnapshot`].
pub trait ExportStore: Send + Sync {
    fn snapshot(&self) -> Result<ExportSnapshot, StoreError>;
}

/// One file of an export. `path` is relative to the export folder and always
/// uses `/`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExportFile {
    pub path: String,
    pub contents: Vec<u8>,
}

/// The files of an export, in the order they must be written. The manifest is
/// last, so a folder without one is known to be incomplete.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ExportBundle {
    /// Proposed name of the new folder. The writer never reuses an existing
    /// folder; it adds a number to this name if it has to.
    pub folder_name: String,
    pub files: Vec<ExportFile>,
}

/// Why an export or a backup could not be written.
#[derive(Debug, thiserror::Error)]
pub enum ExportError {
    /// The place the person chose is not an existing folder.
    #[error("the chosen location is not a folder")]
    NotAFolder,

    /// Every name tried was already taken.
    #[error("no unused name was available")]
    NamesTaken,

    /// A file path in the bundle would leave the export folder or is unusable.
    /// A bug in the caller, never caused by what a person typed.
    #[error("unsafe path in the export")]
    UnsafePath,

    /// The finished backup did not pass its own check, so it was discarded.
    #[error("the backup copy failed its integrity check")]
    BackupInvalid,

    #[error("could not write the files")]
    Io(#[from] std::io::Error),

    #[error("could not read the data")]
    Store(#[from] StoreError),

    #[error("could not copy the database")]
    Database(#[source] Box<dyn std::error::Error + Send + Sync>),
}

/// Writes an [`ExportBundle`] into a new folder. Never overwrites anything.
pub trait ExportWriter: Send + Sync {
    /// Creates a new folder inside `parent` and writes every file into it.
    /// If anything fails, the folder this call created is removed again.
    /// Returns the folder's path.
    fn write(&self, parent: &Path, bundle: &ExportBundle) -> Result<PathBuf, ExportError>;
}

/// Makes a consistent copy of the application database while it is in use.
pub trait DatabaseBackup: Send + Sync {
    /// Writes a verified copy as a new file inside `folder`, named after
    /// `file_name` (a number is added if that name is taken). Never replaces
    /// an existing file. Returns the file's path.
    fn back_up(&self, folder: &Path, file_name: &str) -> Result<PathBuf, ExportError>;
}
