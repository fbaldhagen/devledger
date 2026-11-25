use std::path::{Path, PathBuf};
use std::sync::Arc;

use devledger_domain::common::Timestamp;
use devledger_domain::git::GitRemote;

use super::*;
use crate::error::ApplicationError;
use crate::github::GitHubAccountService;
use crate::ports::{GitError, StorageKind};
use crate::testing::{FakeCredentials, FakeFetch, FakeGit, FakeGitHub, InMemoryStore, ManualClock};

const PATH: &str = "/work/app";

struct World {
    service: FetchService,
    fetcher: Arc<FakeFetch>,
    accounts: GitHubAccountService,
}

async fn world(git: FakeGit, fetcher: FakeFetch, signed_in: bool) -> World {
    let store = Arc::new(InMemoryStore::default());
    let accounts = GitHubAccountService::new(
        Arc::new(FakeGitHub::new().knows_token("tok", "octocat")),
        Arc::new(FakeCredentials::new(StorageKind::Keyring)),
        store,
    );
    if signed_in {
        accounts.sign_in_with_token("tok").await.unwrap();
    }
    let fetcher = Arc::new(fetcher);
    let service = FetchService::new(
        Arc::new(git),
        fetcher.clone(),
        accounts.clone(),
        Arc::new(ManualClock::at(42_000)),
    );
    World {
        service,
        fetcher,
        accounts,
    }
}

fn git_with_origin() -> FakeGit {
    FakeGit::default().with_remote(PATH, Some("https://github.com/octo/app.git"))
}

#[tokio::test]
async fn it_fetches_the_primary_remote_and_offers_the_saved_token() {
    let w = world(git_with_origin(), FakeFetch::default(), true).await;

    let report = w.service.fetch(Path::new(PATH)).await.unwrap();

    assert_eq!(report.remote, "origin");
    assert_eq!(report.fetched_at, Timestamp::from_unix_millis(42_000));
    assert_eq!(
        *w.fetcher.calls.lock().unwrap(),
        [(
            PathBuf::from(PATH),
            "origin".to_owned(),
            Some("tok".to_owned())
        )]
    );
    assert!(!w.service.is_fetching(Path::new(PATH)));
}

#[tokio::test]
async fn signed_out_it_still_fetches_without_a_token() {
    let w = world(git_with_origin(), FakeFetch::default(), false).await;

    w.service.fetch(Path::new(PATH)).await.unwrap();

    assert_eq!(w.fetcher.calls.lock().unwrap()[0].2, None);
}

#[tokio::test]
async fn after_signing_out_the_old_token_is_not_offered() {
    let w = world(git_with_origin(), FakeFetch::default(), true).await;
    w.accounts.sign_out().unwrap();

    w.service.fetch(Path::new(PATH)).await.unwrap();

    assert_eq!(w.fetcher.calls.lock().unwrap()[0].2, None);
}

#[tokio::test]
async fn without_a_clear_remote_nothing_is_fetched() {
    let none = FakeGit::default().with_remote(PATH, None);
    let w = world(none, FakeFetch::default(), true).await;
    let error = w.service.fetch(Path::new(PATH)).await.unwrap_err();
    assert!(matches!(error, ApplicationError::Git(GitError::NoRemote)));
    assert!(w.fetcher.calls.lock().unwrap().is_empty());

    // Two remotes, neither called origin: no honest choice.
    let remote = |name: &str| GitRemote {
        name: name.to_owned(),
        fetch_url: Some(format!("https://example.com/{name}")),
        push_url: None,
    };
    let ambiguous = FakeGit::default();
    ambiguous
        .remotes
        .lock()
        .unwrap()
        .insert(PathBuf::from(PATH), Ok(vec![remote("a"), remote("b")]));
    let w = world(ambiguous, FakeFetch::default(), true).await;
    assert!(w.service.fetch(Path::new(PATH)).await.is_err());
    assert!(w.fetcher.calls.lock().unwrap().is_empty());
}

#[tokio::test]
async fn git_errors_reach_the_caller_unchanged_and_release_the_lock() {
    let fetcher = FakeFetch {
        result: std::sync::Mutex::new(Some(Err(GitError::AuthenticationFailed))),
        ..FakeFetch::default()
    };
    let w = world(git_with_origin(), fetcher, true).await;

    let error = w.service.fetch(Path::new(PATH)).await.unwrap_err();

    assert!(matches!(
        error,
        ApplicationError::Git(GitError::AuthenticationFailed)
    ));
    assert!(!w.service.is_fetching(Path::new(PATH)));
    // And a retry is allowed.
    *w.fetcher.result.lock().unwrap() = Some(Ok(()));
    w.service.fetch(Path::new(PATH)).await.unwrap();
}

#[tokio::test]
async fn a_repository_is_fetched_once_at_a_time_but_others_are_independent() {
    let gate = Arc::new(tokio::sync::Notify::new());
    let git = git_with_origin().with_remote("/work/other", Some("https://github.com/octo/o.git"));
    let w = world(
        git,
        FakeFetch {
            gate: Some(gate.clone()),
            ..FakeFetch::default()
        },
        true,
    )
    .await;

    let service = w.service.clone();
    let first = tokio::spawn(async move { service.fetch(Path::new(PATH)).await });
    w.fetcher.started.notified().await;
    assert!(w.service.is_fetching(Path::new(PATH)));

    let again = w.service.fetch(Path::new(PATH)).await.unwrap_err();
    assert!(matches!(
        again,
        ApplicationError::Conflict {
            reason: "this repository is already being fetched"
        }
    ));

    // A different repository is not blocked by the first.
    let service = w.service.clone();
    let other = tokio::spawn(async move { service.fetch(Path::new("/work/other")).await });
    w.fetcher.started.notified().await;
    assert!(w.service.is_fetching(Path::new("/work/other")));

    gate.notify_one();
    gate.notify_one();
    first.await.unwrap().unwrap();
    other.await.unwrap().unwrap();
    assert!(!w.service.is_fetching(Path::new(PATH)));
}

#[tokio::test]
async fn cancelling_releases_the_repository() {
    let gate = Arc::new(tokio::sync::Notify::new());
    let w = world(
        git_with_origin(),
        FakeFetch {
            gate: Some(gate),
            ..FakeFetch::default()
        },
        true,
    )
    .await;

    let service = w.service.clone();
    let running = tokio::spawn(async move { service.fetch(Path::new(PATH)).await });
    w.fetcher.started.notified().await;
    running.abort();
    assert!(running.await.unwrap_err().is_cancelled());

    assert!(!w.service.is_fetching(Path::new(PATH)));
}
