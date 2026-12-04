use std::fs::{self, DirBuilder, OpenOptions};
use std::io::Write as _;
use std::os::unix::fs::{DirBuilderExt as _, OpenOptionsExt as _};
use std::path::{Component, Path, PathBuf};

use devledger_application::ports::{ExportBundle, ExportError, ExportWriter};

use super::unique::{create_private_dir, sync_dir};

/// Writes exports as plain files and folders. Everything it creates is
/// readable by the owner only: the notes are private.
#[derive(Debug, Default, Clone, Copy)]
pub struct FilesystemExporter;

impl FilesystemExporter {
    #[must_use]
    pub const fn new() -> Self {
        Self
    }
}

/// A bundle path must be relative, made of plain names only, and not repeat.
/// The application builds names from what people type, so this is checked
/// again here rather than trusted.
fn checked_path(relative: &str) -> Result<PathBuf, ExportError> {
    let path = Path::new(relative);
    let plain = !relative.is_empty()
        && !relative.contains('\\')
        && path
            .components()
            .all(|part| matches!(part, Component::Normal(_)));
    if plain && !path.is_absolute() {
        Ok(path.to_path_buf())
    } else {
        Err(ExportError::UnsafePath)
    }
}

fn write_all(root: &Path, bundle: &ExportBundle) -> Result<(), ExportError> {
    let mut seen = std::collections::HashSet::new();
    for file in &bundle.files {
        let relative = checked_path(&file.path)?;
        if !seen.insert(relative.clone()) {
            return Err(ExportError::UnsafePath);
        }
        let target = root.join(&relative);
        if let Some(parent) = target.parent() {
            DirBuilder::new()
                .recursive(true)
                .mode(0o700)
                .create(parent)?;
        }
        let mut handle = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&target)?;
        handle.write_all(&file.contents)?;
        handle.sync_all()?;
    }
    // Make the new names durable too: every folder that was created.
    let mut folders: Vec<PathBuf> = seen
        .iter()
        .filter_map(|p| root.join(p).parent().map(Path::to_path_buf))
        .collect();
    folders.sort();
    folders.dedup();
    for folder in folders {
        sync_dir(&folder)?;
    }
    Ok(())
}

impl ExportWriter for FilesystemExporter {
    fn write(&self, parent: &Path, bundle: &ExportBundle) -> Result<PathBuf, ExportError> {
        // The folder name must be one plain name, not a path.
        if checked_path(&bundle.folder_name)?.components().count() != 1 {
            return Err(ExportError::UnsafePath);
        }
        let root = create_private_dir(parent, &bundle.folder_name)?;
        match write_all(&root, bundle) {
            Ok(()) => {
                sync_dir(parent)?;
                Ok(root)
            }
            Err(error) => {
                // The folder was created by this call and is the only thing
                // removed: nothing that existed before is touched.
                let _ = fs::remove_dir_all(&root);
                Err(error)
            }
        }
    }
}
