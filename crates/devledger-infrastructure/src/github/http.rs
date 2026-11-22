//! HTTP behaviour shared by the GitHub adapters.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use devledger_application::ports::{GitHubError, GitHubResult, RateLimit};
use devledger_domain::common::Timestamp;
use reqwest::header::HeaderMap;
use reqwest::redirect::Policy;
use reqwest::{Client, Response, StatusCode};

pub(super) const API_VERSION: &str = "2022-11-28";

/// GitHub's guidance when a secondary limit names no wait: "at least a minute".
const DEFAULT_SECONDARY_WAIT: Duration = Duration::from_secs(60);

/// Builds the one kind of HTTP client DevLedger uses for GitHub: redirects are
/// never followed (a redirect could carry a token to another host), and every
/// request has a timeout.
pub(super) fn build_client(timeout: Duration) -> Result<Client, reqwest::Error> {
    Client::builder()
        .user_agent(concat!("DevLedger/", env!("CARGO_PKG_VERSION")))
        .connect_timeout(Duration::from_secs(10))
        .timeout(timeout)
        .redirect(Policy::none())
        .build()
}

pub(super) fn network_error(error: &reqwest::Error) -> GitHubError {
    // The error describes the failure kind, not request contents; still only
    // logged at debug level.
    tracing::debug!(%error, "GitHub request failed");
    GitHubError::Network
}

/// Reads at most `max` bytes of the body.
pub(super) async fn read_capped(mut response: Response, max: usize) -> GitHubResult<Vec<u8>> {
    let mut bytes = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|error| network_error(&error))?
    {
        if bytes.len() + chunk.len() > max {
            return Err(GitHubError::InvalidResponse);
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs())
}

fn number(headers: &HeaderMap, name: &str) -> Option<u64> {
    headers.get(name)?.to_str().ok()?.trim().parse().ok()
}

/// A refusal is a rate limit when GitHub says so; otherwise a plain refusal.
///
/// `body` is only consulted for a 403, which is how GitHub reports secondary
/// limits that carry no headers.
pub(super) fn rate_limit_or_rejection(
    status: StatusCode,
    headers: &HeaderMap,
    body: &[u8],
) -> GitHubError {
    classify_rejection(status, headers, body, now_secs())
}

fn classify_rejection(
    status: StatusCode,
    headers: &HeaderMap,
    body: &[u8],
    now: u64,
) -> GitHubError {
    let explicit = number(headers, "retry-after").map(Duration::from_secs);
    let exhausted = number(headers, "x-ratelimit-remaining") == Some(0);
    let until_reset = number(headers, "x-ratelimit-reset")
        .map(|reset| Duration::from_secs(reset.saturating_sub(now)));
    let secondary = status == StatusCode::TOO_MANY_REQUESTS
        || (status == StatusCode::FORBIDDEN && mentions_rate_limit(body));

    if !(secondary || exhausted || explicit.is_some()) {
        return GitHubError::Rejected(status.as_u16());
    }
    // Retry-After is the server's own word; the reset time is only a wait
    // when the primary allowance is used up; a bare secondary limit means
    // "about a minute".
    let retry_after = explicit
        .or(if exhausted { until_reset } else { None })
        .or(secondary.then_some(DEFAULT_SECONDARY_WAIT));
    GitHubError::RateLimited { retry_after }
}

fn mentions_rate_limit(body: &[u8]) -> bool {
    String::from_utf8_lossy(body)
        .to_ascii_lowercase()
        .contains("rate limit")
}

/// The rate-limit position GitHub reported on a response, if it did.
pub(super) fn rate_limit_snapshot(headers: &HeaderMap) -> Option<RateLimit> {
    let remaining = number(headers, "x-ratelimit-remaining")?;
    let resets_at = number(headers, "x-ratelimit-reset")
        .and_then(|seconds| i64::try_from(seconds).ok())
        .and_then(|seconds| seconds.checked_mul(1000))
        .map(Timestamp::from_unix_millis);
    Some(RateLimit {
        remaining,
        resets_at,
    })
}

/// How long until `limit` resets, as of the current time.
pub(super) fn wait_until_reset(limit: &RateLimit) -> Option<Duration> {
    let reset = u64::try_from(limit.resets_at?.unix_millis()).ok()?;
    let now = now_secs().saturating_mul(1000);
    Some(Duration::from_millis(reset.saturating_sub(now)))
}

#[cfg(test)]
mod tests {
    use reqwest::header::HeaderValue;

    use super::*;

    fn headers(pairs: &[(&'static str, &str)]) -> HeaderMap {
        let mut map = HeaderMap::new();
        for (name, value) in pairs {
            map.insert(*name, HeaderValue::from_str(value).unwrap());
        }
        map
    }

    fn limited(retry_after: Option<u64>) -> GitHubError {
        GitHubError::RateLimited {
            retry_after: retry_after.map(Duration::from_secs),
        }
    }

    #[test]
    fn retry_after_wins_over_the_reset_time() {
        let h = headers(&[
            ("retry-after", "42"),
            ("x-ratelimit-remaining", "0"),
            ("x-ratelimit-reset", "2000"),
        ]);
        assert_eq!(
            classify_rejection(StatusCode::FORBIDDEN, &h, b"", 1000),
            limited(Some(42))
        );
    }

    #[test]
    fn an_exhausted_allowance_waits_until_the_reset_and_never_negative() {
        let h = headers(&[
            ("x-ratelimit-remaining", "0"),
            ("x-ratelimit-reset", "1090"),
        ]);
        assert_eq!(
            classify_rejection(StatusCode::FORBIDDEN, &h, b"", 1000),
            limited(Some(90))
        );
        assert_eq!(
            classify_rejection(StatusCode::FORBIDDEN, &h, b"", 5000),
            limited(Some(0))
        );
    }

    #[test]
    fn a_secondary_limit_without_headers_waits_a_minute() {
        let body = br#"{"message":"You have exceeded a secondary rate limit."}"#;
        assert_eq!(
            classify_rejection(StatusCode::FORBIDDEN, &HeaderMap::new(), body, 0),
            limited(Some(60))
        );
        assert_eq!(
            classify_rejection(StatusCode::TOO_MANY_REQUESTS, &HeaderMap::new(), b"", 0),
            limited(Some(60))
        );
    }

    #[test]
    fn the_primary_reset_time_is_not_used_for_a_secondary_limit() {
        // Plenty of primary allowance left, but a 429: the reset time is for
        // a different window and would be a misleading wait.
        let h = headers(&[
            ("x-ratelimit-remaining", "4000"),
            ("x-ratelimit-reset", "9999"),
        ]);
        assert_eq!(
            classify_rejection(StatusCode::TOO_MANY_REQUESTS, &h, b"", 1000),
            limited(Some(60))
        );
    }

    #[test]
    fn an_ordinary_forbidden_is_a_rejection_not_a_rate_limit() {
        let body = br#"{"message":"Resource not accessible by personal access token"}"#;
        assert_eq!(
            classify_rejection(StatusCode::FORBIDDEN, &HeaderMap::new(), body, 0),
            GitHubError::Rejected(403)
        );
    }

    #[test]
    fn snapshots_read_remaining_and_reset() {
        let h = headers(&[
            ("x-ratelimit-remaining", "12"),
            ("x-ratelimit-reset", "100"),
        ]);
        assert_eq!(
            rate_limit_snapshot(&h),
            Some(RateLimit {
                remaining: 12,
                resets_at: Some(Timestamp::from_unix_millis(100_000)),
            })
        );
        assert_eq!(rate_limit_snapshot(&HeaderMap::new()), None);
        // Garbage is ignored rather than trusted.
        let junk = headers(&[("x-ratelimit-remaining", "lots")]);
        assert_eq!(rate_limit_snapshot(&junk), None);
    }
}
