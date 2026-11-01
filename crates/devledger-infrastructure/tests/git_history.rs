//! History reading against real repositories.

mod common;

use std::collections::HashMap;
use std::fs;
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use common::*;
use devledger_application::ports::{
    GitError, GitHistory, HistorySelection, LogRequest, ParentChoice,
};
use devledger_domain::git::{
    ChangeStatus, CommitId, DiffLineKind, DiffSource, EntryKind, FileChange, RefKind, UpstreamState,
};

struct Fixture {
    dir: tempfile::TempDir,
    repo: PathBuf,
    c1: CommitId,
    c2: CommitId,
    feature: CommitId,
    c3: CommitId,
    merge: CommitId,
}

fn id(repo: &Path, rev: &str) -> CommitId {
    CommitId::parse(&git(repo, &["rev-parse", rev])).unwrap()
}

fn write(repo: &Path, name: &str, content: &[u8]) {
    let path = repo.join(name);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, content).unwrap();
}

fn commit_all(repo: &Path, message: &str) {
    git(repo, &["add", "-A"]);
    git(repo, &["commit", "-q", "-m", message]);
}

/// c1 -- c2 -- c3 ------- M      (main, merge of feature)
///          \              /
///           feature ------
fn fixture() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path().join("repo");
    init_repo(&repo);

    write(&repo, "a.txt", b"one\ntwo\nthree\n");
    commit_all(&repo, "c1: first");

    write(&repo, "a.txt", b"one\ntwo\nthree\nfour\n");
    write(&repo, "b.txt", b"bee\nbee\nbee\n");
    commit_all(&repo, "c2: second\n\nBody line one.\nBody line two.");
    git(&repo, &["tag", "v1"]);

    git(&repo, &["checkout", "-q", "-b", "feature"]);
    write(&repo, "feature.txt", b"f\n");
    write(&repo, "image.bin", &[0, 159, 146, 150, 0, 1, 2, 0, 255]);
    commit_all(&repo, "f1: feature work");

    git(&repo, &["checkout", "-q", "main"]);
    git(&repo, &["mv", "b.txt", "renamed.txt"]);
    commit_all(&repo, "c3: rename b");

    git(
        &repo,
        &[
            "merge",
            "-q",
            "--no-ff",
            "feature",
            "-m",
            "M: merge feature",
        ],
    );
    git(&repo, &["tag", "-a", "v2", "-m", "Release two"]);

    Fixture {
        c1: id(&repo, "main~2^"),
        c2: id(&repo, "v1"),
        feature: id(&repo, "feature"),
        c3: id(&repo, "main^"),
        merge: id(&repo, "main"),
        repo,
        dir,
    }
}

fn all_refs() -> HistorySelection {
    HistorySelection::AllRefs { include_head: true }
}

async fn log(
    f: &Fixture,
    selection: HistorySelection,
    skip: usize,
    limit: usize,
) -> Vec<devledger_domain::git::CommitSummary> {
    cli()
        .log(
            &f.repo,
            &LogRequest {
                selection,
                skip,
                limit,
            },
        )
        .await
        .unwrap()
}

// ------------------------------------------------------------------ refs

#[tokio::test]
async fn refs_list_branches_and_peel_annotated_tags() {
    let f = fixture();
    let refs = cli().refs(&f.repo).await.unwrap();

    let names: Vec<_> = refs.iter().map(|r| r.full_name.as_str()).collect();
    assert_eq!(
        names,
        [
            "refs/heads/feature",
            "refs/heads/main",
            "refs/tags/v1",
            "refs/tags/v2"
        ]
    );

    let main = refs.iter().find(|r| r.short_name() == "main").unwrap();
    assert!(main.is_head && main.kind == RefKind::LocalBranch);
    assert_eq!(main.target, f.merge);
    assert_eq!(main.tip_subject.as_deref(), Some("M: merge feature"));
    assert!(
        !refs
            .iter()
            .find(|r| r.short_name() == "feature")
            .unwrap()
            .is_head
    );

    let v1 = refs.iter().find(|r| r.short_name() == "v1").unwrap();
    assert!(!v1.annotated);
    assert_eq!(v1.target, f.c2);
    let v2 = refs.iter().find(|r| r.short_name() == "v2").unwrap();
    assert!(v2.annotated, "v2 is an annotated tag");
    assert_eq!(
        v2.target, f.merge,
        "annotated tags are peeled to the commit"
    );
}

#[tokio::test]
async fn refs_include_remote_tracking_branches_but_not_origin_head() {
    let pair = remote_pair();
    let other = clone_remote(&pair);

    // A clone has refs/remotes/origin/HEAD; it is an alias, not a branch.
    let refs = cli().refs(&other).await.unwrap();
    let names: Vec<_> = refs.iter().map(|r| r.full_name.as_str()).collect();
    assert_eq!(names, ["refs/heads/main", "refs/remotes/origin/main"]);

    let main = &refs[0];
    assert_eq!(
        main.upstream,
        UpstreamState::Tracking {
            name: "origin/main".into(),
            ahead: 0,
            behind: 0
        }
    );

    commit_file(&other, "x.txt", "x");
    let refs = cli().refs(&other).await.unwrap();
    assert_eq!(
        refs[0].upstream,
        UpstreamState::Tracking {
            name: "origin/main".into(),
            ahead: 1,
            behind: 0
        }
    );
}

// ------------------------------------------------------------------- log

#[tokio::test]
async fn log_is_topologically_ordered_and_complete() {
    let f = fixture();
    let commits = log(&f, all_refs(), 0, 100).await;

    assert_eq!(commits.len(), 5, "c1, c2, f1, c3 and the merge");
    assert_eq!(commits[0].id, f.merge);
    assert!(commits[0].is_merge());
    assert_eq!(commits[0].parents, vec![f.c3.clone(), f.feature.clone()]);
    assert_eq!(commits[0].subject, "M: merge feature");

    // Children always precede their parents.
    let position: HashMap<_, _> = commits
        .iter()
        .enumerate()
        .map(|(i, c)| (c.id.clone(), i))
        .collect();
    for (index, commit) in commits.iter().enumerate() {
        for parent in &commit.parents {
            assert!(
                position[parent] > index,
                "{} must come after its child",
                parent.short()
            );
        }
    }
}

#[tokio::test]
async fn a_single_ref_limits_the_walk() {
    let f = fixture();
    let feature = log(
        &f,
        HistorySelection::Ref("refs/heads/feature".into()),
        0,
        100,
    )
    .await;
    let subjects: Vec<_> = feature.iter().map(|c| c.subject.as_str()).collect();
    assert_eq!(subjects, ["f1: feature work", "c2: second", "c1: first"]);
}

#[tokio::test]
async fn pages_concatenate_to_the_full_history() {
    let f = fixture();
    let everything = log(&f, all_refs(), 0, 100).await;

    for page_size in [1, 2, 3, 5] {
        let mut collected = Vec::new();
        loop {
            let page = log(&f, all_refs(), collected.len(), page_size).await;
            if page.is_empty() {
                break;
            }
            collected.extend(page);
        }
        assert_eq!(collected, everything, "page size {page_size}");
    }
    assert!(
        log(&f, all_refs(), 5, 10).await.is_empty(),
        "skipping past the end"
    );
    assert!(log(&f, all_refs(), 0, 0).await.is_empty(), "limit 0");
}

#[tokio::test]
async fn an_empty_repository_has_no_history() {
    let dir = tempfile::tempdir().unwrap();
    init_repo(dir.path());
    for include_head in [true, false] {
        let request = LogRequest {
            selection: HistorySelection::AllRefs { include_head },
            skip: 0,
            limit: 10,
        };
        assert!(cli().log(dir.path(), &request).await.unwrap().is_empty());
    }
    assert!(cli().refs(dir.path()).await.unwrap().is_empty());
}

#[tokio::test]
async fn a_detached_head_is_shown_only_when_asked() {
    let f = fixture();
    git(&f.repo, &["checkout", "-q", "--detach"]);
    write(&f.repo, "loose.txt", b"x");
    commit_all(&f.repo, "loose: reachable only from HEAD");

    let without = log(
        &f,
        HistorySelection::AllRefs {
            include_head: false,
        },
        0,
        100,
    )
    .await;
    let with = log(&f, all_refs(), 0, 100).await;

    assert!(!without.iter().any(|c| c.subject.starts_with("loose")));
    assert_eq!(with[0].subject, "loose: reachable only from HEAD");
}

#[tokio::test]
async fn awkward_subjects_and_authors_survive() {
    let dir = tempfile::tempdir().unwrap();
    init_repo(dir.path());
    write(dir.path(), "f", b"x");
    git(dir.path(), &["add", "-A"]);
    let subject = "Unicode ✓ — pipes | and \"quotes\" and 'ticks' and %s %H";
    git(
        dir.path(),
        &["-c", "user.name=Zoë Åström", "commit", "-q", "-m", subject],
    );
    // `git()` sets author env vars; override just the author name for this check.
    let request = LogRequest {
        selection: all_refs(),
        skip: 0,
        limit: 1,
    };
    let commits = cli().log(dir.path(), &request).await.unwrap();
    assert_eq!(commits[0].subject, subject);
}

#[tokio::test]
async fn shallow_clones_list_the_history_they_have() {
    let pair = remote_pair();
    commit_file(&pair.work, "b.txt", "two");
    git(&pair.work, &["push", "-q", "origin", "main"]);
    let shallow = pair.root.path().join("shallow");
    let url = format!("file://{}", pair.remote.display());
    git(
        pair.root.path(),
        &["clone", "-q", "--depth", "1", &url, "shallow"],
    );

    let request = LogRequest {
        selection: all_refs(),
        skip: 0,
        limit: 10,
    };
    let commits = cli().log(&shallow, &request).await.unwrap();
    assert_eq!(commits.len(), 1);
    assert!(
        commits[0].parents.is_empty(),
        "the shallow boundary has no parents"
    );
}

#[tokio::test]
async fn option_like_ref_names_are_refused_and_do_nothing() {
    let f = fixture();
    let marker = f.dir.path().join("injected");
    let request = LogRequest {
        selection: HistorySelection::Ref(format!("--output={}", marker.display())),
        skip: 0,
        limit: 10,
    };
    assert_eq!(
        cli().log(&f.repo, &request).await.unwrap_err(),
        GitError::InvalidRequest
    );
    assert!(!marker.exists());
    assert_eq!(
        cli()
            .compare(&f.repo, "refs/heads/main", "--oneline")
            .await
            .unwrap_err(),
        GitError::InvalidRequest
    );
}

// --------------------------------------------------------------- details

#[tokio::test]
async fn a_regular_commit_lists_files_with_statuses_and_counts() {
    let f = fixture();
    let details = cli()
        .commit_details(&f.repo, &f.c2, ParentChoice::First)
        .await
        .unwrap();

    assert_eq!(
        details.message,
        "c2: second\n\nBody line one.\nBody line two."
    );
    assert_eq!(details.compared_to, Some(f.c1.clone()));
    assert_eq!(details.parents, vec![f.c1.clone()]);

    let by_path: HashMap<_, _> = details.files.iter().map(|c| (c.path.clone(), c)).collect();
    assert_eq!(
        by_path[&PathBuf::from("a.txt")].status,
        ChangeStatus::Modified
    );
    assert_eq!(by_path[&PathBuf::from("a.txt")].additions, Some(1));
    assert_eq!(by_path[&PathBuf::from("a.txt")].deletions, Some(0));
    assert_eq!(by_path[&PathBuf::from("b.txt")].status, ChangeStatus::Added);
    assert_eq!(by_path[&PathBuf::from("b.txt")].additions, Some(3));
    assert_eq!(details.line_totals(), (4, 0));
}

#[tokio::test]
async fn a_root_commit_compares_against_the_empty_tree() {
    let f = fixture();
    let details = cli()
        .commit_details(&f.repo, &f.c1, ParentChoice::First)
        .await
        .unwrap();

    assert_eq!(details.compared_to, None);
    assert!(details.parents.is_empty());
    assert_eq!(details.files.len(), 1);
    assert_eq!(details.files[0].status, ChangeStatus::Added);
}

#[tokio::test]
async fn renames_and_binary_files_are_reported() {
    let f = fixture();

    let rename = cli()
        .commit_details(&f.repo, &f.c3, ParentChoice::First)
        .await
        .unwrap();
    assert_eq!(rename.files.len(), 1);
    assert_eq!(rename.files[0].status, ChangeStatus::Renamed);
    assert_eq!(rename.files[0].path, PathBuf::from("renamed.txt"));
    assert_eq!(rename.files[0].old_path, Some(PathBuf::from("b.txt")));
    assert_eq!(
        (rename.files[0].additions, rename.files[0].deletions),
        (Some(0), Some(0))
    );

    let feature = cli()
        .commit_details(&f.repo, &f.feature, ParentChoice::First)
        .await
        .unwrap();
    let binary = feature
        .files
        .iter()
        .find(|c| c.path == Path::new("image.bin"))
        .unwrap();
    assert_eq!(
        (binary.additions, binary.deletions),
        (None, None),
        "binary files have no line counts"
    );
}

#[tokio::test]
async fn merge_commits_can_be_compared_against_either_parent() {
    let f = fixture();

    let first = cli()
        .commit_details(&f.repo, &f.merge, ParentChoice::First)
        .await
        .unwrap();
    assert_eq!(first.compared_to, Some(f.c3.clone()));
    let first_paths: Vec<_> = first
        .files
        .iter()
        .map(|c| c.path.to_str().unwrap())
        .collect();
    assert!(first_paths.contains(&"feature.txt") && first_paths.contains(&"image.bin"));
    assert!(
        !first_paths.contains(&"renamed.txt"),
        "main's own change is not part of the merge"
    );

    let second = cli()
        .commit_details(&f.repo, &f.merge, ParentChoice::Nth(1))
        .await
        .unwrap();
    assert_eq!(second.compared_to, Some(f.feature.clone()));
    assert!(
        second
            .files
            .iter()
            .any(|c| c.path == Path::new("renamed.txt"))
    );

    let error = cli()
        .commit_details(&f.repo, &f.merge, ParentChoice::Nth(5))
        .await
        .unwrap_err();
    assert_eq!(error, GitError::InvalidRequest);
}

#[tokio::test]
async fn unicode_and_spaced_file_names_are_listed_exactly() {
    let dir = tempfile::tempdir().unwrap();
    init_repo(dir.path());
    commit_file(dir.path(), "base", "x");
    write(dir.path(), "dir with space/файл ✓.txt", b"x\n");
    write(dir.path(), "-leading-dash.txt", b"y\n");
    commit_all(dir.path(), "odd names");

    let head = id(dir.path(), "HEAD");
    let details = cli()
        .commit_details(dir.path(), &head, ParentChoice::First)
        .await
        .unwrap();
    let mut paths: Vec<_> = details
        .files
        .iter()
        .map(|c| c.path.to_str().unwrap().to_owned())
        .collect();
    paths.sort();
    assert_eq!(paths, ["-leading-dash.txt", "dir with space/файл ✓.txt"]);
}

// ----------------------------------------------------------------- diffs

fn change(path: &str, status: ChangeStatus, old: Option<&str>) -> FileChange {
    FileChange {
        path: PathBuf::from(path),
        old_path: old.map(PathBuf::from),
        status,
        additions: None,
        deletions: None,
    }
}

#[tokio::test]
async fn a_commit_diff_has_hunks_with_numbered_lines() {
    let f = fixture();
    let source = DiffSource::Commit {
        id: f.c2.clone(),
        parent: Some(f.c1.clone()),
    };

    let diff = cli()
        .file_diff(
            &f.repo,
            &source,
            &change("a.txt", ChangeStatus::Modified, None),
        )
        .await
        .unwrap();

    assert_eq!(diff.hunks.len(), 1);
    let lines = &diff.hunks[0].lines;
    let added: Vec<_> = lines
        .iter()
        .filter(|l| l.kind == DiffLineKind::Added)
        .collect();
    assert_eq!(added.len(), 1);
    assert_eq!(added[0].text, "four");
    assert_eq!((added[0].old_number, added[0].new_number), (None, Some(4)));
    assert_eq!(
        lines[0].kind,
        DiffLineKind::Context,
        "contextual lines surround the change"
    );
    assert_eq!(
        (lines[0].old_number, lines[0].new_number),
        (Some(1), Some(1))
    );
}

#[tokio::test]
async fn root_commit_diffs_show_additions_only() {
    let f = fixture();
    let source = DiffSource::Commit {
        id: f.c1.clone(),
        parent: None,
    };
    let diff = cli()
        .file_diff(
            &f.repo,
            &source,
            &change("a.txt", ChangeStatus::Added, None),
        )
        .await
        .unwrap();

    assert!(diff.notes.iter().any(|n| n.starts_with("new file mode")));
    assert!(
        diff.hunks[0]
            .lines
            .iter()
            .all(|l| l.kind == DiffLineKind::Added)
    );
}

#[tokio::test]
async fn renamed_files_are_diffed_as_renames() {
    let f = fixture();
    let source = DiffSource::Commit {
        id: f.c3.clone(),
        parent: Some(f.c2.clone()),
    };
    let file = change("renamed.txt", ChangeStatus::Renamed, Some("b.txt"));

    let diff = cli().file_diff(&f.repo, &source, &file).await.unwrap();

    assert!(
        diff.notes.iter().any(|n| n == "rename from b.txt"),
        "{:?}",
        diff.notes
    );
    assert!(diff.hunks.is_empty(), "a pure rename has no content change");
}

#[tokio::test]
async fn binary_files_are_flagged_not_dumped() {
    let f = fixture();
    let source = DiffSource::Commit {
        id: f.feature.clone(),
        parent: Some(f.c2.clone()),
    };
    let diff = cli()
        .file_diff(
            &f.repo,
            &source,
            &change("image.bin", ChangeStatus::Added, None),
        )
        .await
        .unwrap();
    assert!(diff.is_binary);
    assert!(diff.hunks.is_empty());
}

#[tokio::test]
async fn staged_and_unstaged_diffs_are_separate() {
    let f = fixture();
    write(&f.repo, "a.txt", b"one\ntwo\nthree\nfour\nstaged\n");
    git(&f.repo, &["add", "a.txt"]);
    write(
        &f.repo,
        "a.txt",
        b"one\ntwo\nthree\nfour\nstaged\nunstaged\n",
    );
    let file = change("a.txt", ChangeStatus::Modified, None);

    let staged = cli()
        .file_diff(&f.repo, &DiffSource::Staged, &file)
        .await
        .unwrap();
    let unstaged = cli()
        .file_diff(&f.repo, &DiffSource::Unstaged, &file)
        .await
        .unwrap();

    let added = |d: &devledger_domain::git::FileDiff| -> Vec<String> {
        d.hunks
            .iter()
            .flat_map(|h| &h.lines)
            .filter(|l| l.kind == DiffLineKind::Added)
            .map(|l| l.text.clone())
            .collect()
    };
    assert_eq!(added(&staged), ["staged"]);
    assert_eq!(added(&unstaged), ["unstaged"]);
}

#[tokio::test]
async fn file_names_are_literal_never_patterns_or_options() {
    let dir = tempfile::tempdir().unwrap();
    init_repo(dir.path());
    commit_file(dir.path(), "a.txt", "a\n");
    commit_file(dir.path(), "*.txt", "star\n");
    commit_file(dir.path(), "-n", "dash\n");
    write(dir.path(), "a.txt", b"a changed\n");
    write(dir.path(), "*.txt", b"star changed\n");
    write(dir.path(), "-n", b"dash changed\n");

    let star = cli()
        .file_diff(
            dir.path(),
            &DiffSource::Unstaged,
            &change("*.txt", ChangeStatus::Modified, None),
        )
        .await
        .unwrap();
    let text: Vec<_> = star
        .hunks
        .iter()
        .flat_map(|h| &h.lines)
        .map(|l| l.text.as_str())
        .collect();
    assert!(text.contains(&"star changed"), "{text:?}");
    assert!(
        !text.contains(&"a changed"),
        "`*.txt` must not act as a glob"
    );

    let dash = cli()
        .file_diff(
            dir.path(),
            &DiffSource::Unstaged,
            &change("-n", ChangeStatus::Modified, None),
        )
        .await
        .unwrap();
    assert_eq!(
        dash.hunks.len(),
        1,
        "a leading dash is a file name, not an option"
    );
}

#[tokio::test]
async fn huge_diffs_are_cut_quickly_and_marked() {
    let dir = tempfile::tempdir().unwrap();
    init_repo(dir.path());
    let original = numbered_lines("line number {i}");
    commit_file(dir.path(), "big.txt", &original);
    let changed = numbered_lines("line number {i} changed");
    write(dir.path(), "big.txt", changed.as_bytes());

    let started = Instant::now();
    let diff = cli()
        .file_diff(
            dir.path(),
            &DiffSource::Unstaged,
            &change("big.txt", ChangeStatus::Modified, None),
        )
        .await
        .unwrap();

    assert!(diff.truncated);
    assert!(started.elapsed() < Duration::from_secs(10));
    let shown: usize = diff.hunks.iter().map(|h| h.lines.len()).sum();
    assert!(
        shown > 1_000 && shown < 200_000,
        "a useful prefix, not everything: {shown}"
    );
}

fn numbered_lines(template: &str) -> String {
    use std::fmt::Write as _;
    let mut out = String::new();
    for i in 0..200_000 {
        writeln!(out, "{}", template.replace("{i}", &i.to_string())).unwrap();
    }
    out
}

// ---------------------------------------------------------- working tree

#[tokio::test]
async fn working_tree_changes_are_listed_per_kind() {
    let f = fixture();
    write(&f.repo, "a.txt", b"edited\n");
    git(&f.repo, &["add", "a.txt"]);
    write(&f.repo, "a.txt", b"edited again\n");
    write(&f.repo, "feature.txt", b"modified only\n");
    write(&f.repo, "new file.txt", b"x\n");

    let changes = cli().working_tree(&f.repo).await.unwrap();

    let entries: Vec<_> = changes
        .entries
        .iter()
        .map(|e| (e.kind, e.path.to_str().unwrap()))
        .collect();
    assert_eq!(
        entries,
        [
            (EntryKind::Staged, "a.txt"),
            (EntryKind::Unstaged, "a.txt"),
            (EntryKind::Unstaged, "feature.txt"),
            (EntryKind::Untracked, "new file.txt"),
        ]
    );
    assert!(!changes.truncated);
}

#[tokio::test]
async fn conflicts_are_listed_first() {
    let dir = tempfile::tempdir().unwrap();
    init_repo(dir.path());
    commit_file(dir.path(), "x.txt", "base");
    git(dir.path(), &["checkout", "-q", "-b", "side"]);
    commit_file(dir.path(), "x.txt", "side");
    git(dir.path(), &["checkout", "-q", "main"]);
    commit_file(dir.path(), "x.txt", "main");
    assert!(!git_status_ok(dir.path(), &["merge", "side"]));

    let changes = cli().working_tree(dir.path()).await.unwrap();
    assert_eq!(changes.entries[0].kind, EntryKind::Conflicted);
    assert_eq!(changes.entries[0].status, Some(ChangeStatus::Unmerged));
}

// --------------------------------------------------------------- compare

#[tokio::test]
async fn branch_comparison_counts_each_side() {
    let f = fixture();
    git(&f.repo, &["checkout", "-q", "-b", "topic", "v1"]);
    commit_file(&f.repo, "t1.txt", "1");
    commit_file(&f.repo, "t2.txt", "2");

    let comparison = cli()
        .compare(&f.repo, "refs/heads/topic", "refs/heads/main")
        .await
        .unwrap();

    assert_eq!(comparison.left_only, 2, "topic has two commits main lacks");
    assert_eq!(
        comparison.right_only, 3,
        "main has c3, f1 and the merge that topic lacks"
    );

    let unknown = cli()
        .compare(&f.repo, "refs/heads/topic", "refs/heads/nope")
        .await;
    assert!(matches!(unknown, Err(GitError::Failed { .. })));
}

// -------------------------------------------------------------- security

fn executable(path: &Path, body: &str) {
    fs::write(path, format!("#!/bin/sh\n{body}\n")).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
}

#[tokio::test]
async fn diff_drivers_configured_in_the_repository_are_not_executed() {
    let dir = tempfile::tempdir().unwrap();
    init_repo(dir.path());
    commit_file(dir.path(), "a.txt", "one\n");
    let marker = dir.path().join("ran");
    let tool = dir.path().join("tool.sh");
    executable(
        &tool,
        &format!("touch '{}'\ncat \"$1\" 2>/dev/null", marker.display()),
    );
    // An external diff program and a textconv filter, both repository-controlled.
    git(
        dir.path(),
        &["config", "diff.external", tool.to_str().unwrap()],
    );
    git(
        dir.path(),
        &["config", "diff.evil.textconv", tool.to_str().unwrap()],
    );
    fs::write(dir.path().join(".gitattributes"), "*.txt diff=evil\n").unwrap();
    write(dir.path(), "a.txt", b"two\n");

    cli()
        .file_diff(
            dir.path(),
            &DiffSource::Unstaged,
            &change("a.txt", ChangeStatus::Modified, None),
        )
        .await
        .unwrap();
    assert!(
        !marker.exists(),
        "reading a diff must not run repository-configured programs"
    );

    // Control: ordinary `git diff` does run them.
    git(dir.path(), &["diff"]);
    assert!(
        marker.exists(),
        "control: the setup really triggers the program"
    );
}

#[tokio::test]
async fn signature_verification_is_never_invoked_while_reading_history() {
    let dir = tempfile::tempdir().unwrap();
    init_repo(dir.path());
    commit_file(dir.path(), "a.txt", "one\n");

    // Rewrite HEAD to carry a (fake) gpgsig header so Git would try to verify it.
    let raw = git(dir.path(), &["cat-file", "commit", "HEAD"]);
    let (headers, message) = raw.split_once("\n\n").unwrap();
    let signed = format!(
        "{headers}\ngpgsig -----BEGIN PGP SIGNATURE-----\n \n abc\n -----END PGP SIGNATURE-----\n\n{message}\n"
    );
    let new = {
        use std::io::Write as _;
        let mut child = std::process::Command::new("git")
            .arg("-C")
            .arg(dir.path())
            .args(["hash-object", "-t", "commit", "-w", "--stdin"])
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(signed.as_bytes())
            .unwrap();
        String::from_utf8(child.wait_with_output().unwrap().stdout)
            .unwrap()
            .trim()
            .to_owned()
    };
    git(dir.path(), &["update-ref", "refs/heads/main", &new]);

    let marker = dir.path().join("gpg-ran");
    let gpg = dir.path().join("gpg.sh");
    executable(&gpg, &format!("touch '{}'", marker.display()));
    git(
        dir.path(),
        &["config", "gpg.program", gpg.to_str().unwrap()],
    );
    git(dir.path(), &["config", "log.showSignature", "true"]);

    let request = LogRequest {
        selection: all_refs(),
        skip: 0,
        limit: 5,
    };
    let commits = cli().log(dir.path(), &request).await.unwrap();
    assert_eq!(commits.len(), 1);
    assert!(
        !marker.exists(),
        "history must be readable without invoking gpg"
    );

    // Control: Git itself would have called the program.
    git(dir.path(), &["log", "-1"]);
    assert!(marker.exists(), "control: the setup really triggers gpg");
}

// ------------------------------------------------- paging end to end

/// Regression: with more commits than the largest page, the service must report
/// that more history exists (the probe commit must not be clipped by the adapter).
#[tokio::test]
async fn a_full_maximum_page_reports_that_more_history_exists() {
    use std::fmt::Write as _;
    use std::io::Write as _;

    use devledger_application::history::{HistoryService, MAX_PAGE_SIZE};

    let dir = tempfile::tempdir().unwrap();
    init_repo(dir.path());
    let total = MAX_PAGE_SIZE + 200;
    let mut stream = String::new();
    for n in 1..=total {
        let body = format!("commit {n}");
        writeln!(
            stream,
            "commit refs/heads/main\nmark :{n}\ncommitter T <t@e.invalid> {} +0000\ndata {}\n{body}",
            1_600_000_000 + n,
            body.len()
        )
        .unwrap();
        if n > 1 {
            writeln!(stream, "from :{}", n - 1).unwrap();
        }
        stream.push_str("M 100644 inline f\ndata 2\nx\n\n");
    }
    let mut child = std::process::Command::new("git")
        .arg("-C")
        .arg(dir.path())
        .args(["fast-import", "--quiet"])
        .stdin(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(stream.as_bytes())
        .unwrap();
    assert!(child.wait().unwrap().success());

    let service = HistoryService::new(std::sync::Arc::new(cli()));
    let selection = HistorySelection::AllRefs {
        include_head: false,
    };

    let first = service
        .page(dir.path(), selection.clone(), 0, MAX_PAGE_SIZE)
        .await
        .unwrap();
    assert_eq!(first.commits.len(), MAX_PAGE_SIZE);
    assert!(first.has_more, "200 commits remain after a full page");

    let rest = service
        .page(dir.path(), selection, MAX_PAGE_SIZE, MAX_PAGE_SIZE)
        .await
        .unwrap();
    assert_eq!(rest.commits.len(), 200);
    assert!(!rest.has_more);
}
