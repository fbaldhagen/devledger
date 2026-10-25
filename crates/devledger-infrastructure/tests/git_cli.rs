//! The Git adapter against real repositories created in temporary directories.

mod common;

use std::fs;
use std::path::PathBuf;
use std::time::{Duration, SystemTime};

use common::*;
use devledger_application::ports::{GitClient, GitError};
use devledger_domain::git::{
    CommitId, Divergence, HeadState, InProgressOperation, UpstreamState, WorkingTreeStatus,
};
use devledger_infrastructure::git::MIN_GIT_VERSION;

#[tokio::test]
async fn installed_git_is_supported() {
    let version = cli()
        .verify()
        .await
        .expect("git is installed and recent enough");
    assert!(version >= MIN_GIT_VERSION);
}

#[tokio::test]
async fn an_empty_repository_is_unborn_and_clean() {
    let dir = tempfile::tempdir().unwrap();
    init_repo(dir.path());

    let snapshot = cli().inspect(dir.path()).await.unwrap();

    assert_eq!(
        snapshot.head,
        HeadState::Unborn {
            branch: "main".into()
        }
    );
    assert_eq!(snapshot.upstream, UpstreamState::NotConfigured);
    assert!(snapshot.working_tree.is_clean());
    assert!(snapshot.remotes.is_empty());
    assert!(!snapshot.is_shallow);
    assert_eq!(snapshot.operation, None);
}

#[tokio::test]
async fn a_committed_repository_reports_its_head_commit() {
    let dir = tempfile::tempdir().unwrap();
    init_repo(dir.path());
    commit_file(dir.path(), "a.txt", "one");

    let snapshot = cli().inspect(dir.path()).await.unwrap();

    let expected = CommitId::parse(&git(dir.path(), &["rev-parse", "HEAD"])).unwrap();
    assert_eq!(
        snapshot.head,
        HeadState::Branch {
            name: "main".into(),
            commit: expected
        }
    );
    assert!(snapshot.working_tree.is_clean());
    assert_eq!(snapshot.root, fs::canonicalize(dir.path()).unwrap());
}

#[tokio::test]
async fn staged_unstaged_and_untracked_changes_are_counted_separately() {
    let dir = tempfile::tempdir().unwrap();
    init_repo(dir.path());
    commit_file(dir.path(), "tracked.txt", "v1");
    commit_file(dir.path(), "both.txt", "v1");

    fs::write(dir.path().join("tracked.txt"), "v2").unwrap(); // unstaged
    fs::write(dir.path().join("staged.txt"), "new").unwrap(); // staged (new)
    git(dir.path(), &["add", "staged.txt"]);
    fs::write(dir.path().join("both.txt"), "v2").unwrap(); // staged ...
    git(dir.path(), &["add", "both.txt"]);
    fs::write(dir.path().join("both.txt"), "v3").unwrap(); // ... and unstaged
    fs::write(dir.path().join("untracked.txt"), "x").unwrap();
    fs::create_dir(dir.path().join("untracked dir")).unwrap();
    fs::write(dir.path().join("untracked dir/inner.txt"), "x").unwrap();

    let snapshot = cli().inspect(dir.path()).await.unwrap();

    assert_eq!(
        snapshot.working_tree,
        WorkingTreeStatus {
            staged: 2,
            unstaged: 2,
            untracked: 2,
            conflicted: 0
        }
    );
}

#[tokio::test]
async fn detached_head_is_reported() {
    let dir = tempfile::tempdir().unwrap();
    init_repo(dir.path());
    commit_file(dir.path(), "a.txt", "one");
    git(dir.path(), &["checkout", "-q", "--detach"]);

    let snapshot = cli().inspect(dir.path()).await.unwrap();

    assert!(matches!(snapshot.head, HeadState::Detached { .. }));
    assert_eq!(snapshot.upstream, UpstreamState::NotConfigured);
}

#[tokio::test]
async fn upstream_relationships_are_distinguished() {
    let pair = remote_pair();
    let client = cli();

    // In sync.
    let snapshot = client.inspect(&pair.work).await.unwrap();
    assert_eq!(snapshot.upstream.divergence(), Some(Divergence::InSync));

    // Ahead: a local commit that is not pushed. The tree stays clean.
    commit_file(&pair.work, "local.txt", "x");
    let snapshot = client.inspect(&pair.work).await.unwrap();
    assert_eq!(snapshot.upstream.divergence(), Some(Divergence::Ahead(1)));
    assert!(
        snapshot.working_tree.is_clean(),
        "an unpushed commit is not an uncommitted change"
    );

    // Diverged: someone else pushes, we fetch.
    let other = clone_remote(&pair);
    commit_file(&other, "remote.txt", "y");
    git(&other, &["push", "-q", "origin", "main"]);
    git(&pair.work, &["fetch", "-q"]);
    let snapshot = client.inspect(&pair.work).await.unwrap();
    assert_eq!(
        snapshot.upstream.divergence(),
        Some(Divergence::Diverged {
            ahead: 1,
            behind: 1
        })
    );

    // Behind: drop the local commit.
    git(&pair.work, &["reset", "-q", "--hard", "origin/main~1"]);
    let snapshot = client.inspect(&pair.work).await.unwrap();
    assert_eq!(snapshot.upstream.divergence(), Some(Divergence::Behind(1)));
}

#[tokio::test]
async fn a_deleted_remote_branch_is_reported_as_gone() {
    let pair = remote_pair();
    git(&pair.work, &["checkout", "-q", "-b", "topic"]);
    commit_file(&pair.work, "t.txt", "t");
    git(&pair.work, &["push", "-q", "-u", "origin", "topic"]);

    let other = clone_remote(&pair);
    git(&other, &["push", "-q", "origin", "--delete", "topic"]);
    git(&pair.work, &["fetch", "-q", "--prune"]);

    let snapshot = cli().inspect(&pair.work).await.unwrap();
    assert_eq!(
        snapshot.upstream,
        UpstreamState::Gone {
            name: "origin/topic".into()
        }
    );
    assert_eq!(snapshot.upstream.divergence(), None);
}

#[tokio::test]
async fn remotes_are_listed_without_credentials() {
    let dir = tempfile::tempdir().unwrap();
    init_repo(dir.path());
    git(
        dir.path(),
        &[
            "remote",
            "add",
            "origin",
            "https://user:s3cret@github.com/o/r.git",
        ],
    );
    git(
        dir.path(),
        &["remote", "add", "fork", "git@github.com:me/r.git"],
    );

    let remotes = cli().remotes(dir.path()).await.unwrap();

    assert_eq!(remotes.len(), 2);
    assert_eq!(remotes[0].name, "fork");
    let origin = &remotes[1];
    assert_eq!(
        origin.fetch_url.as_deref(),
        Some("https://github.com/o/r.git")
    );
    assert!(!format!("{remotes:?}").contains("s3cret"));
}

#[tokio::test]
async fn a_repository_without_remotes_has_an_empty_list() {
    let dir = tempfile::tempdir().unwrap();
    init_repo(dir.path());
    assert!(cli().remotes(dir.path()).await.unwrap().is_empty());
}

fn conflicting_branches(dir: &std::path::Path) {
    init_repo(dir);
    commit_file(dir, "x.txt", "base");
    git(dir, &["checkout", "-q", "-b", "feature"]);
    commit_file(dir, "x.txt", "feature");
    git(dir, &["checkout", "-q", "main"]);
    commit_file(dir, "x.txt", "main");
}

#[tokio::test]
async fn a_conflicted_merge_is_visible() {
    let dir = tempfile::tempdir().unwrap();
    conflicting_branches(dir.path());
    assert!(
        !git_status_ok(dir.path(), &["merge", "feature"]),
        "the merge must conflict"
    );

    let snapshot = cli().inspect(dir.path()).await.unwrap();

    assert_eq!(snapshot.operation, Some(InProgressOperation::Merge));
    assert_eq!(snapshot.working_tree.conflicted, 1);
    assert!(matches!(snapshot.head, HeadState::Branch { .. }));
}

#[tokio::test]
async fn a_conflicted_rebase_is_visible() {
    let dir = tempfile::tempdir().unwrap();
    conflicting_branches(dir.path());
    git(dir.path(), &["checkout", "-q", "feature"]);
    assert!(
        !git_status_ok(dir.path(), &["rebase", "main"]),
        "the rebase must conflict"
    );

    let snapshot = cli().inspect(dir.path()).await.unwrap();

    assert_eq!(snapshot.operation, Some(InProgressOperation::Rebase));
    assert_eq!(snapshot.working_tree.conflicted, 1);
    assert!(matches!(snapshot.head, HeadState::Detached { .. }));
}

#[tokio::test]
async fn shallow_clones_are_flagged() {
    let pair = remote_pair();
    commit_file(&pair.work, "b.txt", "two");
    git(&pair.work, &["push", "-q", "origin", "main"]);

    let shallow = pair.root.path().join("shallow");
    let url = format!("file://{}", pair.remote.display());
    git(
        pair.root.path(),
        &["clone", "-q", "--depth", "1", &url, "shallow"],
    );

    let snapshot = cli().inspect(&shallow).await.unwrap();
    assert!(snapshot.is_shallow);
    assert!(!cli().inspect(&pair.work).await.unwrap().is_shallow);
}

#[tokio::test]
async fn unusual_paths_and_subdirectories_work() {
    let parent = tempfile::tempdir().unwrap();
    let repo = parent.path().join("my répo — ünïcode (v2)");
    init_repo(&repo);
    commit_file(&repo, "deep dir/файл name.txt", "x");
    fs::write(repo.join("deep dir/new file.txt"), "y").unwrap();
    let client = cli();

    let from_subdirectory = repo.join("deep dir");
    let root = client.locate_work_tree(&from_subdirectory).await.unwrap();
    assert_eq!(root, fs::canonicalize(&repo).unwrap());

    let snapshot = client.inspect(&from_subdirectory).await.unwrap();
    assert_eq!(snapshot.working_tree.untracked, 1);
    assert_eq!(snapshot.root, root);
}

#[tokio::test]
async fn failures_are_classified() {
    let plain = tempfile::tempdir().unwrap();
    let client = cli();

    assert_eq!(
        client.inspect(plain.path()).await.unwrap_err(),
        GitError::NotARepository
    );
    assert_eq!(
        client.locate_work_tree(plain.path()).await.unwrap_err(),
        GitError::NotARepository
    );

    let missing: PathBuf = plain.path().join("does not exist");
    assert_eq!(
        client.inspect(&missing).await.unwrap_err(),
        GitError::PathUnavailable
    );

    let bare = plain.path().join("bare.git");
    fs::create_dir(&bare).unwrap();
    git(&bare, &["init", "-q", "--bare"]);
    assert_eq!(
        client.locate_work_tree(&bare).await.unwrap_err(),
        GitError::NoWorkTree
    );
}

#[tokio::test]
async fn inspecting_never_modifies_the_repository() {
    let dir = tempfile::tempdir().unwrap();
    init_repo(dir.path());
    commit_file(dir.path(), "a.txt", "one");

    // Make the file "stat-dirty": same content, newer timestamp. A normal
    // `git status` would opportunistically rewrite the index to cache this.
    let file = fs::OpenOptions::new()
        .write(true)
        .open(dir.path().join("a.txt"))
        .unwrap();
    file.set_modified(SystemTime::now() + Duration::from_secs(5))
        .unwrap();
    drop(file);

    let index = dir.path().join(".git/index");
    let before = fs::read(&index).unwrap();

    let snapshot = cli().inspect(dir.path()).await.unwrap();

    assert!(snapshot.working_tree.is_clean());
    assert_eq!(fs::read(&index).unwrap(), before, "index must be untouched");
    assert!(!dir.path().join(".git/index.lock").exists());

    // Control: plain `git status` does rewrite it, so the check above means something.
    git(dir.path(), &["status", "--porcelain"]);
    assert_ne!(
        fs::read(&index).unwrap(),
        before,
        "control: ordinary git refreshes the index"
    );
}

#[tokio::test]
async fn a_hostile_fsmonitor_setting_is_not_executed() {
    use std::os::unix::fs::PermissionsExt as _;

    let dir = tempfile::tempdir().unwrap();
    init_repo(dir.path());
    commit_file(dir.path(), "a.txt", "one");

    let marker = dir.path().join("pwned");
    let hook = dir.path().join("hook.sh");
    fs::write(
        &hook,
        format!("#!/bin/sh\ntouch '{}'\nprintf '\\0'\n", marker.display()),
    )
    .unwrap();
    fs::set_permissions(&hook, fs::Permissions::from_mode(0o755)).unwrap();
    git(
        dir.path(),
        &["config", "core.fsmonitor", hook.to_str().unwrap()],
    );

    cli().inspect(dir.path()).await.unwrap();
    assert!(
        !marker.exists(),
        "inspection must not run repository-configured programs"
    );

    // Control: Git itself would have run the program.
    git(dir.path(), &["status", "--porcelain"]);
    assert!(marker.exists(), "control: the hook setup actually works");
}

#[tokio::test]
async fn many_concurrent_inspections_complete() {
    let parent = tempfile::tempdir().unwrap();
    let mut paths = Vec::new();
    for i in 0..12 {
        let repo = parent.path().join(format!("repo-{i}"));
        init_repo(&repo);
        commit_file(&repo, "a.txt", "x");
        paths.push(repo);
    }

    let client =
        devledger_infrastructure::git::GitCli::new(devledger_infrastructure::git::GitCliConfig {
            max_processes: 2,
            env: git_env(),
            ..Default::default()
        });
    let mut tasks = tokio::task::JoinSet::new();
    for path in paths {
        let client = client.clone();
        tasks.spawn(async move { client.inspect(&path).await });
    }
    let mut completed = 0;
    while let Some(result) = tasks.join_next().await {
        assert!(result.unwrap().unwrap().working_tree.is_clean());
        completed += 1;
    }
    assert_eq!(completed, 12);
}
