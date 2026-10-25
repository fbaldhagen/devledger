use std::path::Path;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use devledger_domain::common::Timestamp;
use devledger_domain::git::{HeadState, RepositorySnapshot, UpstreamState, WorkingTreeStatus};
use devledger_domain::repositories::LocalCheckout;

use super::*;
use crate::ports::{CheckoutState, GitError};
use crate::testing::{FakeGit, FakeScanner, TickingClock};

fn checkout(path: &str) -> LocalCheckout {
    LocalCheckout::new(path, Timestamp::from_unix_millis(1)).unwrap()
}

fn snapshot(root: &str) -> RepositorySnapshot {
    RepositorySnapshot {
        root: PathBuf::from(root),
        head: HeadState::Unborn {
            branch: "main".into(),
        },
        upstream: UpstreamState::NotConfigured,
        working_tree: WorkingTreeStatus::default(),
        operation: None,
        remotes: vec![],
        is_shallow: false,
    }
}

fn service(scanner: &Arc<FakeScanner>, git: &Arc<FakeGit>, max: usize) -> StatusService {
    StatusService::new(
        git.clone(),
        scanner.clone(),
        Arc::new(TickingClock::default()),
        max,
    )
}

fn set_state(scanner: &FakeScanner, path: &str, state: CheckoutState) {
    scanner
        .states
        .lock()
        .unwrap()
        .insert(PathBuf::from(path), state);
}

#[tokio::test]
async fn unavailable_folders_are_reported_without_calling_git() {
    let scanner = Arc::new(FakeScanner::default());
    let git = Arc::new(FakeGit::default());
    set_state(&scanner, "/gone", CheckoutState::PathMissing);
    set_state(&scanner, "/plain", CheckoutState::NotARepository);
    set_state(&scanner, "/locked", CheckoutState::Inaccessible);

    let checkouts = [checkout("/gone"), checkout("/plain"), checkout("/locked")];
    let readings = service(&scanner, &git, 4).observe(&checkouts).await;

    let observations: Vec<_> = readings.into_iter().map(|r| r.observation).collect();
    assert_eq!(
        observations,
        [
            CheckoutObservation::PathMissing,
            CheckoutObservation::NotARepository,
            CheckoutObservation::Inaccessible
        ]
    );
    assert_eq!(git.inspect_calls.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn available_checkouts_are_inspected_and_order_is_preserved() {
    let scanner = Arc::new(FakeScanner::default());
    let git = Arc::new(FakeGit::default());
    for path in ["/a", "/b", "/c"] {
        set_state(&scanner, path, CheckoutState::Available);
        git.snapshots
            .lock()
            .unwrap()
            .insert(PathBuf::from(path), Ok(snapshot(path)));
    }
    set_state(&scanner, "/missing", CheckoutState::PathMissing);

    let checkouts = [
        checkout("/c"),
        checkout("/missing"),
        checkout("/a"),
        checkout("/b"),
    ];
    let readings = service(&scanner, &git, 4).observe(&checkouts).await;

    let ids: Vec<_> = readings.iter().map(|r| r.checkout_id).collect();
    assert_eq!(ids, checkouts.iter().map(|c| c.id).collect::<Vec<_>>());
    assert!(
        matches!(&readings[0].observation, CheckoutObservation::Snapshot(s) if s.root.as_path() == Path::new("/c"))
    );
    assert_eq!(readings[1].observation, CheckoutObservation::PathMissing);
    assert!(readings.iter().all(|r| r.observed_at.unix_millis() > 0));
}

#[tokio::test]
async fn git_failures_are_attached_to_the_right_checkout() {
    let scanner = Arc::new(FakeScanner::default());
    let git = Arc::new(FakeGit::default());
    set_state(&scanner, "/ok", CheckoutState::Available);
    set_state(&scanner, "/unsafe", CheckoutState::Available);
    set_state(&scanner, "/fake", CheckoutState::Available);
    git.snapshots
        .lock()
        .unwrap()
        .insert(PathBuf::from("/ok"), Ok(snapshot("/ok")));
    git.snapshots
        .lock()
        .unwrap()
        .insert(PathBuf::from("/unsafe"), Err(GitError::UnsafeRepository));
    git.snapshots
        .lock()
        .unwrap()
        .insert(PathBuf::from("/fake"), Err(GitError::NotARepository));

    let checkouts = [checkout("/ok"), checkout("/unsafe"), checkout("/fake")];
    let readings = service(&scanner, &git, 4).observe(&checkouts).await;

    assert!(matches!(
        readings[0].observation,
        CheckoutObservation::Snapshot(_)
    ));
    assert_eq!(
        readings[1].observation,
        CheckoutObservation::GitFailed(GitError::UnsafeRepository)
    );
    assert_eq!(readings[2].observation, CheckoutObservation::NotARepository);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn concurrency_is_bounded() {
    let scanner = Arc::new(FakeScanner::default());
    let git = Arc::new(FakeGit {
        delay: Duration::from_millis(20),
        ..FakeGit::default()
    });
    let mut checkouts = Vec::new();
    for i in 0..16 {
        let path = format!("/repo-{i}");
        set_state(&scanner, &path, CheckoutState::Available);
        git.snapshots
            .lock()
            .unwrap()
            .insert(PathBuf::from(&path), Ok(snapshot(&path)));
        checkouts.push(checkout(&path));
    }

    let readings = service(&scanner, &git, 3).observe(&checkouts).await;

    assert_eq!(readings.len(), 16);
    let peak = git.max_in_flight.load(Ordering::SeqCst);
    assert!(peak <= 3, "peak was {peak}");
}

#[tokio::test]
async fn no_checkouts_means_no_work() {
    let scanner = Arc::new(FakeScanner::default());
    let git = Arc::new(FakeGit::default());
    assert!(service(&scanner, &git, 4).observe(&[]).await.is_empty());
}
