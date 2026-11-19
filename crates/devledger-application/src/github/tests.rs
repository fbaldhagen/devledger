use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use tokio::time::Instant;

use super::*;
use crate::cancel::CancelToken;
use crate::error::ApplicationError;
use crate::ports::{
    CredentialStore, DevicePoll, GitHubError, PreferencesStore, SecretToken, StorageKind,
};
use crate::testing::{FakeCredentials, FakeGitHub, InMemoryStore};

struct World {
    service: GitHubAccountService,
    credentials: Arc<FakeCredentials>,
    github: Arc<FakeGitHub>,
    preferences: Arc<InMemoryStore>,
}

fn world(github: FakeGitHub) -> World {
    let credentials = Arc::new(FakeCredentials::new(StorageKind::Keyring));
    let github = Arc::new(github);
    let preferences = Arc::new(InMemoryStore::default());
    let service =
        GitHubAccountService::new(github.clone(), credentials.clone(), preferences.clone());
    World {
        service,
        credentials,
        github,
        preferences,
    }
}

#[allow(clippy::unnecessary_wraps)] // scripted polls are lists of `Result`s
fn authorized(token: &str) -> Result<DevicePoll, GitHubError> {
    Ok(DevicePoll::Authorized(SecretToken::new(token).unwrap()))
}

#[test]
fn a_fresh_install_is_signed_out_and_reports_how_secrets_are_kept() {
    let w = world(FakeGitHub::new());
    let status = w.service.status().unwrap();
    assert_eq!(status.state, AccountState::SignedOut);
    assert_eq!(status.storage, StorageKind::Keyring);
    assert!(status.device_flow_available);
}

#[tokio::test]
async fn a_pasted_token_is_verified_then_stored() {
    let w = world(FakeGitHub::new().knows_token("ghp_good", "octocat"));

    let account = w.service.sign_in_with_token("  ghp_good\n").await.unwrap();

    assert_eq!(account.login, "octocat");
    assert_eq!(w.credentials.stored("github").unwrap().expose(), "ghp_good");
    assert_eq!(
        w.service.status().unwrap().state,
        AccountState::SignedIn {
            login: "octocat".to_owned()
        }
    );
}

#[tokio::test]
async fn bad_tokens_are_rejected_and_nothing_is_stored() {
    let w = world(FakeGitHub::new());

    let wrong = w.service.sign_in_with_token("ghp_nope").await;
    assert!(matches!(
        wrong,
        Err(ApplicationError::GitHub(GitHubError::Unauthorized))
    ));

    let empty = w.service.sign_in_with_token("   ").await;
    assert!(matches!(empty, Err(ApplicationError::EmptyToken(_))));

    assert!(w.credentials.stored("github").is_none());
    assert_eq!(w.service.status().unwrap().state, AccountState::SignedOut);
}

#[tokio::test]
async fn a_keyring_failure_stores_nothing_and_says_so() {
    let w = world(FakeGitHub::new().knows_token("ghp_good", "octocat"));
    w.credentials.fail_saving.store(true, Ordering::SeqCst);

    let result = w.service.sign_in_with_token("ghp_good").await;

    assert!(matches!(result, Err(ApplicationError::Credentials(_))));
    assert_eq!(
        w.preferences
            .get_preference("github.login")
            .unwrap()
            .unwrap_or_default(),
        ""
    );
}

#[tokio::test]
async fn signing_out_forgets_the_account_and_is_repeatable() {
    let w = world(FakeGitHub::new().knows_token("ghp_good", "octocat"));
    w.service.sign_in_with_token("ghp_good").await.unwrap();

    w.service.sign_out().unwrap();
    w.service.sign_out().unwrap();

    assert!(w.credentials.stored("github").is_none());
    assert_eq!(w.service.status().unwrap().state, AccountState::SignedOut);
}

#[tokio::test]
async fn a_remembered_login_without_a_token_counts_as_signed_out() {
    // For instance: session-only storage, then DevLedger restarted.
    let w = world(FakeGitHub::new().knows_token("ghp_good", "octocat"));
    w.service.sign_in_with_token("ghp_good").await.unwrap();
    w.credentials.delete("github").unwrap();

    assert_eq!(w.service.status().unwrap().state, AccountState::SignedOut);
    assert_eq!(
        w.preferences
            .get_preference("github.login")
            .unwrap()
            .as_deref(),
        Some("")
    );
}

// ----------------------------------------------------------- device flow

#[tokio::test(start_paused = true)]
async fn the_challenge_shows_the_code_but_never_the_secret() {
    let w = world(FakeGitHub::new());
    let challenge = w.service.begin_device_sign_in().await.unwrap();

    assert_eq!(challenge.user_code, "ABCD-1234");
    assert_eq!(
        challenge.verification_uri,
        "https://github.com/login/device"
    );
    assert!(!format!("{challenge:?}").contains("device-secret"));
}

#[tokio::test(start_paused = true)]
async fn polling_waits_the_interval_then_stores_the_token() {
    let w = world(
        FakeGitHub::new()
            .knows_token("gho_token", "octocat")
            .script(vec![
                Ok(DevicePoll::Pending),
                Ok(DevicePoll::Pending),
                authorized("gho_token"),
            ]),
    );
    let challenge = w.service.begin_device_sign_in().await.unwrap();
    let started = Instant::now();

    let account = w
        .service
        .finish_device_sign_in(&challenge, &CancelToken::new())
        .await
        .unwrap();

    assert_eq!(account.login, "octocat");
    assert_eq!(
        w.credentials.stored("github").unwrap().expose(),
        "gho_token"
    );
    let times = w.github.poll_times.lock().unwrap().clone();
    assert_eq!(times.len(), 3);
    assert!(
        times[0] - started >= Duration::from_secs(5),
        "first poll only after one interval"
    );
    assert!(
        times[1] - times[0] >= Duration::from_secs(5),
        "polls are spaced by the interval"
    );
    assert!(times[2] - times[1] >= Duration::from_secs(5));
}

#[tokio::test(start_paused = true)]
async fn slow_down_makes_polling_less_frequent_from_then_on() {
    let w = world(
        FakeGitHub::new()
            .knows_token("gho_token", "octocat")
            .script(vec![
                Ok(DevicePoll::SlowDown {
                    interval: Duration::from_secs(10),
                }),
                Ok(DevicePoll::Pending),
                authorized("gho_token"),
            ]),
    );
    let challenge = w.service.begin_device_sign_in().await.unwrap();

    w.service
        .finish_device_sign_in(&challenge, &CancelToken::new())
        .await
        .unwrap();

    let times = w.github.poll_times.lock().unwrap().clone();
    assert!(times[1] - times[0] >= Duration::from_secs(10));
    assert!(times[2] - times[1] >= Duration::from_secs(10));
}

#[tokio::test(start_paused = true)]
async fn refusal_and_expiry_end_the_sign_in_with_clear_errors() {
    let declined = world(FakeGitHub::new().script(vec![Ok(DevicePoll::Denied)]));
    let challenge = declined.service.begin_device_sign_in().await.unwrap();
    let result = declined
        .service
        .finish_device_sign_in(&challenge, &CancelToken::new())
        .await;
    assert!(matches!(
        result,
        Err(ApplicationError::GitHub(GitHubError::AccessDenied))
    ));

    let expired = world(FakeGitHub::new().script(vec![Ok(DevicePoll::Expired)]));
    let challenge = expired.service.begin_device_sign_in().await.unwrap();
    let result = expired
        .service
        .finish_device_sign_in(&challenge, &CancelToken::new())
        .await;
    assert!(matches!(
        result,
        Err(ApplicationError::GitHub(GitHubError::CodeExpired))
    ));
}

#[tokio::test(start_paused = true)]
async fn an_unused_code_expires_on_schedule_without_endless_polling() {
    let w = world(FakeGitHub::new()); // always "pending"
    let challenge = w.service.begin_device_sign_in().await.unwrap();

    let result = w
        .service
        .finish_device_sign_in(&challenge, &CancelToken::new())
        .await;

    assert!(matches!(
        result,
        Err(ApplicationError::GitHub(GitHubError::CodeExpired))
    ));
    let polls = w.github.poll_times.lock().unwrap().len();
    assert!(
        (100..=200).contains(&polls),
        "900 s at 5 s intervals is about 180 polls, got {polls}"
    );
}

#[tokio::test(start_paused = true)]
async fn cancelling_stops_the_wait_promptly_and_stores_nothing() {
    let w = world(FakeGitHub::new().knows_token("gho_token", "octocat"));
    let challenge = w.service.begin_device_sign_in().await.unwrap();
    let cancel = CancelToken::new();

    let canceller = {
        let cancel = cancel.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_secs(7)).await;
            cancel.cancel();
        })
    };
    let started = Instant::now();
    let result = w.service.finish_device_sign_in(&challenge, &cancel).await;
    canceller.await.unwrap();

    assert!(matches!(result, Err(ApplicationError::Cancelled)));
    assert!(
        started.elapsed() < Duration::from_secs(9),
        "noticed within a wait slice"
    );
    assert!(w.credentials.stored("github").is_none());
}

#[tokio::test(start_paused = true)]
async fn brief_network_trouble_is_tolerated_but_persistent_trouble_is_not() {
    let flaky = world(
        FakeGitHub::new()
            .knows_token("gho_token", "octocat")
            .script(vec![
                Err(GitHubError::Network),
                Err(GitHubError::Network),
                authorized("gho_token"),
            ]),
    );
    let challenge = flaky.service.begin_device_sign_in().await.unwrap();
    assert!(
        flaky
            .service
            .finish_device_sign_in(&challenge, &CancelToken::new())
            .await
            .is_ok()
    );

    let down = world(FakeGitHub::new().script(vec![
        Err(GitHubError::Network),
        Err(GitHubError::Network),
        Err(GitHubError::Network),
    ]));
    let challenge = down.service.begin_device_sign_in().await.unwrap();
    let result = down
        .service
        .finish_device_sign_in(&challenge, &CancelToken::new())
        .await;
    assert!(matches!(
        result,
        Err(ApplicationError::GitHub(GitHubError::Network))
    ));
}

#[tokio::test(start_paused = true)]
async fn an_authorised_token_that_fails_verification_is_not_stored() {
    // GitHub says "authorised" but the token is not recognised by /user.
    let w = world(FakeGitHub::new().script(vec![authorized("gho_mystery")]));
    let challenge = w.service.begin_device_sign_in().await.unwrap();

    let result = w
        .service
        .finish_device_sign_in(&challenge, &CancelToken::new())
        .await;

    assert!(matches!(
        result,
        Err(ApplicationError::GitHub(GitHubError::Unauthorized))
    ));
    assert!(w.credentials.stored("github").is_none());
}

#[tokio::test(start_paused = true)]
async fn configuration_problems_surface_immediately() {
    let w = world(FakeGitHub::new());
    *w.github.device.lock().unwrap() = Err(GitHubError::NotConfigured);

    let result = w.service.begin_device_sign_in().await;

    assert!(matches!(
        result,
        Err(ApplicationError::GitHub(GitHubError::NotConfigured))
    ));
}
