//! Creating files and folders under names that nothing else uses.
//!
//! Every creation uses the operating system's "create only if absent"
//! behaviour, so two exports started at once, or an export started where one
//! already exists, can never write into the same place.

use std::fs::{DirBuilder, File, OpenOptions};
use std::io;
use std::os::unix::fs::{DirBuilderExt as _, OpenOptionsExt as _};
use std::path::{Path, PathBuf};

use devledger_application::ports::ExportError;

/// How many numbered variants of a name are tried before giving up.
const MAX_ATTEMPTS: u32 = 99;

/// `name`, then `name-2`, `name-3`, … for the extension-less case, and
/// `stem-2.ext` when `name` has an extension.
fn candidate(name: &str, attempt: u32) -> String {
    if attempt <= 1 {
        return name.to_owned();
    }
    match name.rsplit_once('.') {
        Some((stem, extension)) if !stem.is_empty() => format!("{stem}-{attempt}.{extension}"),
        _ => format!("{name}-{attempt}"),
    }
}

fn ensure_folder(parent: &Path) -> Result<(), ExportError> {
    if parent.is_dir() {
        Ok(())
    } else {
        Err(ExportError::NotAFolder)
    }
}

/// Creates a new folder (owner-only) inside `parent`. Returns its path.
pub(crate) fn create_private_dir(parent: &Path, name: &str) -> Result<PathBuf, ExportError> {
    ensure_folder(parent)?;
    for attempt in 1..=MAX_ATTEMPTS {
        let path = parent.join(candidate(name, attempt));
        match DirBuilder::new().mode(0o700).create(&path) {
            Ok(()) => return Ok(path),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error.into()),
        }
    }
    Err(ExportError::NamesTaken)
}

/// Creates a new empty file (owner-only) inside `folder` under an unused
/// name derived from `name`. Returns the open file and its path.
pub(crate) fn reserve_file(folder: &Path, name: &str) -> Result<(File, PathBuf), ExportError> {
    ensure_folder(folder)?;
    for attempt in 1..=MAX_ATTEMPTS {
        let path = folder.join(candidate(name, attempt));
        match OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&path)
        {
            Ok(file) => return Ok((file, path)),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error.into()),
        }
    }
    Err(ExportError::NamesTaken)
}

/// Asks the operating system to make a folder's contents durable.
pub(crate) fn sync_dir(path: &Path) -> io::Result<()> {
    File::open(path)?.sync_all()
}

#[cfg(test)]
mod tests {
    use super::candidate;

    #[test]
    fn numbers_go_before_the_extension() {
        assert_eq!(candidate("a.sqlite3", 1), "a.sqlite3");
        assert_eq!(candidate("a.sqlite3", 3), "a-3.sqlite3");
        assert_eq!(candidate("folder", 2), "folder-2");
        assert_eq!(candidate(".hidden", 2), ".hidden-2");
    }
}
