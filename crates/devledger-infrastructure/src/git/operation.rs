use std::path::Path;

use devledger_domain::git::InProgressOperation;

/// Detects a paused multi-step operation from the markers Git leaves inside
/// the repository's git directory. Blocking: only a few `stat` calls.
///
/// `git_dir` is the per-worktree directory (`--absolute-git-dir`), so linked
/// worktrees report their own state.
pub(super) fn detect(git_dir: &Path) -> Option<InProgressOperation> {
    let exists = |name: &str| git_dir.join(name).exists();
    if exists("rebase-merge") || exists("rebase-apply") {
        Some(InProgressOperation::Rebase)
    } else if exists("MERGE_HEAD") {
        Some(InProgressOperation::Merge)
    } else if exists("CHERRY_PICK_HEAD") {
        Some(InProgressOperation::CherryPick)
    } else if exists("REVERT_HEAD") {
        Some(InProgressOperation::Revert)
    } else if exists("BISECT_LOG") {
        Some(InProgressOperation::Bisect)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognises_each_marker_and_prefers_rebase() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(detect(dir.path()), None);

        for (marker, expected) in [
            ("BISECT_LOG", InProgressOperation::Bisect),
            ("REVERT_HEAD", InProgressOperation::Revert),
            ("CHERRY_PICK_HEAD", InProgressOperation::CherryPick),
            ("MERGE_HEAD", InProgressOperation::Merge),
        ] {
            std::fs::write(dir.path().join(marker), "").unwrap();
            assert_eq!(detect(dir.path()), Some(expected), "{marker}");
        }

        std::fs::create_dir(dir.path().join("rebase-merge")).unwrap();
        assert_eq!(detect(dir.path()), Some(InProgressOperation::Rebase));
    }
}
