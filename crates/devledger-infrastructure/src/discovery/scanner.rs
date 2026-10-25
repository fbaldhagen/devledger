use std::collections::BTreeSet;
use std::ffi::OsString;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use devledger_application::cancel::CancelToken;
use devledger_application::ports::{
    CheckoutState, RepositoryScanner, ScanIssue, ScanIssueKind, ScanReport, ScanRequest,
};

/// Limits and filters for [`FsScanner`].
#[derive(Debug, Clone)]
pub struct ScanOptions {
    /// How many directory levels below a root are searched.
    pub max_depth: usize,
    /// Safety valve: stop after reading this many directories.
    pub max_directories: usize,
    /// Directory names that are never entered.
    pub skip_names: Vec<OsString>,
    /// Skip directories whose name starts with `.` (caches, tool homes).
    /// A configured root itself is always searched.
    pub skip_hidden: bool,
}

impl Default for ScanOptions {
    fn default() -> Self {
        Self {
            max_depth: 6,
            max_directories: 100_000,
            skip_names: [
                "node_modules",
                "target",
                "__pycache__",
                "site-packages",
                "venv",
            ]
            .into_iter()
            .map(OsString::from)
            .collect(),
            skip_hidden: true,
        }
    }
}

/// Finds Git working trees by walking directories.
///
/// Fast by construction: it relies on the file type that `read_dir` already
/// provides (no `stat` per entry), never follows symlinks (so loops are
/// impossible), does not descend into a repository once found, and never
/// reads file contents or runs Git.
#[derive(Debug, Clone, Default)]
pub struct FsScanner {
    options: ScanOptions,
}

impl FsScanner {
    #[must_use]
    pub fn new(options: ScanOptions) -> Self {
        Self { options }
    }
}

/// Mutable state of one scan.
struct Walk<'a> {
    options: &'a ScanOptions,
    excluded: &'a [PathBuf],
    cancel: &'a CancelToken,
    found: BTreeSet<PathBuf>,
    issues: Vec<ScanIssue>,
    visited: usize,
    truncated: bool,
    cancelled: bool,
}

impl RepositoryScanner for FsScanner {
    fn scan(&self, request: &ScanRequest, cancel: &CancelToken) -> ScanReport {
        let mut walk = Walk {
            options: &self.options,
            excluded: &request.excluded,
            cancel,
            found: BTreeSet::new(),
            issues: Vec::new(),
            visited: 0,
            truncated: false,
            cancelled: false,
        };

        for root in &request.roots {
            if walk.stopped() {
                break;
            }
            match fs::metadata(root) {
                Err(error) => walk.issue(root, kind_of(&error, ScanIssueKind::RootMissing)),
                Ok(meta) if !meta.is_dir() => walk.issue(root, ScanIssueKind::NotADirectory),
                Ok(_) => walk.search(root),
            }
        }

        ScanReport {
            repositories: walk.found.into_iter().collect(),
            issues: walk.issues,
            truncated: walk.truncated,
            cancelled: walk.cancelled,
        }
    }

    fn probe(&self, path: &Path) -> CheckoutState {
        match fs::metadata(path) {
            Err(error) if error.kind() == ErrorKind::NotFound => CheckoutState::PathMissing,
            Err(_) => CheckoutState::Inaccessible,
            Ok(meta) if !meta.is_dir() => CheckoutState::NotARepository,
            Ok(_) => match fs::symlink_metadata(path.join(".git")) {
                Ok(_) => CheckoutState::Available,
                Err(error) if error.kind() == ErrorKind::NotFound => CheckoutState::NotARepository,
                Err(_) => CheckoutState::Inaccessible,
            },
        }
    }
}

impl Walk<'_> {
    fn stopped(&mut self) -> bool {
        if self.cancel.is_cancelled() {
            self.cancelled = true;
        }
        self.cancelled || self.truncated
    }

    fn issue(&mut self, path: &Path, kind: ScanIssueKind) {
        self.issues.push(ScanIssue {
            path: path.to_owned(),
            kind,
        });
    }

    fn is_excluded(&self, path: &Path) -> bool {
        self.excluded
            .iter()
            .any(|excluded| path.starts_with(excluded))
    }

    fn skips(&self, name: &std::ffi::OsStr) -> bool {
        use std::os::unix::ffi::OsStrExt as _;
        (self.options.skip_hidden && name.as_bytes().first() == Some(&b'.'))
            || self
                .options
                .skip_names
                .iter()
                .any(|skipped| skipped == name)
    }

    /// Iterative depth-first search below `root`.
    fn search(&mut self, root: &Path) {
        let mut pending = vec![(root.to_owned(), 0_usize)];
        while let Some((dir, depth)) = pending.pop() {
            if self.stopped() {
                return;
            }
            if self.is_excluded(&dir) {
                continue;
            }
            if self.visited >= self.options.max_directories {
                self.truncated = true;
                return;
            }
            self.visited += 1;

            let entries = match fs::read_dir(&dir) {
                Ok(entries) => entries,
                Err(error) => {
                    self.issue(&dir, kind_of(&error, ScanIssueKind::Other));
                    continue;
                }
            };

            let mut is_repository = false;
            let mut subdirectories = Vec::new();
            for entry in entries.flatten() {
                let Ok(file_type) = entry.file_type() else {
                    continue;
                };
                let name = entry.file_name();
                if name == ".git" {
                    // A directory for normal clones, a file for worktrees and
                    // submodules. A symlink named `.git` is not trusted.
                    is_repository |= file_type.is_dir() || file_type.is_file();
                } else if file_type.is_dir() && depth < self.options.max_depth && !self.skips(&name)
                {
                    subdirectories.push(entry.path());
                }
            }

            if is_repository {
                self.found.insert(dir);
            } else {
                pending.extend(subdirectories.into_iter().map(|path| (path, depth + 1)));
            }
        }
    }
}

fn kind_of(error: &std::io::Error, not_found: ScanIssueKind) -> ScanIssueKind {
    match error.kind() {
        ErrorKind::NotFound => not_found,
        ErrorKind::PermissionDenied => ScanIssueKind::PermissionDenied,
        _ => ScanIssueKind::Other,
    }
}
