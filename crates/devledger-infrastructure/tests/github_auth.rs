//! The GitHub sign-in client against a local mock server (never real GitHub).

mod support;

use std::time::Duration;

use devledger_application::ports::{DevicePoll, GitHubAuthApi, GitHubError, SecretToken};
use devledger_infrastructure::github::{GitHubAuthClient, GitHubEndpoints};
use support::{MockServer, Reply};

fn client(server: &MockServer, client_id: Option<&str>) -> GitHubAuthClient {
    let endpoints = GitHubEndpoints::custom(&server.base, &server.base).unwrap();
    GitHubAuthClient::new(endpoints, client_id.map(str::to_owned), None).unwrap()
}

fn device_reply(base: &str) -> Reply {
    Reply::json(
        200,
        &format!(
            r#"{{"device_code":"dev-secret-123","user_code":"ABCD-1234","verification_uri":"{base}/login/device","expires_in":600,"interval":7}}"#
        ),
    )
}

/// A server that answers device-code requests with a verification address
/// pointing back at itself (taken from the request's `Host` header).
async fn device_code_server() -> MockServer {
    MockServer::start(|request| {
        let host = request.headers.get("host").cloned().unwrap_or_default();
        device_reply(&format!("http://{host}"))
    })
    .await
}

// -------------------------------------------------------------- device code

#[tokio::test]
async fn requesting_a_device_code_sends_only_the_client_id_and_parses_the_answer() {
    let server = device_code_server().await;

    let code = client(&server, Some("Iv1.abc"))
        .request_device_code()
        .await
        .unwrap();

    assert_eq!(code.user_code, "ABCD-1234");
    assert_eq!(code.expires_in, Duration::from_secs(600));
    assert_eq!(code.interval, Duration::from_secs(7));
    assert_eq!(code.device_code.expose(), "dev-secret-123");
    assert!(code.verification_uri.ends_with("/login/device"));

    let sent = &server.requests()[0];
    assert_eq!(
        (sent.method.as_str(), sent.path.as_str()),
        ("POST", "/login/device/code")
    );
    assert!(sent.body.contains("client_id=Iv1.abc"));
    assert_eq!(sent.headers["accept"], "application/json");
    assert!(sent.headers["user-agent"].starts_with("DevLedger/"));
    assert!(
        !sent.headers.contains_key("authorization"),
        "no credentials go to the sign-in endpoint"
    );
}

#[tokio::test]
async fn an_oauth_app_scope_is_sent_when_configured() {
    let server = device_code_server().await;
    let endpoints = GitHubEndpoints::custom(&server.base, &server.base).unwrap();
    let client =
        GitHubAuthClient::new(endpoints, Some("id".into()), Some("read:user".into())).unwrap();

    client.request_device_code().await.unwrap();

    assert!(server.requests()[0].body.contains("scope=read%3Auser"));
}

#[tokio::test]
async fn without_a_client_id_nothing_is_sent_and_the_problem_is_clear() {
    let server = MockServer::start(|_| Reply::text(500, "should not be called")).await;
    let unconfigured = client(&server, None);
    let blank = client(&server, Some("   "));

    assert!(!unconfigured.device_flow_available());
    assert!(!blank.device_flow_available());
    assert_eq!(
        unconfigured.request_device_code().await.unwrap_err(),
        GitHubError::NotConfigured
    );
    assert!(server.requests().is_empty());
    assert!(client(&server, Some("id")).device_flow_available());
}

#[tokio::test]
async fn a_verification_address_outside_github_is_refused() {
    let server = MockServer::start(|_| {
        Reply::json(
            200,
            r#"{"device_code":"d","user_code":"U","verification_uri":"https://evil.example/login/device","expires_in":600,"interval":5}"#,
        )
    })
    .await;
    let result = client(&server, Some("id")).request_device_code().await;
    assert_eq!(result.unwrap_err(), GitHubError::InvalidResponse);
}

#[tokio::test]
async fn device_code_failures_are_classified() {
    let disabled =
        MockServer::start(|_| Reply::json(200, r#"{"error":"device_flow_disabled"}"#)).await;
    assert_eq!(
        client(&disabled, Some("id"))
            .request_device_code()
            .await
            .unwrap_err(),
        GitHubError::DeviceFlowDisabled
    );

    let missing_app = MockServer::start(|_| Reply::text(404, "Not Found")).await;
    assert_eq!(
        client(&missing_app, Some("id"))
            .request_device_code()
            .await
            .unwrap_err(),
        GitHubError::Rejected(404)
    );

    let garbage = MockServer::start(|_| Reply::json(200, "{\"surprise\": true}")).await;
    assert_eq!(
        client(&garbage, Some("id"))
            .request_device_code()
            .await
            .unwrap_err(),
        GitHubError::InvalidResponse
    );
}

// --------------------------------------------------------------------- poll

async fn poll_with(body: &str) -> (Result<DevicePoll, GitHubError>, support::Recorded) {
    let body = body.to_owned();
    let server = MockServer::start(move |request| {
        if request.path == "/login/device/code" {
            let host = request.headers.get("host").cloned().unwrap_or_default();
            device_reply(&format!("http://{host}"))
        } else {
            Reply::json(200, &body)
        }
    })
    .await;
    let client = client(&server, Some("id"));
    let code = client.request_device_code().await.unwrap();
    let result = client.poll_device_code(&code).await;
    let sent = server
        .requests()
        .into_iter()
        .find(|r| r.path == "/login/oauth/access_token")
        .unwrap();
    (result, sent)
}

#[tokio::test]
async fn polling_sends_the_device_code_and_grant_type() {
    let (_, sent) = poll_with(r#"{"error":"authorization_pending"}"#).await;
    assert!(sent.body.contains("device_code=dev-secret-123"));
    assert!(
        sent.body
            .contains("grant_type=urn%3Aietf%3Aparams%3Aoauth%3Agrant-type%3Adevice_code")
    );
    assert!(sent.body.contains("client_id=id"));
}

#[tokio::test]
async fn poll_answers_map_to_outcomes() {
    let cases: [(&str, Result<DevicePoll, GitHubError>); 8] = [
        (
            r#"{"error":"authorization_pending"}"#,
            Ok(DevicePoll::Pending),
        ),
        (
            r#"{"error":"slow_down","interval":15}"#,
            Ok(DevicePoll::SlowDown {
                interval: Duration::from_secs(15),
            }),
        ),
        (
            r#"{"error":"slow_down"}"#,
            Ok(DevicePoll::SlowDown {
                interval: Duration::from_secs(10),
            }),
        ),
        (r#"{"error":"expired_token"}"#, Ok(DevicePoll::Expired)),
        (r#"{"error":"access_denied"}"#, Ok(DevicePoll::Denied)),
        (
            r#"{"error":"device_flow_disabled"}"#,
            Err(GitHubError::DeviceFlowDisabled),
        ),
        (
            r#"{"error":"incorrect_device_code"}"#,
            Err(GitHubError::Rejected(200)),
        ),
        (r#"{"unexpected":1}"#, Err(GitHubError::InvalidResponse)),
    ];
    for (body, expected) in cases {
        let (result, _) = poll_with(body).await;
        assert_eq!(result, expected, "{body}");
    }
}

#[tokio::test]
async fn an_authorised_poll_returns_the_token() {
    let (result, _) =
        poll_with(r#"{"access_token":"gho_abc123","token_type":"bearer","scope":""}"#).await;
    match result.unwrap() {
        DevicePoll::Authorized(token) => assert_eq!(token.expose(), "gho_abc123"),
        other => panic!("expected a token, got {other:?}"),
    }
    let (empty, _) = poll_with(r#"{"access_token":"   "}"#).await;
    assert_eq!(empty.unwrap_err(), GitHubError::InvalidResponse);
}

// ------------------------------------------------------------------ account

fn token() -> SecretToken {
    SecretToken::new("ghp_test_token").unwrap()
}

#[tokio::test]
async fn looking_up_the_account_sends_the_token_only_to_the_api() {
    let server = MockServer::start(|_| {
        Reply::json(200, r#"{"login":"octocat","id":583231,"name":"ignored"}"#)
    })
    .await;

    let account = client(&server, None).account(&token()).await.unwrap();

    assert_eq!((account.login.as_str(), account.id), ("octocat", 583_231));
    let sent = &server.requests()[0];
    assert_eq!((sent.method.as_str(), sent.path.as_str()), ("GET", "/user"));
    assert_eq!(sent.headers["authorization"], "Bearer ghp_test_token");
    assert_eq!(sent.headers["accept"], "application/vnd.github+json");
    assert_eq!(sent.headers["x-github-api-version"], "2022-11-28");
    assert!(sent.headers["user-agent"].starts_with("DevLedger/"));
}

#[tokio::test]
async fn account_errors_are_classified() {
    let unauthorized =
        MockServer::start(|_| Reply::json(401, r#"{"message":"Bad credentials"}"#)).await;
    assert_eq!(
        client(&unauthorized, None)
            .account(&token())
            .await
            .unwrap_err(),
        GitHubError::Unauthorized
    );

    let forbidden = MockServer::start(|_| Reply::json(403, r#"{"message":"Forbidden"}"#)).await;
    assert_eq!(
        client(&forbidden, None)
            .account(&token())
            .await
            .unwrap_err(),
        GitHubError::Rejected(403)
    );

    let server_error = MockServer::start(|_| Reply::text(502, "bad gateway")).await;
    assert_eq!(
        client(&server_error, None)
            .account(&token())
            .await
            .unwrap_err(),
        GitHubError::Rejected(502)
    );

    let nonsense = MockServer::start(|_| Reply::json(200, "[1,2,3]")).await;
    assert_eq!(
        client(&nonsense, None).account(&token()).await.unwrap_err(),
        GitHubError::InvalidResponse
    );
}

#[tokio::test]
async fn rate_limits_report_how_long_to_wait() {
    let by_header = MockServer::start(|_| Reply::json(403, "{}").header("Retry-After", "60")).await;
    assert_eq!(
        client(&by_header, None)
            .account(&token())
            .await
            .unwrap_err(),
        GitHubError::RateLimited {
            retry_after: Some(Duration::from_secs(60))
        }
    );

    let in_a_while = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs()
        + 90;
    let by_reset = MockServer::start(move |_| {
        Reply::json(403, "{}")
            .header("x-ratelimit-remaining", "0")
            .header("x-ratelimit-reset", &in_a_while.to_string())
    })
    .await;
    match client(&by_reset, None).account(&token()).await.unwrap_err() {
        GitHubError::RateLimited {
            retry_after: Some(wait),
        } => {
            assert!((80..=95).contains(&wait.as_secs()), "{wait:?}");
        }
        other => panic!("expected a rate limit, got {other:?}"),
    }

    let too_many = MockServer::start(|_| Reply::json(429, "{}")).await;
    assert!(matches!(
        client(&too_many, None).account(&token()).await.unwrap_err(),
        GitHubError::RateLimited { .. }
    ));
}

// ----------------------------------------------------------------- safety

#[tokio::test]
async fn redirects_are_never_followed_so_tokens_cannot_be_forwarded() {
    let server = MockServer::start(|request| {
        if request.path == "/user" {
            Reply::text(302, "").header("Location", "/stolen")
        } else {
            Reply::json(200, r#"{"login":"x","id":1}"#)
        }
    })
    .await;

    let result = client(&server, None).account(&token()).await;

    assert_eq!(result.unwrap_err(), GitHubError::Rejected(302));
    assert_eq!(
        server.paths(),
        ["/user"],
        "the redirect target was never requested"
    );
}

#[tokio::test]
async fn oversized_responses_are_refused() {
    let huge = vec![b' '; 2 * 1024 * 1024];
    let server = MockServer::start(move |_| Reply::bytes(200, huge.clone())).await;

    let result = client(&server, None).account(&token()).await;

    assert_eq!(result.unwrap_err(), GitHubError::InvalidResponse);
}

#[tokio::test]
async fn an_unreachable_server_is_a_network_error() {
    let server = MockServer::start(|_| Reply::text(200, "")).await;
    let client = client(&server, Some("id"));
    drop(server); // nothing listens any more

    assert_eq!(
        client.account(&token()).await.unwrap_err(),
        GitHubError::Network
    );
}

#[tokio::test]
async fn tokens_do_not_leak_into_error_or_debug_text() {
    let server = MockServer::start(|_| Reply::json(401, "{}")).await;
    let client = client(&server, Some("id"));
    let error = client.account(&token()).await.unwrap_err();

    assert!(!format!("{error:?} {error} {client:?}").contains("ghp_test_token"));
}
