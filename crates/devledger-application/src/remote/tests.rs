use std::sync::Arc;
use std::time::Duration;

use devledger_domain::common::Timestamp;
use devledger_domain::repositories::{
    OwnerKind, Provider, RemoteRepository, Repository, RepositoryName, Visibility,
};

use super::*;
use crate::error::ApplicationError;
use crate::ports::{
    GitHubError, ListingPage, ListingStatus, RemoteInventoryStore, RemoteRepositoryInfo,
    RepositoryListing, RepositoryStore, StorageKind, SyncFailure, SyncOutcome,
};
use crate::testing::{FakeCredentials, FakeGitHub, FakeGitHubApi, InMemoryStore, ManualClock};

struct World {
    service: RemoteInventoryService,
    store: Arc<InMemoryStore>,
    api: Arc<FakeGitHubApi>,
    clock: Arc<ManualClock>,
    accounts: crate::github::GitHubAccountService,
}

async fn world(api: FakeGitHubApi) -> World {
    let store = Arc::new(InMemoryStore::default());
    let accounts = crate::github::GitHubAccountService::new(
        Arc::new(FakeGitHub::new().knows_token("tok", "octocat")),
        Arc::new(FakeCredentials::new(StorageKind::Keyring)),
        store.clone(),
    );
    accounts.sign_in_with_token("tok").await.unwrap();
    let api = Arc::new(api);
    let clock = Arc::new(ManualClock::at(1_000_000));
    let service = RemoteInventoryService::new(
        accounts.clone(),
        api.clone(),
        store.clone(),
        store.clone(),
        clock.clone(),
    );
    World {
        service,
        store,
        api,
        clock,
        accounts,
    }
}

fn info(id: &str, owner: &str, name: &str) -> RemoteRepositoryInfo {
    RemoteRepositoryInfo {
        remote_id: id.to_owned(),
        owner: owner.to_owned(),
        owner_id: 7,
        owner_kind: OwnerKind::User,
        name: RepositoryName::new(name).unwrap(),
        description: Some("from GitHub".to_owned()),
        url: Some(format!("https://github.com/{owner}/{name}")),
        visibility: Visibility::Private,
        default_branch: Some("main".to_owned()),
        language: Some("Rust".to_owned()),
        is_fork: false,
        is_archived: false,
        pushed_at: None,
    }
}

fn page(n: u32, repositories: Vec<RemoteRepositoryInfo>) -> ListingPage {
    ListingPage {
        url: format!("https://api/user/repos?page={n}"),
        etag: Some(format!("\"e{n}\"")),
        next: None,
        repositories,
        skipped: 0,
        revalidated: false,
    }
}

fn listing(pages: Vec<ListingPage>, status: ListingStatus) -> RepositoryListing {
    RepositoryListing {
        pages,
        status,
        rate_limit: None,
    }
}

fn complete(repositories: Vec<RemoteRepositoryInfo>) -> RepositoryListing {
    listing(vec![page(1, repositories)], ListingStatus::Complete)
}

fn names(store: &InMemoryStore) -> Vec<String> {
    store
        .list_repositories()
        .unwrap()
        .iter()
        .map(|r| r.name.to_string())
        .collect()
}

fn url_only_record(owner: &str, name: &str) -> Repository {
    let mut repository = Repository::new_local(
        RepositoryName::new(name).unwrap(),
        "my notes",
        Timestamp::from_unix_millis(5),
    );
    repository.remote = Some(RemoteRepository {
        provider: Provider::GitHub,
        remote_id: None,
        owner: owner.to_owned(),
        url: Some(format!("https://github.com/{owner}/{name}")),
        visibility: None,
        default_branch: None,
        last_synced_at: None,
        details: None,
    });
    repository
}

// -------------------------------------------------------------- a refresh

#[tokio::test]
async fn signed_out_refuses_without_contacting_github() {
    let w = world(FakeGitHubApi::returning(vec![])).await;
    w.accounts.sign_out().unwrap();

    let error = w.service.refresh().await.unwrap_err();

    assert!(matches!(
        error,
        ApplicationError::Conflict {
            reason: "sign in to GitHub first"
        }
    ));
    assert_eq!(w.api.calls(), 0);
}

#[tokio::test]
async fn the_first_refresh_creates_the_inventory_and_records_the_state() {
    let w = world(FakeGitHubApi::returning(vec![Ok(complete(vec![
        info("1", "octo", "alpha"),
        info("2", "octo", "beta"),
    ]))]))
    .await;

    let report = w.service.refresh().await.unwrap();

    assert_eq!(report.outcome, SyncOutcome::Complete);
    assert_eq!((report.repositories_seen, report.added), (2, 2));
    assert_eq!(names(&w.store), ["alpha", "beta"]);
    let state = w.service.state().unwrap();
    assert_eq!(state.outcome, SyncOutcome::Complete);
    assert_eq!(state.account_id, Some(7));
    assert_eq!(
        state.last_complete_at,
        Some(Timestamp::from_unix_millis(1_000_000))
    );
    assert_eq!(state.repositories_seen, 2);
    assert_eq!(state.failure, None);
    assert!(!w.service.is_refreshing());
}

#[tokio::test]
async fn cached_pages_are_offered_to_the_next_refresh() {
    let w = world(FakeGitHubApi::returning(vec![
        Ok(complete(vec![info("1", "octo", "alpha")])),
        Ok(listing(
            vec![ListingPage {
                revalidated: true,
                ..page(1, vec![info("1", "octo", "alpha")])
            }],
            ListingStatus::Complete,
        )),
    ]))
    .await;

    w.service.refresh().await.unwrap();
    let second = w.service.refresh().await.unwrap();

    assert_eq!(*w.api.offered.lock().unwrap(), [0, 1]);
    assert_eq!(second.pages_unchanged, 1);
    assert_eq!(second.changed, 0, "nothing changed on GitHub");
    assert_eq!(names(&w.store), ["alpha"], "no duplicates");
}

#[tokio::test]
async fn a_locally_registered_repository_is_adopted_not_duplicated() {
    let w = world(FakeGitHubApi::returning(vec![Ok(complete(vec![info(
        "1", "octo", "alpha",
    )]))]))
    .await;
    let local = url_only_record("octo", "alpha");
    w.store.insert_repository(&local).unwrap();

    let report = w.service.refresh().await.unwrap();

    assert_eq!(report.added, 0);
    let all = w.store.list_repositories().unwrap();
    assert_eq!(all.len(), 1);
    assert_eq!(
        all[0].id, local.id,
        "same record: its checkouts stay linked"
    );
    assert_eq!(all[0].description, "my notes");
    assert_eq!(
        all[0].remote.as_ref().unwrap().remote_id.as_deref(),
        Some("1")
    );
}

#[tokio::test]
async fn a_repository_renamed_on_github_keeps_its_record() {
    let w = world(FakeGitHubApi::returning(vec![
        Ok(complete(vec![info("1", "octo", "old-name")])),
        Ok(complete(vec![info("1", "octo", "new-name")])),
    ]))
    .await;
    w.service.refresh().await.unwrap();
    let id = w.store.list_repositories().unwrap()[0].id;

    let report = w.service.refresh().await.unwrap();

    assert_eq!((report.added, report.changed), (0, 1));
    let all = w.store.list_repositories().unwrap();
    assert_eq!((all.len(), all[0].id), (1, id));
    assert_eq!(all[0].name.as_str(), "new-name");
}

#[tokio::test]
async fn repositories_github_stops_listing_are_kept_and_age_visibly() {
    let w = world(FakeGitHubApi::returning(vec![
        Ok(complete(vec![
            info("1", "octo", "stays"),
            info("2", "octo", "goes"),
        ])),
        Ok(complete(vec![info("1", "octo", "stays")])),
    ]))
    .await;
    w.service.refresh().await.unwrap();
    w.clock.set(2_000_000);

    w.service.refresh().await.unwrap();

    assert_eq!(names(&w.store), ["goes", "stays"], "never deleted");
    let seen = |name: &str| {
        w.store
            .list_repositories()
            .unwrap()
            .into_iter()
            .find(|r| r.name.as_str() == name)
            .unwrap()
            .remote
            .unwrap()
            .last_synced_at
    };
    let last_complete = w.service.state().unwrap().last_complete_at;
    assert_eq!(seen("stays"), last_complete);
    assert!(
        seen("goes") < last_complete,
        "older than the last complete read"
    );
}

// ------------------------------------------------- partial, failed, limited

#[tokio::test]
async fn a_partial_listing_is_applied_and_reported_as_partial() {
    let w = world(FakeGitHubApi::returning(vec![
        Ok(complete(vec![info("1", "octo", "alpha")])),
        Ok(listing(
            vec![page(
                1,
                vec![info("1", "octo", "alpha"), info("2", "octo", "beta")],
            )],
            ListingStatus::Partial {
                error: GitHubError::Network,
            },
        )),
    ]))
    .await;
    w.service.refresh().await.unwrap();
    let first_complete = w.service.state().unwrap().last_complete_at;
    w.clock.set(1_500_000);

    let report = w.service.refresh().await.unwrap();

    assert_eq!(report.outcome, SyncOutcome::Partial);
    assert_eq!(report.failure, Some(SyncFailure::Network));
    assert_eq!(names(&w.store), ["alpha", "beta"], "what was read is kept");
    let state = w.service.state().unwrap();
    assert_eq!(state.outcome, SyncOutcome::Partial);
    assert_eq!(
        state.last_success_at,
        Some(Timestamp::from_unix_millis(1_500_000))
    );
    assert_eq!(
        state.last_complete_at, first_complete,
        "still the earlier one"
    );
}

#[tokio::test]
async fn a_truncated_listing_is_recorded_as_truncated() {
    let w = world(FakeGitHubApi::returning(vec![Ok(listing(
        vec![page(1, vec![info("1", "octo", "alpha")])],
        ListingStatus::Truncated,
    ))]))
    .await;

    let report = w.service.refresh().await.unwrap();

    assert_eq!(report.outcome, SyncOutcome::Truncated);
    assert_eq!(w.service.state().unwrap().last_complete_at, None);
}

#[tokio::test]
async fn a_total_failure_changes_no_repository_and_keeps_the_last_success() {
    let w = world(FakeGitHubApi::returning(vec![
        Ok(complete(vec![info("1", "octo", "alpha")])),
        Err(GitHubError::Network),
    ]))
    .await;
    w.service.refresh().await.unwrap();
    let before = w.store.list_repositories().unwrap();
    let good = w.service.state().unwrap();
    w.clock.set(1_700_000);

    let error = w.service.refresh().await.unwrap_err();

    assert!(matches!(
        error,
        ApplicationError::GitHub(GitHubError::Network)
    ));
    assert_eq!(w.store.list_repositories().unwrap(), before);
    let state = w.service.state().unwrap();
    assert_eq!(state.outcome, SyncOutcome::Failed);
    assert_eq!(state.failure, Some(SyncFailure::Network));
    assert_eq!(
        state.last_attempt_at,
        Some(Timestamp::from_unix_millis(1_700_000))
    );
    assert_eq!(state.last_success_at, good.last_success_at);
    assert_eq!(state.last_complete_at, good.last_complete_at);
    assert!(!w.service.is_refreshing(), "a failure releases the lock");
}

#[tokio::test]
async fn a_rate_limit_is_honoured_until_it_ends_without_asking_again() {
    let w = world(FakeGitHubApi::returning(vec![
        Err(GitHubError::RateLimited {
            retry_after: Some(Duration::from_secs(120)),
        }),
        Ok(complete(vec![info("1", "octo", "alpha")])),
    ]))
    .await;

    let first = w.service.refresh().await.unwrap_err();
    assert!(matches!(
        first,
        ApplicationError::GitHub(GitHubError::RateLimited { .. })
    ));
    assert_eq!(
        w.service.state().unwrap().retry_not_before,
        Some(Timestamp::from_unix_millis(1_120_000))
    );

    // Ten seconds later: refused without any request.
    w.clock.set(1_010_000);
    let refused = w.service.refresh().await.unwrap_err();
    match refused {
        ApplicationError::GitHub(GitHubError::RateLimited {
            retry_after: Some(wait),
        }) => assert_eq!(wait, Duration::from_secs(110)),
        other => panic!("expected the remaining wait, got {other:?}"),
    }
    assert_eq!(w.api.calls(), 1);

    // After the wait it goes through.
    w.clock.set(1_121_000);
    w.service.refresh().await.unwrap();
    assert_eq!(w.api.calls(), 2);
    assert_eq!(w.service.state().unwrap().retry_not_before, None);
}

#[tokio::test]
async fn a_limit_without_a_stated_wait_backs_off_for_a_minute() {
    let w = world(FakeGitHubApi::returning(vec![Err(
        GitHubError::RateLimited { retry_after: None },
    )]))
    .await;
    w.service.refresh().await.unwrap_err();
    assert_eq!(
        w.service.state().unwrap().retry_not_before,
        Some(Timestamp::from_unix_millis(1_060_000))
    );
}

#[tokio::test]
async fn a_partial_rate_limit_also_sets_the_wait() {
    let w = world(FakeGitHubApi::returning(vec![Ok(listing(
        vec![page(1, vec![info("1", "octo", "alpha")])],
        ListingStatus::Partial {
            error: GitHubError::RateLimited {
                retry_after: Some(Duration::from_secs(30)),
            },
        },
    ))]))
    .await;

    let report = w.service.refresh().await.unwrap();

    assert_eq!(report.failure, Some(SyncFailure::RateLimited));
    assert_eq!(
        w.service.state().unwrap().retry_not_before,
        Some(Timestamp::from_unix_millis(1_030_000))
    );
}

// --------------------------------------------- concurrency and cancellation

#[tokio::test]
async fn only_one_refresh_runs_at_a_time() {
    let gate = Arc::new(tokio::sync::Notify::new());
    let w = world(FakeGitHubApi {
        gate: Some(gate.clone()),
        ..FakeGitHubApi::returning(vec![Ok(complete(vec![info("1", "octo", "alpha")]))])
    })
    .await;

    let service = w.service.clone();
    let first = tokio::spawn(async move { service.refresh().await });
    w.api.started.notified().await;
    assert!(w.service.is_refreshing());

    let second = w.service.refresh().await.unwrap_err();
    assert!(matches!(
        second,
        ApplicationError::Conflict {
            reason: "a refresh is already running"
        }
    ));

    gate.notify_one();
    first.await.unwrap().unwrap();
    assert!(!w.service.is_refreshing());
    assert_eq!(w.api.calls(), 1, "the refused one never reached GitHub");
}

#[tokio::test]
async fn cancelling_a_refresh_stores_nothing_and_frees_the_lock() {
    let gate = Arc::new(tokio::sync::Notify::new());
    let w = world(FakeGitHubApi {
        gate: Some(gate),
        ..FakeGitHubApi::returning(vec![Ok(complete(vec![info("1", "octo", "alpha")]))])
    })
    .await;

    let service = w.service.clone();
    let running = tokio::spawn(async move { service.refresh().await });
    w.api.started.notified().await;
    running.abort();
    assert!(running.await.unwrap_err().is_cancelled());

    assert!(!w.service.is_refreshing());
    assert!(w.store.list_repositories().unwrap().is_empty());
    assert_eq!(w.service.state().unwrap().outcome, SyncOutcome::Never);
}

// ------------------------------------------------------- accounts and cache

#[tokio::test]
async fn the_cache_is_not_offered_to_a_different_account() {
    let w = world(FakeGitHubApi::returning(vec![
        Ok(complete(vec![info("1", "octo", "alpha")])),
        Ok(complete(vec![info("1", "octo", "alpha")])),
    ]))
    .await;
    w.service.refresh().await.unwrap();

    // Someone else signs in on this computer (the fake knows id 7 only, so
    // simulate by changing the stored account the cache belongs to).
    let mut state = w.store.load_sync_state(Provider::GitHub).unwrap();
    state.account_id = Some(99);
    w.store.save_sync_state(&state).unwrap();

    w.service.refresh().await.unwrap();

    assert_eq!(*w.api.offered.lock().unwrap(), [0, 0]);
    // And a complete read for another account does not carry over as ours.
    assert_eq!(w.service.state().unwrap().account_id, Some(7));
}

#[tokio::test]
async fn an_earlier_complete_read_for_another_account_is_not_carried_over() {
    let w = world(FakeGitHubApi::returning(vec![
        Ok(complete(vec![info("1", "octo", "alpha")])),
        Ok(listing(
            vec![page(1, vec![info("1", "octo", "alpha")])],
            ListingStatus::Partial {
                error: GitHubError::Network,
            },
        )),
    ]))
    .await;
    w.service.refresh().await.unwrap();
    assert!(w.service.state().unwrap().last_complete_at.is_some());

    // The stored state belongs to some other account than the one signed in.
    let mut state = w.store.load_sync_state(Provider::GitHub).unwrap();
    state.account_id = Some(99);
    w.store.save_sync_state(&state).unwrap();

    w.service.refresh().await.unwrap();

    let state = w.service.state().unwrap();
    assert_eq!(state.account_id, Some(7));
    assert_eq!(
        state.last_complete_at, None,
        "a complete read for someone else says nothing about this account"
    );
}

#[tokio::test]
async fn forgetting_the_cache_keeps_the_inventory() {
    let w = world(FakeGitHubApi::returning(vec![
        Ok(complete(vec![info("1", "octo", "alpha")])),
        Ok(complete(vec![info("1", "octo", "alpha")])),
    ]))
    .await;
    w.service.refresh().await.unwrap();

    w.service.forget_cache().unwrap();
    w.service.refresh().await.unwrap();

    assert_eq!(*w.api.offered.lock().unwrap(), [0, 0]);
    assert_eq!(names(&w.store), ["alpha"]);
}

#[tokio::test]
async fn the_peoples_own_description_is_never_overwritten() {
    let w = world(FakeGitHubApi::returning(vec![Ok(complete(vec![info(
        "1", "octo", "alpha",
    )]))]))
    .await;
    let mut local = url_only_record("octo", "alpha");
    local.description = "what I actually use it for".to_owned();
    w.store.insert_repository(&local).unwrap();

    w.service.refresh().await.unwrap();

    let stored = &w.store.list_repositories().unwrap()[0];
    assert_eq!(stored.description, "what I actually use it for");
    assert_eq!(
        stored
            .remote
            .as_ref()
            .unwrap()
            .details
            .as_ref()
            .unwrap()
            .description
            .as_deref(),
        Some("from GitHub")
    );
}

#[tokio::test]
async fn skipped_entries_are_reported() {
    let mut one = page(1, vec![info("1", "octo", "alpha")]);
    one.skipped = 3;
    let w = world(FakeGitHubApi::returning(vec![Ok(listing(
        vec![one],
        ListingStatus::Complete,
    ))]))
    .await;

    let report = w.service.refresh().await.unwrap();

    assert_eq!(report.skipped, 3);
    assert_eq!(w.service.state().unwrap().skipped, 3);
}
