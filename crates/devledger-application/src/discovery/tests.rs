use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use devledger_domain::repositories::Provider;

use super::*;
use crate::cancel::CancelToken;
use crate::error::ApplicationError;
use crate::ports::{
    CheckoutState, CheckoutStore, GitError, RepositoryStore, ScanIssue, ScanIssueKind,
};
use crate::testing::{FakeGit, FakeScanner, InMemoryStore, TickingClock};

struct Fixture {
    service: DiscoveryService,
    store: Arc<InMemoryStore>,
    scanner: Arc<FakeScanner>,
    git: Arc<FakeGit>,
}

fn fixture(scanner: FakeScanner, git: FakeGit, max_concurrent: usize) -> Fixture {
    let store = Arc::new(InMemoryStore::default());
    let (scanner, git) = (Arc::new(scanner), Arc::new(git));
    let service = DiscoveryService::new(
        store.clone(),
        scanner.clone(),
        git.clone(),
        store.clone(),
        store.clone(),
        Arc::new(TickingClock::default()),
        DiscoveryConfig {
            max_concurrent_inspections: max_concurrent,
        },
    );
    service.add_root(Path::new("/src")).unwrap();
    Fixture {
        service,
        store,
        scanner,
        git,
    }
}

const URL: &str = "https://github.com/octo/app.git";

#[tokio::test]
async fn nothing_happens_without_roots() {
    let store = Arc::new(InMemoryStore::default());
    let scanner = Arc::new(FakeScanner::default());
    let service = DiscoveryService::new(
        store.clone(),
        scanner.clone(),
        Arc::new(FakeGit::default()),
        store.clone(),
        store,
        Arc::new(TickingClock::default()),
        DiscoveryConfig::default(),
    );

    let report = service.scan_and_register(CancelToken::new()).await.unwrap();
    assert_eq!(report, DiscoveryReport::default());
    assert_eq!(scanner.scans.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn registers_a_github_repository_with_its_remote_identity() {
    let f = fixture(
        FakeScanner::finding(&["/src/app"]),
        FakeGit::default().with_remote("/src/app", Some("https://token@github.com/Octo/App.git")),
        4,
    );

    let report = f
        .service
        .scan_and_register(CancelToken::new())
        .await
        .unwrap();

    assert_eq!((report.roots_scanned, report.repositories_found), (1, 1));
    let added = &report.added[0];
    assert!(added.repository_created);
    assert_eq!(added.repository.name.as_str(), "App");
    let remote = added.repository.remote.as_ref().unwrap();
    assert_eq!(
        (remote.provider, remote.owner.as_str()),
        (Provider::GitHub, "Octo")
    );
    assert_eq!(
        remote.url.as_deref(),
        Some("https://github.com/Octo/App"),
        "credentials dropped"
    );
    assert_eq!(added.checkout.repository_id, Some(added.repository.id));
    assert_eq!(f.store.list_checkouts().unwrap().len(), 1);
}

#[tokio::test]
async fn several_checkouts_of_one_remote_share_a_repository() {
    let f = fixture(
        FakeScanner::finding(&["/src/app", "/src/app-hotfix"]),
        FakeGit::default()
            .with_remote("/src/app", Some(URL))
            .with_remote("/src/app-hotfix", Some("git@github.com:OCTO/app.git")),
        4,
    );

    let report = f
        .service
        .scan_and_register(CancelToken::new())
        .await
        .unwrap();

    assert_eq!(report.added.len(), 2);
    assert_eq!(
        report.added.iter().filter(|a| a.repository_created).count(),
        1
    );
    assert_eq!(report.added[0].repository.id, report.added[1].repository.id);
    assert_eq!(f.store.list_repositories().unwrap().len(), 1);
}

#[tokio::test]
async fn repositories_without_a_github_remote_become_local_only() {
    let f = fixture(
        FakeScanner::finding(&["/src/notes", "/src/other"]),
        FakeGit::default()
            .with_remote("/src/notes", None)
            .with_remote("/src/other", Some("https://gitlab.com/x/y.git")),
        4,
    );

    let report = f
        .service
        .scan_and_register(CancelToken::new())
        .await
        .unwrap();

    let names: Vec<_> = report
        .added
        .iter()
        .map(|a| a.repository.name.as_str())
        .collect();
    assert_eq!(names, ["notes", "other"]);
    assert!(report.added.iter().all(|a| a.repository.remote.is_none()));
}

#[tokio::test]
async fn known_repositories_cost_no_git_calls_and_are_marked_seen() {
    let f = fixture(
        FakeScanner::finding(&["/src/app"]),
        FakeGit::default().with_remote("/src/app", Some(URL)),
        4,
    );
    f.service
        .scan_and_register(CancelToken::new())
        .await
        .unwrap();
    let calls_after_first = f.git.remote_calls.load(Ordering::SeqCst);

    let second = f
        .service
        .scan_and_register(CancelToken::new())
        .await
        .unwrap();

    assert_eq!((second.already_known, second.added.len()), (1, 0));
    assert_eq!(f.git.remote_calls.load(Ordering::SeqCst), calls_after_first);
    assert_eq!(f.store.touched().len(), 1);
    assert_eq!(f.store.list_repositories().unwrap().len(), 1);
}

#[tokio::test]
async fn one_failing_repository_does_not_block_the_others() {
    let f = fixture(
        FakeScanner::finding(&["/src/broken", "/src/fine"]),
        FakeGit::default()
            .failing("/src/broken", GitError::UnsafeRepository)
            .with_remote("/src/fine", Some(URL)),
        4,
    );

    let report = f
        .service
        .scan_and_register(CancelToken::new())
        .await
        .unwrap();

    assert_eq!(report.added.len(), 1);
    assert_eq!(
        report.issues,
        vec![DiscoveryIssue {
            path: PathBuf::from("/src/broken"),
            kind: DiscoveryIssueKind::Git(GitError::UnsafeRepository),
        }]
    );
}

#[tokio::test]
async fn scan_problems_are_reported_alongside_results() {
    let scanner = FakeScanner::finding(&["/src/app"]);
    scanner.report.lock().unwrap().issues.push(ScanIssue {
        path: PathBuf::from("/gone"),
        kind: ScanIssueKind::RootMissing,
    });
    scanner.report.lock().unwrap().truncated = true;
    let f = fixture(scanner, FakeGit::default().with_remote("/src/app", None), 4);

    let report = f
        .service
        .scan_and_register(CancelToken::new())
        .await
        .unwrap();

    assert!(report.truncated);
    assert_eq!(report.added.len(), 1);
    assert_eq!(
        report.issues[0].kind,
        DiscoveryIssueKind::Scan(ScanIssueKind::RootMissing)
    );
}

#[tokio::test]
async fn a_cancelled_run_registers_nothing() {
    let f = fixture(FakeScanner::finding(&["/src/app"]), FakeGit::default(), 4);
    let cancel = CancelToken::new();
    cancel.cancel();

    let report = f.service.scan_and_register(cancel).await.unwrap();

    assert!(report.cancelled);
    assert!(report.added.is_empty());
    assert!(f.store.list_checkouts().unwrap().is_empty());
    assert_eq!(f.git.remote_calls.load(Ordering::SeqCst), 0);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn inspections_never_exceed_the_configured_concurrency() {
    let paths: Vec<String> = (0..24).map(|i| format!("/src/repo-{i:02}")).collect();
    let refs: Vec<&str> = paths.iter().map(String::as_str).collect();
    let git = FakeGit {
        delay: Duration::from_millis(20),
        ..FakeGit::default()
    };
    let f = fixture(FakeScanner::finding(&refs), git, 3);

    let report = f
        .service
        .scan_and_register(CancelToken::new())
        .await
        .unwrap();

    assert_eq!(report.added.len(), 24);
    let peak = f.git.max_in_flight.load(Ordering::SeqCst);
    assert!(peak <= 3, "peak concurrency was {peak}");
    assert!(peak >= 2, "work should overlap, peak was {peak}");
}

#[tokio::test]
async fn manual_registration_resolves_the_work_tree_root() {
    let f = fixture(
        FakeScanner::default(),
        FakeGit::default().with_remote("/src/app", Some(URL)),
        4,
    );
    f.git.roots.lock().unwrap().insert(
        PathBuf::from("/src/app/crates/x"),
        Ok(PathBuf::from("/src/app")),
    );

    let registered = f
        .service
        .register_manually(Path::new("/src/app/crates/x"))
        .await
        .unwrap();
    assert_eq!(registered.checkout.path, Path::new("/src/app"));

    let again = f
        .service
        .register_manually(Path::new("/src/app/crates/x"))
        .await;
    assert!(matches!(again, Err(ApplicationError::Conflict { .. })));
}

#[tokio::test]
async fn manual_registration_reports_non_repositories() {
    let f = fixture(FakeScanner::default(), FakeGit::default(), 4);
    let result = f.service.register_manually(Path::new("/tmp/plain")).await;
    assert!(matches!(
        result,
        Err(ApplicationError::Git(GitError::NotARepository))
    ));
}

#[tokio::test]
async fn checkout_health_reflects_the_filesystem() {
    let f = fixture(
        FakeScanner::finding(&["/src/ok", "/src/moved"]),
        FakeGit::default(),
        4,
    );
    f.scanner
        .states
        .lock()
        .unwrap()
        .insert(PathBuf::from("/src/ok"), CheckoutState::Available);
    f.service
        .scan_and_register(CancelToken::new())
        .await
        .unwrap();

    let health = f.service.check_checkouts().await.unwrap();

    let state_of = |p: &str| {
        health
            .iter()
            .find(|h| h.checkout.path == Path::new(p))
            .unwrap()
            .state
    };
    assert_eq!(state_of("/src/ok"), CheckoutState::Available);
    assert_eq!(state_of("/src/moved"), CheckoutState::PathMissing);
}

#[test]
fn settings_normalise_validate_and_reject_duplicates() {
    let f = fixture(FakeScanner::default(), FakeGit::default(), 4);

    assert_eq!(
        f.service.add_root(Path::new("/work/")).unwrap().path,
        Path::new("/work")
    );
    assert!(matches!(
        f.service.add_root(Path::new("work")),
        Err(ApplicationError::InvalidPath(_))
    ));
    assert!(matches!(
        f.service.add_root(Path::new("/work")),
        Err(ApplicationError::Conflict { .. })
    ));

    f.service.add_exclusion(Path::new("/work/vendor")).unwrap();
    assert_eq!(f.service.list_exclusions().unwrap().len(), 1);
    f.service
        .remove_exclusion(Path::new("/work/vendor"))
        .unwrap();
    f.service.remove_root(Path::new("/work")).unwrap();
    assert!(matches!(
        f.service.remove_root(Path::new("/work")),
        Err(ApplicationError::NotFound { .. })
    ));
}
