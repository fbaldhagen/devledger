//! A consistent copy of the database, made while the application runs.

use std::fs::{self, File, OpenOptions};
use std::os::unix::fs::OpenOptionsExt as _;
use std::path::{Path, PathBuf};
use std::time::Duration;

use devledger_application::ports::{DatabaseBackup, ExportError};
use rusqlite::Connection;
use rusqlite::backup::Backup;

use super::{SCHEMA_VERSION, SqliteStore};
use crate::export::{reserve_file, sync_dir};

/// Pages copied per step. The copy holds the connection for its whole run,
/// so nothing can change the source half-way through.
const PAGES_PER_STEP: std::os::raw::c_int = 256;

fn database_error(error: rusqlite::Error) -> ExportError {
    ExportError::Database(Box::new(error))
}

fn partial_path(final_path: &Path) -> PathBuf {
    let mut name = final_path.as_os_str().to_owned();
    name.push(".partial");
    PathBuf::from(name)
}

/// Removes our own scratch file and anything SQLite may have put beside it.
fn discard(partial: &Path) {
    for suffix in ["", "-journal", "-wal", "-shm"] {
        let mut name = partial.as_os_str().to_owned();
        name.push(suffix);
        let _ = fs::remove_file(PathBuf::from(name));
    }
}

impl SqliteStore {
    /// Copies the database into the new, private file `partial` and checks the
    /// copy: it must pass SQLite's integrity check and carry the same schema
    /// version. Leaves a single self-contained file (no `-wal` sidecar).
    fn copy_verified(&self, partial: &Path) -> Result<(), ExportError> {
        OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(partial)?;

        let mut copy = Connection::open(partial).map_err(database_error)?;
        {
            let source = self.lock();
            let backup = Backup::new(&source, &mut copy).map_err(database_error)?;
            backup
                .run_to_completion(PAGES_PER_STEP, Duration::ZERO, None)
                .map_err(database_error)?;
        }

        // A backup is a file to keep or move: no write-ahead log beside it.
        copy.pragma_update(None, "journal_mode", "DELETE")
            .map_err(database_error)?;
        let integrity: String = copy
            .query_row("PRAGMA integrity_check", [], |row| row.get(0))
            .map_err(database_error)?;
        let version: u32 = copy
            .pragma_query_value(None, "user_version", |row| row.get(0))
            .map_err(database_error)?;
        copy.close().map_err(|(_, error)| database_error(error))?;
        if integrity != "ok" || version != SCHEMA_VERSION {
            return Err(ExportError::BackupInvalid);
        }
        File::open(partial)?.sync_all()?;
        Ok(())
    }
}

impl DatabaseBackup for SqliteStore {
    fn back_up(&self, folder: &Path, file_name: &str) -> Result<PathBuf, ExportError> {
        if file_name.is_empty() || file_name.contains('/') || file_name.contains('\\') {
            return Err(ExportError::UnsafePath);
        }
        // Claim the final name first (create-only-if-absent) so an existing
        // file is never replaced; the copy is built beside it and moved in
        // only once it has been verified.
        let (placeholder, target) = reserve_file(folder, file_name)?;
        drop(placeholder);
        let partial = partial_path(&target);

        let finished = self.copy_verified(&partial).and_then(|()| {
            fs::rename(&partial, &target)?;
            sync_dir(folder)?;
            Ok(())
        });
        match finished {
            Ok(()) => Ok(target),
            Err(error) => {
                // Both names were created by this call.
                discard(&partial);
                let _ = fs::remove_file(&target);
                Err(error)
            }
        }
    }
}
