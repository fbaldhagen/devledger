//! Real Git + real scanner + real SQLite, wired the way the application does.

mod common;

use std::fs;
use std::path::Path;
use std::sync::Arc;

use common::*;
use devledger_application::ApplicationError;
use devledger_application::cancel::CancelToken;
use devledger_application::discovery::{DiscoveryConfig, DiscoveryIssueKind, DiscoveryService};
use devledger_application::ports::{CheckoutState, GitError, RepositoryStore};
use devledger_infrastructure::clock::SystemClock;
use devledger_infrastructure::discovery::FsScanner;
use devledger_infrastructure::persistence::SqliteStore;

struct World {
    service: DiscoveryService,
    store: Arc<SqliteStore>,
    workspace: tempfile::TempDir,
}

fn world() -> World {
    let workspace = tempfile::tempdir().unwrap();
    let store = Arc::new(SqliteStore::open_in_memory().unwrap());
    let service = DiscoveryService::new(
        store.clone(),
        Arc::new(FsScanner::default()),
        Arc::new(cli()),
        store.clone(),
        store.clone(),
        Arc::new(SystemClock),
        DiscoveryConfig::default(),
    );
    service.add_root(workspace.path()).unwrap();
    World {
        service,
        store,
        workspace,
    }
}

fn make_repo(world: &World, relative: &str, origin: Option<&str>) -> std::path::PathBuf {
    let path = world.workspace.path().join(relative);
    init_repo(&path);
    commit_file(&path, "a.txt", "x");
    if let Some(url) = origin {
        git(&path, &["remote", "add", "origin", url]);
    }
    path
}

#[tokio::test]
async fn discovers_registers_and_groups_real_repositories() {
    let w = world();
    make_repo(
        &w,
        "app",
        Some("https://user:token@github.com/Octo/App.git"),
    );
    make_repo(
        &w,
        "clients/app copy é",
        Some("git@github.com:octo/app.git"),
    );
    make_repo(&w, "scratch", None);
    make_repo(&w, "elsewhere", Some("https://gitlab.com/x/y.git"));
    fs::create_dir_all(w.workspace.path().join("not a repo/src")).unwrap();

    let report = w
        .service
        .scan_and_register(CancelToken::new())
        .await
        .unwrap();

    assert_eq!(report.repositories_found, 4);
    assert_eq!(report.added.len(), 4);
    assert!(report.issues.is_empty(), "{:?}", report.issues);

    let repositories = w.store.list_repositories().unwrap();
    assert_eq!(
        repositories.len(),
        3,
        "two clones of one remote share a repository"
    );
    let github = repositories.iter().find(|r| r.remote.is_some()).unwrap();
    let remote = github.remote.as_ref().unwrap();
    assert_eq!(
        (remote.owner.as_str(), github.name.as_str()),
        ("Octo", "App")
    );
    assert_eq!(remote.url.as_deref(), Some("https://github.com/Octo/App"));
    assert!(
        !format!("{repositories:?}").contains("token"),
        "credentials never reach storage"
    );
}

#[tokio::test]
async fn rescanning_is_idempotent_and_picks_up_new_repositories() {
    let w = world();
    make_repo(&w, "one", None);
    w.service
        .scan_and_register(CancelToken::new())
        .await
        .unwrap();

    make_repo(&w, "two", None);
    let second = w
        .service
        .scan_and_register(CancelToken::new())
        .await
        .unwrap();

    assert_eq!((second.already_known, second.added.len()), (1, 1));
    assert_eq!(w.service.check_checkouts().await.unwrap().len(), 2);
}

#[tokio::test]
async fn exclusions_keep_directories_out_of_discovery() {
    let w = world();
    make_repo(&w, "keep", None);
    make_repo(&w, "private/secret", None);
    w.service
        .add_exclusion(&w.workspace.path().join("private"))
        .unwrap();

    let report = w
        .service
        .scan_and_register(CancelToken::new())
        .await
        .unwrap();

    assert_eq!(report.added.len(), 1);
    assert_eq!(
        report.added[0].checkout.path,
        w.workspace.path().join("keep")
    );
}

#[tokio::test]
async fn a_fake_git_directory_is_reported_not_registered() {
    let w = world();
    make_repo(&w, "real", None);
    fs::create_dir_all(w.workspace.path().join("fake/.git")).unwrap(); // empty, invalid

    let report = w
        .service
        .scan_and_register(CancelToken::new())
        .await
        .unwrap();

    assert_eq!(report.added.len(), 1);
    assert_eq!(report.issues.len(), 1);
    assert_eq!(
        report.issues[0].kind,
        DiscoveryIssueKind::Git(GitError::NotARepository)
    );
}

#[tokio::test]
async fn manual_registration_accepts_subdirectories_and_rejects_the_rest() {
    let w = world();
    let repo = make_repo(&w, "app", Some("https://github.com/octo/app.git"));
    let outside = tempfile::tempdir().unwrap();
    let sub = repo.join("src/deep");
    fs::create_dir_all(&sub).unwrap();

    let registered = w.service.register_manually(&sub).await.unwrap();
    assert_eq!(registered.checkout.path, fs::canonicalize(&repo).unwrap());
    assert!(registered.repository.remote.is_some());

    let again = w.service.register_manually(&repo).await;
    assert!(matches!(again, Err(ApplicationError::Conflict { .. })));

    let not_git = w.service.register_manually(outside.path()).await;
    assert!(matches!(
        not_git,
        Err(ApplicationError::Git(GitError::NotARepository))
    ));
}

#[tokio::test]
async fn moved_or_deleted_checkouts_are_detected() {
    let w = world();
    let gone = make_repo(&w, "gone", None);
    make_repo(&w, "stays", None);
    w.service
        .scan_and_register(CancelToken::new())
        .await
        .unwrap();

    fs::remove_dir_all(&gone).unwrap();
    let health = w.service.check_checkouts().await.unwrap();

    let state_of = |path: &Path| {
        health
            .iter()
            .find(|h| h.checkout.path == path)
            .unwrap()
            .state
    };
    assert_eq!(state_of(&gone), CheckoutState::PathMissing);
    assert_eq!(
        state_of(&w.workspace.path().join("stays")),
        CheckoutState::Available
    );
}

#[tokio::test]
async fn a_cancelled_scan_changes_nothing() {
    let w = world();
    make_repo(&w, "app", None);
    let cancel = CancelToken::new();
    cancel.cancel();

    let report = w.service.scan_and_register(cancel).await.unwrap();

    assert!(report.cancelled);
    assert!(w.store.list_repositories().unwrap().is_empty());
}
