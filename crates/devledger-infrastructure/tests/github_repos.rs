//! The GitHub repository-listing client against a local mock server (never
//! real GitHub).

mod support;

use std::time::{Duration, Instant};

use devledger_application::ports::{
    GitHubApi, GitHubError, ListingPage, ListingStatus, RepositoryListing, SecretToken,
};
use devledger_domain::repositories::{OwnerKind, Visibility};
use devledger_infrastructure::github::{GitHubEndpoints, GitHubRestClient, ListingConfig};
use support::{MockServer, Recorded, Reply};

const TOKEN: &str = "ghp_test_token_123";

fn token() -> SecretToken {
    SecretToken::new(TOKEN).unwrap()
}

fn fast(max_pages: usize) -> ListingConfig {
    ListingConfig {
        max_pages,
        max_page_bytes: 1024 * 1024,
        retry_delays: vec![Duration::ZERO, Duration::ZERO],
    }
}

fn client_with(server: &MockServer, config: ListingConfig) -> GitHubRestClient {
    // The "website" is the real one so repository links can be recognised.
    let endpoints = GitHubEndpoints::custom("https://github.com", &server.base).unwrap();
    GitHubRestClient::with_config(endpoints, config).unwrap()
}

fn client(server: &MockServer) -> GitHubRestClient {
    client_with(server, fast(50))
}

async fn list(
    server: &MockServer,
    previous: &[ListingPage],
) -> Result<RepositoryListing, GitHubError> {
    client(server).list_repositories(&token(), previous).await
}

fn repo(id: u64, owner: &str, name: &str) -> String {
    format!(
        r#"{{"id":{id},"name":"{name}","owner":{{"login":"{owner}","id":7,"type":"User"}},"private":false,"visibility":"public","description":"about {name}","fork":false,"archived":false,"html_url":"https://github.com/{owner}/{name}","default_branch":"main","language":"Rust","pushed_at":"2024-02-29T12:00:00Z"}}"#
    )
}

fn array(items: &[String]) -> String {
    format!("[{}]", items.join(","))
}

/// Which page a request asks for: the first has no `page` parameter, later
/// ones (addresses taken from `Link`) start with `?page=N`.
fn page_of(request: &Recorded) -> u32 {
    request
        .path
        .split_once("?page=")
        .and_then(|(_, rest)| rest.split('&').next()?.parse().ok())
        .unwrap_or(1)
}

fn next_page(n: u32) -> String {
    format!("<{{base}}/user/repos?page={n}&per_page=100&sort=full_name>; rel=\"next\"")
}

/// A server with `pages` pages of two repositories each, `ETag` `"eN"` per page.
async fn paged_server(pages: u32) -> MockServer {
    MockServer::start(move |request| {
        let n = page_of(request);
        let etag = format!("\"e{n}\"");
        if request.headers.get("if-none-match") == Some(&etag) {
            return Reply::text(304, "").header("ETag", &etag);
        }
        let body = array(&[
            repo(u64::from(n) * 10 + 1, "octo", &format!("p{n}-a")),
            repo(u64::from(n) * 10 + 2, "octo", &format!("p{n}-b")),
        ]);
        let reply = Reply::json(200, &body).header("ETag", &etag);
        if n < pages {
            reply.header("Link", &next_page(n + 1))
        } else {
            reply
        }
    })
    .await
}

fn names(listing: &RepositoryListing) -> Vec<String> {
    listing
        .repositories()
        .iter()
        .map(|r| r.name.to_string())
        .collect()
}

// ------------------------------------------------------------- the request

#[tokio::test]
async fn a_single_page_is_requested_politely_and_mapped() {
    let server = MockServer::start(|_| {
        Reply::json(200, &array(&[repo(1, "octo", "hello")])).header("ETag", "\"abc\"")
    })
    .await;

    let listing = list(&server, &[]).await.unwrap();

    assert_eq!(listing.status, ListingStatus::Complete);
    assert_eq!(listing.pages.len(), 1);
    assert_eq!(listing.pages[0].etag.as_deref(), Some("\"abc\""));
    assert_eq!(listing.pages[0].next, None);
    assert!(!listing.pages[0].revalidated);

    let repos = listing.repositories();
    assert_eq!(repos.len(), 1);
    let r = repos[0];
    assert_eq!((r.remote_id.as_str(), r.owner.as_str()), ("1", "octo"));
    assert_eq!(r.owner_kind, OwnerKind::User);
    assert_eq!(r.visibility, Visibility::Public);
    assert_eq!(r.url.as_deref(), Some("https://github.com/octo/hello"));
    assert_eq!(r.language.as_deref(), Some("Rust"));

    let requests = server.requests();
    assert_eq!(requests.len(), 1);
    let sent = &requests[0];
    assert_eq!(sent.method, "GET");
    assert!(sent.path.starts_with("/user/repos?"));
    for wanted in ["per_page=100", "sort=full_name", "affiliation="] {
        assert!(sent.path.contains(wanted), "{wanted} in {}", sent.path);
    }
    assert_eq!(sent.headers["authorization"], format!("Bearer {TOKEN}"));
    assert_eq!(sent.headers["accept"], "application/vnd.github+json");
    assert_eq!(sent.headers["x-github-api-version"], "2022-11-28");
    assert!(sent.headers["user-agent"].starts_with("DevLedger/"));
    assert!(!sent.headers.contains_key("if-none-match"));
    // The token travels only in the header.
    assert!(!sent.path.contains(TOKEN) && !sent.body.contains(TOKEN));
}

#[tokio::test]
async fn a_token_that_cannot_be_a_header_is_refused_without_any_request() {
    let server = MockServer::start(|_| Reply::json(200, "[]")).await;
    let bad = SecretToken::new("abc\ndef").unwrap();
    let result = client(&server).list_repositories(&bad, &[]).await;
    assert_eq!(result.unwrap_err(), GitHubError::Unauthorized);
    assert!(server.requests().is_empty());
}

// -------------------------------------------------------------- pagination

#[tokio::test]
async fn pages_are_followed_through_link_headers_in_order() {
    let server = paged_server(3).await;

    let listing = list(&server, &[]).await.unwrap();

    assert_eq!(listing.status, ListingStatus::Complete);
    assert_eq!(listing.pages.len(), 3);
    assert_eq!(
        names(&listing),
        ["p1-a", "p1-b", "p2-a", "p2-b", "p3-a", "p3-b"]
    );
    let requests = server.requests();
    let pages: Vec<_> = requests.iter().map(page_of).collect();
    assert_eq!(pages, [1, 2, 3]);
    assert!(
        requests
            .iter()
            .all(|r| r.headers["authorization"] == format!("Bearer {TOKEN}"))
    );
    // Each page remembers where it lives and what comes next.
    assert!(
        listing.pages[0]
            .next
            .as_deref()
            .unwrap()
            .contains("?page=2")
    );
    assert!(listing.pages[2].next.is_none());
}

#[tokio::test]
async fn repositories_appearing_on_two_pages_are_listed_once() {
    let server = MockServer::start(|request| {
        if page_of(request) == 1 {
            Reply::json(200, &array(&[repo(1, "o", "a"), repo(2, "o", "b")]))
                .header("Link", &next_page(2))
        } else {
            // `b` shifted onto page 2 while the listing was being read.
            Reply::json(200, &array(&[repo(2, "o", "b"), repo(3, "o", "c")]))
        }
    })
    .await;

    let listing = list(&server, &[]).await.unwrap();
    assert_eq!(names(&listing), ["a", "b", "c"]);
}

#[tokio::test]
async fn the_page_limit_truncates_and_says_so_without_asking_for_more() {
    let server = MockServer::start(|request| {
        // Endless pagination.
        Reply::json(200, &array(&[repo(u64::from(page_of(request)), "o", "x")]))
            .header("Link", &next_page(page_of(request) + 1))
    })
    .await;

    let listing = client_with(&server, fast(2))
        .list_repositories(&token(), &[])
        .await
        .unwrap();

    assert_eq!(listing.status, ListingStatus::Truncated);
    assert!(!listing.is_complete());
    assert_eq!(listing.pages.len(), 2);
    assert_eq!(server.requests().len(), 2);
}

#[tokio::test]
async fn pagination_that_loops_back_stops() {
    // Every page, including page 2, says the next page is page 2.
    let server = MockServer::start(|_| {
        Reply::json(200, &array(&[repo(1, "o", "a")])).header("Link", &next_page(2))
    })
    .await;

    let listing = list(&server, &[]).await.unwrap();

    assert_eq!(
        listing.status,
        ListingStatus::Partial {
            error: GitHubError::InvalidResponse
        }
    );
    // Page 1, then page 2 once; the repeat of page 2 is never requested.
    assert_eq!(server.requests().len(), 2);
}

// ----------------------------------------------------- never leak the token

#[tokio::test]
async fn a_next_link_to_another_place_is_refused_and_the_token_goes_nowhere_else() {
    let elsewhere = MockServer::start(|_| Reply::json(200, "[]")).await;
    let other = elsewhere.base.clone();

    for hostile in [
        // Another host.
        format!("{other}/user/repos?page=2"),
        // Same server, different endpoint.
        "{base}/user/orgs?page=2".to_owned(),
        // A path that merely starts like the listing's.
        "{base}/user/reposx?page=2".to_owned(),
        // Lookalike host using the server's own address as user-info.
        format!(
            "{{base}}@{}/user/repos?page=2",
            other.trim_start_matches("http://")
        ),
        // Not even a URL.
        "garbage".to_owned(),
    ] {
        let link = format!("<{hostile}>; rel=\"next\"");
        let server = MockServer::start(move |_| {
            Reply::json(200, &array(&[repo(1, "o", "a")])).header("Link", &link)
        })
        .await;

        let listing = list(&server, &[]).await.unwrap();

        assert_eq!(
            listing.status,
            ListingStatus::Partial {
                error: GitHubError::InvalidResponse
            },
            "{hostile}"
        );
        // What was read before the bad link is kept.
        assert_eq!(names(&listing), ["a"], "{hostile}");
        assert_eq!(server.requests().len(), 1, "{hostile}");
    }
    assert!(
        elsewhere.requests().is_empty(),
        "the other server was contacted"
    );
}

#[tokio::test]
async fn redirects_are_not_followed_so_the_token_cannot_be_carried_away() {
    let elsewhere = MockServer::start(|_| Reply::json(200, "[]")).await;
    let target = format!("{}/user/repos", elsewhere.base);
    let server = MockServer::start(move |_| Reply::text(302, "").header("Location", &target)).await;

    let result = list(&server, &[]).await;

    assert_eq!(result.unwrap_err(), GitHubError::Rejected(302));
    assert!(elsewhere.requests().is_empty());
}

// --------------------------------------------------------------- caching

#[tokio::test]
async fn unchanged_pages_are_revalidated_per_page_without_downloading_again() {
    let server = paged_server(2).await;
    let first = list(&server, &[]).await.unwrap();
    assert_eq!(first.pages[0].etag.as_deref(), Some("\"e1\""));
    assert_eq!(first.pages[1].etag.as_deref(), Some("\"e2\""));

    let second = list(&server, &first.pages).await.unwrap();

    assert_eq!(second.status, ListingStatus::Complete);
    assert!(second.pages.iter().all(|p| p.revalidated));
    assert_eq!(names(&second), names(&first));
    assert_eq!(second.pages[0].next, first.pages[0].next);

    let requests = server.requests();
    let sent: Vec<_> = requests[2..]
        .iter()
        .map(|r| r.headers.get("if-none-match").cloned())
        .collect();
    assert_eq!(sent, [Some("\"e1\"".to_owned()), Some("\"e2\"".to_owned())]);
}

#[tokio::test]
async fn a_changed_page_is_downloaded_while_unchanged_ones_are_reused() {
    let server = paged_server(2).await;
    let first = list(&server, &[]).await.unwrap();

    // Pretend page 2 was cached under an older validator.
    let mut cached = first.pages.clone();
    cached[1].etag = Some("\"stale\"".to_owned());
    cached[1].repositories.clear();

    let second = list(&server, &cached).await.unwrap();

    let flags: Vec<_> = second.pages.iter().map(|p| p.revalidated).collect();
    assert_eq!(flags, [true, false]);
    assert_eq!(names(&second), names(&first));
    assert_eq!(second.pages[1].etag.as_deref(), Some("\"e2\""));
}

#[tokio::test]
async fn a_304_without_a_link_header_continues_from_the_cached_next_address() {
    // Real servers need not repeat `Link` on a 304.
    let server = paged_server(2).await;
    let first = list(&server, &[]).await.unwrap();
    assert!(first.pages[0].next.is_some());

    let second = list(&server, &first.pages).await.unwrap();
    assert_eq!(second.pages.len(), 2);
    assert_eq!(page_of(&server.requests()[3]), 2);
}

#[tokio::test]
async fn a_304_nobody_asked_for_is_not_believed() {
    let server = MockServer::start(|_| Reply::text(304, "")).await;
    assert_eq!(
        list(&server, &[]).await.unwrap_err(),
        GitHubError::InvalidResponse
    );
}

#[tokio::test]
async fn a_304_is_not_believed_when_no_validator_was_sent_even_if_a_page_is_cached() {
    // The cached page has no usable validator, so nothing was sent for GitHub
    // to confirm; a 304 anyway must not be taken as "the cache is current".
    let server = MockServer::start(|_| Reply::text(304, "")).await;
    list(&server, &[]).await.unwrap_err();
    let first_page = format!("{}{}", server.base, server.requests()[0].path);
    let cached = ListingPage {
        url: first_page,
        etag: None,
        next: None,
        repositories: vec![],
        skipped: 0,
        revalidated: false,
    };

    assert_eq!(
        list(&server, &[cached]).await.unwrap_err(),
        GitHubError::InvalidResponse
    );
}

#[tokio::test]
async fn a_cached_validator_that_cannot_be_sent_just_means_download_again() {
    let server = MockServer::start(|_| Reply::json(200, &array(&[repo(1, "o", "a")]))).await;
    let first = list(&server, &[]).await.unwrap();
    let mut cached = first.pages.clone();
    cached[0].etag = Some("bad\nvalue".to_owned());

    let again = list(&server, &cached).await.unwrap();

    assert_eq!(names(&again), ["a"]);
    assert!(!server.requests()[1].headers.contains_key("if-none-match"));
}

// ------------------------------------------------------------ authorisation

#[tokio::test]
async fn a_rejected_token_on_the_first_page_is_unauthorized() {
    let server = MockServer::start(|_| Reply::json(401, r#"{"message":"Bad credentials"}"#)).await;
    assert_eq!(
        list(&server, &[]).await.unwrap_err(),
        GitHubError::Unauthorized
    );
    assert_eq!(server.requests().len(), 1);
}

#[tokio::test]
async fn a_token_revoked_mid_listing_keeps_what_was_read() {
    let server = MockServer::start(|request| {
        if page_of(request) == 1 {
            Reply::json(200, &array(&[repo(1, "o", "a")])).header("Link", &next_page(2))
        } else {
            Reply::json(401, "{}")
        }
    })
    .await;

    let listing = list(&server, &[]).await.unwrap();

    assert_eq!(
        listing.status,
        ListingStatus::Partial {
            error: GitHubError::Unauthorized
        }
    );
    assert_eq!(names(&listing), ["a"]);
}

#[tokio::test]
async fn ordinary_refusals_are_reported_with_their_status() {
    for status in [403, 404, 422, 500] {
        let server = MockServer::start(move |_| {
            Reply::json(status, r#"{"message":"Resource not accessible"}"#)
        })
        .await;
        // None of these is a transient failure, so none is retried.
        assert_eq!(
            list(&server, &[]).await.unwrap_err(),
            GitHubError::Rejected(status),
            "{status}"
        );
        assert_eq!(server.requests().len(), 1, "{status} must not be retried");
    }
}

// ------------------------------------------------------------ rate limits

fn in_a_while(seconds: u64) -> String {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs();
    (now + seconds).to_string()
}

#[tokio::test]
async fn an_exhausted_allowance_stops_at_once_with_the_wait() {
    let reset = in_a_while(120);
    let server = MockServer::start(move |_| {
        Reply::json(403, r#"{"message":"API rate limit exceeded"}"#)
            .header("x-ratelimit-remaining", "0")
            .header("x-ratelimit-reset", &reset)
    })
    .await;

    let error = list(&server, &[]).await.unwrap_err();

    match error {
        GitHubError::RateLimited {
            retry_after: Some(wait),
        } => assert!(
            (60..=121).contains(&wait.as_secs()),
            "unexpected wait {wait:?}"
        ),
        other => panic!("expected a rate limit, got {other:?}"),
    }
    assert_eq!(
        server.requests().len(),
        1,
        "a limited client must not retry"
    );
}

#[tokio::test]
async fn retry_after_and_secondary_limits_are_honoured_without_retrying() {
    let with_header =
        MockServer::start(|_| Reply::json(429, "{}").header("Retry-After", "30")).await;
    assert_eq!(
        list(&with_header, &[]).await.unwrap_err(),
        GitHubError::RateLimited {
            retry_after: Some(Duration::from_secs(30))
        }
    );
    assert_eq!(with_header.requests().len(), 1);

    let secondary = MockServer::start(|_| {
        Reply::json(
            403,
            r#"{"message":"You have exceeded a secondary rate limit."}"#,
        )
    })
    .await;
    assert_eq!(
        list(&secondary, &[]).await.unwrap_err(),
        GitHubError::RateLimited {
            retry_after: Some(Duration::from_secs(60))
        }
    );
    assert_eq!(secondary.requests().len(), 1);
}

#[tokio::test]
async fn a_limit_hit_on_a_later_page_keeps_the_earlier_pages() {
    let server = MockServer::start(|request| {
        if page_of(request) == 1 {
            Reply::json(200, &array(&[repo(1, "o", "a")])).header("Link", &next_page(2))
        } else {
            Reply::json(429, "{}").header("Retry-After", "10")
        }
    })
    .await;

    let listing = list(&server, &[]).await.unwrap();

    assert_eq!(
        listing.status,
        ListingStatus::Partial {
            error: GitHubError::RateLimited {
                retry_after: Some(Duration::from_secs(10))
            }
        }
    );
    assert_eq!(names(&listing), ["a"]);
    assert_eq!(server.requests().len(), 2);
}

#[tokio::test]
async fn it_stops_before_spending_the_last_of_the_allowance_and_reports_the_position() {
    let reset = in_a_while(300);
    let server = MockServer::start(move |_| {
        Reply::json(200, &array(&[repo(1, "o", "a")]))
            .header("Link", &next_page(2))
            .header("x-ratelimit-remaining", "0")
            .header("x-ratelimit-reset", &reset)
    })
    .await;

    let listing = list(&server, &[]).await.unwrap();

    assert!(matches!(
        listing.status,
        ListingStatus::Partial {
            error: GitHubError::RateLimited {
                retry_after: Some(_)
            }
        }
    ));
    assert_eq!(listing.pages.len(), 1);
    assert_eq!(listing.rate_limit.unwrap().remaining, 0);
    assert_eq!(server.requests().len(), 1);
}

#[tokio::test]
async fn the_rate_limit_position_is_reported_on_success() {
    let server = MockServer::start(|_| {
        Reply::json(200, "[]")
            .header("x-ratelimit-remaining", "4321")
            .header("x-ratelimit-reset", "2000000000")
    })
    .await;
    let limit = list(&server, &[]).await.unwrap().rate_limit.unwrap();
    assert_eq!(limit.remaining, 4321);
    assert_eq!(limit.resets_at.unwrap().unix_millis(), 2_000_000_000_000);
}

// -------------------------------------------------- transient failures

#[tokio::test]
async fn a_brief_server_error_is_retried_and_then_succeeds() {
    // The first request fails with 503; the second succeeds.
    let attempts = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let server = MockServer::start(move |_| {
        if attempts.fetch_add(1, std::sync::atomic::Ordering::SeqCst) == 0 {
            Reply::json(503, "{}")
        } else {
            Reply::json(200, &array(&[repo(1, "o", "a")]))
        }
    })
    .await;

    let listing = list(&server, &[]).await.unwrap();

    assert_eq!(names(&listing), ["a"]);
    assert_eq!(server.requests().len(), 2);
}

#[tokio::test]
async fn persistent_server_errors_give_up_after_the_configured_retries() {
    let server = MockServer::start(|_| Reply::json(503, "{}")).await;
    assert_eq!(
        list(&server, &[]).await.unwrap_err(),
        GitHubError::Rejected(503)
    );
    // The first try plus two retries, never more.
    assert_eq!(server.requests().len(), 3);
}

#[tokio::test]
async fn retries_can_be_switched_off() {
    let server = MockServer::start(|_| Reply::json(502, "{}")).await;
    let config = ListingConfig {
        retry_delays: vec![],
        ..fast(50)
    };
    let result = client_with(&server, config)
        .list_repositories(&token(), &[])
        .await;
    assert_eq!(result.unwrap_err(), GitHubError::Rejected(502));
    assert_eq!(server.requests().len(), 1);
}

#[tokio::test]
async fn an_unreachable_server_is_a_network_error() {
    // Find a port nothing listens on.
    let port = {
        let socket = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        socket.local_addr().unwrap().port()
    };
    let endpoints =
        GitHubEndpoints::custom("https://github.com", &format!("http://127.0.0.1:{port}")).unwrap();
    let client = GitHubRestClient::with_config(endpoints, fast(50)).unwrap();

    let result = client.list_repositories(&token(), &[]).await;

    assert_eq!(result.unwrap_err(), GitHubError::Network);
}

// ------------------------------------------------- malformed and oversized

#[tokio::test]
async fn pages_that_are_not_a_json_array_are_invalid() {
    for body in ["not json", "{}", r#"{"message":"hi"}"#, "", "[1,2"] {
        let server = MockServer::start(move |_| Reply::json(200, body)).await;
        assert_eq!(
            list(&server, &[]).await.unwrap_err(),
            GitHubError::InvalidResponse,
            "{body:?}"
        );
    }
}

#[tokio::test]
async fn a_malformed_later_page_keeps_the_earlier_ones() {
    let server = MockServer::start(|request| {
        if page_of(request) == 1 {
            Reply::json(200, &array(&[repo(1, "o", "a")])).header("Link", &next_page(2))
        } else {
            Reply::json(200, "<html>oops</html>")
        }
    })
    .await;

    let listing = list(&server, &[]).await.unwrap();

    assert_eq!(
        listing.status,
        ListingStatus::Partial {
            error: GitHubError::InvalidResponse
        }
    );
    assert_eq!(names(&listing), ["a"]);
}

#[tokio::test]
async fn entries_that_cannot_be_understood_are_counted_and_left_out() {
    let body = format!(
        r#"[{good},{{"name":"no-id","owner":{{"login":"o","id":1}},"private":false}},{{"id":9,"name":"  ","owner":{{"login":"o","id":1}},"private":false}},"not even an object"]"#,
        good = repo(1, "o", "good")
    );
    let server = MockServer::start(move |_| Reply::json(200, &body)).await;

    let listing = list(&server, &[]).await.unwrap();

    assert_eq!(names(&listing), ["good"]);
    assert_eq!(listing.skipped(), 3);
    assert_eq!(listing.status, ListingStatus::Complete);
}

#[tokio::test]
async fn an_oversized_page_is_refused_and_does_not_sink_earlier_pages() {
    let config = ListingConfig {
        max_page_bytes: 1024,
        ..fast(50)
    };
    let huge = vec![b' '; 10 * 1024];

    let only_huge = {
        let huge = huge.clone();
        MockServer::start(move |_| Reply::bytes(200, huge.clone())).await
    };
    let result = client_with(&only_huge, config.clone())
        .list_repositories(&token(), &[])
        .await;
    assert_eq!(result.unwrap_err(), GitHubError::InvalidResponse);

    let second_huge = MockServer::start(move |request| {
        if page_of(request) == 1 {
            Reply::json(200, &array(&[repo(1, "o", "a")])).header("Link", &next_page(2))
        } else {
            Reply::bytes(200, huge.clone())
        }
    })
    .await;
    let listing = client_with(&second_huge, config)
        .list_repositories(&token(), &[])
        .await
        .unwrap();
    assert_eq!(
        listing.status,
        ListingStatus::Partial {
            error: GitHubError::InvalidResponse
        }
    );
    assert_eq!(names(&listing), ["a"]);
}

// ------------------------------------------------------------ cancellation

#[tokio::test]
async fn dropping_the_future_cancels_the_listing_and_asks_for_nothing_more() {
    let server = MockServer::start(|request| {
        if page_of(request) == 1 {
            Reply::json(200, &array(&[repo(1, "o", "a")]))
                .header("Link", &next_page(2))
                .delayed(Duration::from_millis(30))
        } else {
            Reply::json(200, "[]").delayed(Duration::from_secs(30))
        }
    })
    .await;
    let client = client(&server);
    let token = token();

    let started = Instant::now();
    let outcome = tokio::time::timeout(
        Duration::from_millis(400),
        client.list_repositories(&token, &[]),
    )
    .await;

    assert!(outcome.is_err(), "the slow page should have timed out");
    assert!(started.elapsed() < Duration::from_secs(5));
    // Give a runaway task the chance to misbehave, then check it did not.
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(server.requests().len(), 2);
}
