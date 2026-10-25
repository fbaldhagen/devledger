//! Opt-in timing of discovery at realistic scale. Not run by default:
//!
//! ```sh
//! cargo test --release -p devledger-infrastructure --test discovery_perf -- --ignored --nocapture
//! ```

mod common;

use std::fs;
use std::sync::Arc;
use std::time::Instant;

use common::*;
use devledger_application::cancel::CancelToken;
use devledger_application::discovery::{DiscoveryConfig, DiscoveryService};
use devledger_application::ports::{GitClient, RepositoryScanner, ScanRequest};
use devledger_infrastructure::clock::SystemClock;
use devledger_infrastructure::discovery::FsScanner;
use devledger_infrastructure::persistence::SqliteStore;

const REPOSITORIES: usize = 300;
const FILES_IN_BIG_REPO: usize = 3000;

#[tokio::test(flavor = "multi_thread")]
#[ignore = "timing run; execute explicitly"]
async fn discovery_scales_to_hundreds_of_repositories() {
    let workspace = tempfile::tempdir().unwrap();
    let setup = Instant::now();
    for i in 0..REPOSITORIES {
        let repo = workspace.path().join(format!("group-{}/repo-{i}", i % 10));
        init_repo(&repo);
        git(
            &repo,
            &[
                "remote",
                "add",
                "origin",
                &format!("https://github.com/octo/app-{i}.git"),
            ],
        );
    }
    println!(
        "setup of {REPOSITORIES} repositories: {:?}",
        setup.elapsed()
    );

    let started = Instant::now();
    let report = FsScanner::default().scan(
        &ScanRequest {
            roots: vec![workspace.path().to_path_buf()],
            excluded: vec![],
        },
        &CancelToken::new(),
    );
    println!(
        "filesystem scan alone: {:?} ({} found)",
        started.elapsed(),
        report.repositories.len()
    );
    assert_eq!(report.repositories.len(), REPOSITORIES);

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

    let started = Instant::now();
    let first = service.scan_and_register(CancelToken::new()).await.unwrap();
    println!(
        "first run (inspect + register all): {:?} ({} added)",
        started.elapsed(),
        first.added.len()
    );
    assert_eq!(first.added.len(), REPOSITORIES);

    let started = Instant::now();
    let second = service.scan_and_register(CancelToken::new()).await.unwrap();
    println!(
        "second run (all known, no Git calls): {:?}",
        started.elapsed()
    );
    assert_eq!(second.already_known, REPOSITORIES);

    // One large repository: how long does a full inspection take?
    let big = workspace.path().join("big");
    init_repo(&big);
    for i in 0..FILES_IN_BIG_REPO {
        fs::create_dir_all(big.join(format!("d{}", i % 50))).unwrap();
        fs::write(big.join(format!("d{}/f{i}.txt", i % 50)), "x").unwrap();
    }
    git(&big, &["add", "-A"]);
    git(&big, &["commit", "-q", "-m", "bulk"]);
    let client = cli();
    let started = Instant::now();
    let snapshot = client.inspect(&big).await.unwrap();
    println!(
        "inspect of a {FILES_IN_BIG_REPO}-file repository: {:?}",
        started.elapsed()
    );
    assert!(snapshot.working_tree.is_clean());
}
