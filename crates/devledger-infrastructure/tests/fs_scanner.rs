//! The filesystem scanner against real directory trees.

mod common;

use std::ffi::OsString;
use std::fs;
use std::os::unix::ffi::OsStringExt as _;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};

use devledger_application::cancel::CancelToken;
use devledger_application::ports::{
    CheckoutState, RepositoryScanner, ScanIssueKind, ScanReport, ScanRequest,
};
use devledger_infrastructure::discovery::{FsScanner, ScanOptions};

fn repo(path: &Path) {
    fs::create_dir_all(path.join(".git")).unwrap();
}

fn scan(scanner: &FsScanner, roots: &[&Path], excluded: &[&Path]) -> ScanReport {
    scanner.scan(
        &ScanRequest {
            roots: roots.iter().map(|p| p.to_path_buf()).collect(),
            excluded: excluded.iter().map(|p| p.to_path_buf()).collect(),
        },
        &CancelToken::new(),
    )
}

fn relative(report: &ScanReport, root: &Path) -> Vec<String> {
    report
        .repositories
        .iter()
        .map(|p| p.strip_prefix(root).unwrap().to_string_lossy().into_owned())
        .collect()
}

#[test]
fn finds_repositories_including_unusual_names_and_worktree_files() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    repo(&root.join("plain"));
    repo(&root.join("group/nested/app"));
    repo(&root.join("with space/éàü"));
    fs::create_dir_all(root.join("worktree")).unwrap();
    fs::write(root.join("worktree/.git"), "gitdir: /elsewhere\n").unwrap();
    let odd = root.join(PathBuf::from(OsString::from_vec(b"bad\xffname".to_vec())));
    repo(&odd);
    fs::create_dir_all(root.join("not-a-repo/src")).unwrap();

    let report = scan(&FsScanner::default(), &[root], &[]);

    assert_eq!(report.repositories.len(), 5, "{:?}", report.repositories);
    assert!(report.issues.is_empty());
    assert!(report.repositories.contains(&odd));
    assert!(relative(&report, root).contains(&"with space/éàü".to_owned()));
}

#[test]
fn does_not_descend_into_a_repository() {
    let dir = tempfile::tempdir().unwrap();
    repo(&dir.path().join("outer"));
    repo(&dir.path().join("outer/vendored/inner"));

    let report = scan(&FsScanner::default(), &[dir.path()], &[]);

    assert_eq!(relative(&report, dir.path()), ["outer"]);
}

#[test]
fn a_root_may_itself_be_a_repository() {
    let dir = tempfile::tempdir().unwrap();
    repo(dir.path());
    let report = scan(&FsScanner::default(), &[dir.path()], &[]);
    assert_eq!(report.repositories, [dir.path()]);
}

#[test]
fn skips_hidden_directories_and_known_noise_but_honours_explicit_roots() {
    let dir = tempfile::tempdir().unwrap();
    repo(&dir.path().join("keep"));
    repo(&dir.path().join(".hidden/repo"));
    repo(&dir.path().join("node_modules/pkg"));
    repo(&dir.path().join("proj/target/debug"));

    let report = scan(&FsScanner::default(), &[dir.path()], &[]);
    assert_eq!(relative(&report, dir.path()), ["keep"]);

    // A hidden directory the user names explicitly is searched.
    let report = scan(&FsScanner::default(), &[&dir.path().join(".hidden")], &[]);
    assert_eq!(report.repositories.len(), 1);
}

#[test]
fn user_exclusions_apply_at_any_depth() {
    let dir = tempfile::tempdir().unwrap();
    repo(&dir.path().join("a/keep"));
    repo(&dir.path().join("a/skipme/inner"));
    repo(&dir.path().join("b/skipme"));
    let excluded = dir.path().join("a/skipme");

    let report = scan(&FsScanner::default(), &[dir.path()], &[&excluded]);

    assert_eq!(relative(&report, dir.path()), ["a/keep", "b/skipme"]);
}

#[test]
fn depth_is_limited() {
    let dir = tempfile::tempdir().unwrap();
    repo(&dir.path().join("a/b/shallow"));
    repo(&dir.path().join("a/b/c/d/e/deep"));
    let scanner = FsScanner::new(ScanOptions {
        max_depth: 3,
        ..ScanOptions::default()
    });

    let report = scan(&scanner, &[dir.path()], &[]);

    assert_eq!(relative(&report, dir.path()), ["a/b/shallow"]);
}

#[test]
fn symlinks_are_never_followed_so_loops_are_harmless() {
    let dir = tempfile::tempdir().unwrap();
    repo(&dir.path().join("real/project"));
    symlink(dir.path(), dir.path().join("real/loop")).unwrap();
    symlink(dir.path().join("real/project"), dir.path().join("alias")).unwrap();

    let report = scan(&FsScanner::default(), &[dir.path()], &[]);

    assert_eq!(relative(&report, dir.path()), ["real/project"]);
}

#[test]
fn overlapping_roots_do_not_duplicate_results() {
    let dir = tempfile::tempdir().unwrap();
    repo(&dir.path().join("a/proj"));

    let report = scan(
        &FsScanner::default(),
        &[dir.path(), &dir.path().join("a")],
        &[],
    );

    assert_eq!(report.repositories.len(), 1);
}

#[test]
fn problems_are_reported_and_other_roots_still_scanned() {
    let dir = tempfile::tempdir().unwrap();
    repo(&dir.path().join("ok/proj"));
    let missing = dir.path().join("missing");
    let file = dir.path().join("file.txt");
    fs::write(&file, "x").unwrap();

    let report = scan(
        &FsScanner::default(),
        &[&missing, &file, &dir.path().join("ok")],
        &[],
    );

    assert_eq!(report.repositories.len(), 1);
    let kinds: Vec<_> = report
        .issues
        .iter()
        .map(|i| (i.path.clone(), i.kind))
        .collect();
    assert!(kinds.contains(&(missing, ScanIssueKind::RootMissing)));
    assert!(kinds.contains(&(file, ScanIssueKind::NotADirectory)));
}

#[test]
fn the_directory_budget_stops_runaway_scans() {
    let dir = tempfile::tempdir().unwrap();
    for i in 0..20 {
        fs::create_dir_all(dir.path().join(format!("d{i}"))).unwrap();
    }
    let scanner = FsScanner::new(ScanOptions {
        max_directories: 5,
        ..ScanOptions::default()
    });

    let report = scan(&scanner, &[dir.path()], &[]);

    assert!(report.truncated);
}

#[test]
fn cancellation_stops_the_scan() {
    let dir = tempfile::tempdir().unwrap();
    repo(&dir.path().join("a"));
    let cancel = CancelToken::new();
    cancel.cancel();

    let report = FsScanner::default().scan(
        &ScanRequest {
            roots: vec![dir.path().to_path_buf()],
            excluded: vec![],
        },
        &cancel,
    );

    assert!(report.cancelled);
    assert!(report.repositories.is_empty());
}

#[test]
fn probing_distinguishes_every_state() {
    let dir = tempfile::tempdir().unwrap();
    repo(&dir.path().join("ok"));
    fs::create_dir(dir.path().join("plain")).unwrap();
    fs::write(dir.path().join("file"), "x").unwrap();
    let scanner = FsScanner::default();

    assert_eq!(
        scanner.probe(&dir.path().join("ok")),
        CheckoutState::Available
    );
    assert_eq!(
        scanner.probe(&dir.path().join("plain")),
        CheckoutState::NotARepository
    );
    assert_eq!(
        scanner.probe(&dir.path().join("file")),
        CheckoutState::NotARepository
    );
    assert_eq!(
        scanner.probe(&dir.path().join("gone")),
        CheckoutState::PathMissing
    );
}
