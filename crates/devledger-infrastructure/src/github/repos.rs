//! Listing the repositories an account can access (`GET /user/repos`).

use std::collections::{HashMap, HashSet};
use std::time::Duration;

use devledger_application::ports::{
    BoxFuture, GitHubApi, GitHubError, GitHubResult, ListingPage, ListingStatus, RateLimit,
    RepositoryListing, SecretToken,
};
use reqwest::header::{ACCEPT, AUTHORIZATION, ETAG, HeaderValue, IF_NONE_MATCH, LINK};
use reqwest::{Client, Response, StatusCode};

use super::endpoints::GitHubEndpoints;
use super::http::{
    API_VERSION, build_client, network_error, rate_limit_or_rejection, rate_limit_snapshot,
    read_capped, wait_until_reset,
};
use super::link::next_link;
use super::wire::RepoBody;

/// The most GitHub allows per page.
const PER_PAGE: u32 = 100;
/// An error body is only read to recognise a rate limit.
const MAX_ERROR_BODY_BYTES: usize = 16 * 1024;

/// Limits that keep a listing polite and bounded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListingConfig {
    /// Stop after this many pages (100 repositories each) and report the
    /// listing as truncated.
    pub max_pages: usize,
    /// A page larger than this is refused.
    pub max_page_bytes: usize,
    /// Waits before each retry of a transient failure (network trouble, 502,
    /// 503, 504). One entry per retry; empty means never retry. Rate limits
    /// are never retried.
    pub retry_delays: Vec<Duration>,
}

impl Default for ListingConfig {
    fn default() -> Self {
        Self {
            max_pages: 50,
            max_page_bytes: 8 * 1024 * 1024,
            retry_delays: vec![Duration::from_millis(500), Duration::from_secs(2)],
        }
    }
}

/// Lists repositories through GitHub's REST API.
///
/// Safety properties: only HTTPS (see [`GitHubEndpoints`]); redirects are
/// never followed; the token is sent only to addresses under the configured
/// API address; pages are size-capped; tokens are never logged.
#[derive(Debug, Clone)]
pub struct GitHubRestClient {
    http: Client,
    endpoints: GitHubEndpoints,
    config: ListingConfig,
    /// Every page of a listing must start with this (API address + path).
    list_prefix: String,
}

impl GitHubRestClient {
    pub fn new(endpoints: GitHubEndpoints) -> Result<Self, reqwest::Error> {
        Self::with_config(endpoints, ListingConfig::default())
    }

    pub fn with_config(
        endpoints: GitHubEndpoints,
        config: ListingConfig,
    ) -> Result<Self, reqwest::Error> {
        let http = build_client(Duration::from_secs(30))?;
        let list_prefix = format!("{}/user/repos?", endpoints.api());
        Ok(Self {
            http,
            endpoints,
            config,
            list_prefix,
        })
    }

    fn first_page_url(&self) -> String {
        // `full_name` order is stable while a listing is read, so pages do not
        // shuffle under us, and unchanged pages keep their validators.
        format!(
            "{}per_page={PER_PAGE}&sort=full_name&direction=asc\
             &affiliation=owner,collaborator,organization_member",
            self.list_prefix
        )
    }

    async fn list(
        &self,
        token: &SecretToken,
        previous: &[ListingPage],
    ) -> GitHubResult<RepositoryListing> {
        // A token that cannot be a header value cannot be a working token.
        let mut auth = HeaderValue::from_str(&format!("Bearer {}", token.expose()))
            .map_err(|_| GitHubError::Unauthorized)?;
        auth.set_sensitive(true);

        let known: HashMap<&str, &ListingPage> = previous
            .iter()
            .map(|page| (page.url.as_str(), page))
            .collect();
        let max_pages = self.config.max_pages.max(1);
        let mut pages: Vec<ListingPage> = Vec::new();
        let mut visited: HashSet<String> = HashSet::new();
        let mut rate_limit: Option<RateLimit> = None;
        let mut url = self.first_page_url();

        let status = loop {
            if pages.len() >= max_pages {
                break ListingStatus::Truncated;
            }
            if !visited.insert(url.clone()) {
                tracing::warn!("GitHub pagination looped back to a page already read");
                break ListingStatus::Partial {
                    error: GitHubError::InvalidResponse,
                };
            }
            match self
                .read_page(&auth, &url, known.get(url.as_str()).copied())
                .await
            {
                Err(error) if pages.is_empty() => return Err(error),
                Err(error) => break ListingStatus::Partial { error },
                Ok((page, limit)) => {
                    rate_limit = limit.or(rate_limit);
                    let next = page.next.clone();
                    pages.push(page);
                    let Some(next) = next else {
                        break ListingStatus::Complete;
                    };
                    // The token goes wherever the next page lives, so it must
                    // live on GitHub's API and be a repository listing.
                    if !next.starts_with(&self.list_prefix) {
                        tracing::warn!("GitHub pointed pagination outside its own API; stopping");
                        break ListingStatus::Partial {
                            error: GitHubError::InvalidResponse,
                        };
                    }
                    if let Some(limit) = limit.filter(|limit| limit.remaining == 0) {
                        break ListingStatus::Partial {
                            error: GitHubError::RateLimited {
                                retry_after: wait_until_reset(&limit),
                            },
                        };
                    }
                    url = next;
                }
            }
        };
        tracing::debug!(pages = pages.len(), "GitHub repository listing finished");
        Ok(RepositoryListing {
            pages,
            status,
            rate_limit,
        })
    }

    async fn read_page(
        &self,
        auth: &HeaderValue,
        url: &str,
        cached: Option<&ListingPage>,
    ) -> GitHubResult<(ListingPage, Option<RateLimit>)> {
        // Cached validators may have come from disk; one that cannot be sent
        // simply means "download it again".
        let validator = cached
            .and_then(|page| page.etag.as_deref())
            .and_then(|etag| HeaderValue::from_str(etag).ok());
        let response = self.send(auth, url, validator.as_ref()).await?;

        let status = response.status();
        let limit = rate_limit_snapshot(response.headers());
        let next = next_link(
            response
                .headers()
                .get_all(LINK)
                .iter()
                .filter_map(|value| value.to_str().ok()),
        );

        match status {
            StatusCode::OK => {
                let etag = response
                    .headers()
                    .get(ETAG)
                    .and_then(|value| value.to_str().ok())
                    .filter(|etag| !etag.is_empty())
                    .map(str::to_owned);
                let bytes = read_capped(response, self.config.max_page_bytes).await?;
                let (repositories, skipped) = self.parse_page(&bytes)?;
                Ok((
                    ListingPage {
                        url: url.to_owned(),
                        etag,
                        next,
                        repositories,
                        skipped,
                        revalidated: false,
                    },
                    limit,
                ))
            }
            StatusCode::NOT_MODIFIED => {
                // Only believable if we asked; an unsolicited 304 proves nothing.
                let cached = cached
                    .filter(|_| validator.is_some())
                    .ok_or(GitHubError::InvalidResponse)?;
                Ok((
                    ListingPage {
                        url: url.to_owned(),
                        etag: cached.etag.clone(),
                        next: next.or_else(|| cached.next.clone()),
                        repositories: cached.repositories.clone(),
                        skipped: cached.skipped,
                        revalidated: true,
                    },
                    limit,
                ))
            }
            StatusCode::UNAUTHORIZED => Err(GitHubError::Unauthorized),
            StatusCode::FORBIDDEN | StatusCode::TOO_MANY_REQUESTS => {
                let headers = response.headers().clone();
                let body = read_capped(response, MAX_ERROR_BODY_BYTES)
                    .await
                    .unwrap_or_default();
                Err(rate_limit_or_rejection(status, &headers, &body))
            }
            other => Err(GitHubError::Rejected(other.as_u16())),
        }
    }

    /// Entries that cannot be understood are counted and left out; a page
    /// that is not a JSON array at all is an invalid response.
    fn parse_page(
        &self,
        bytes: &[u8],
    ) -> GitHubResult<(
        Vec<devledger_application::ports::RemoteRepositoryInfo>,
        usize,
    )> {
        let entries: Vec<serde_json::Value> =
            serde_json::from_slice(bytes).map_err(|_| GitHubError::InvalidResponse)?;
        let mut repositories = Vec::with_capacity(entries.len());
        let mut skipped = 0;
        for entry in entries {
            let info = serde_json::from_value::<RepoBody>(entry)
                .ok()
                .and_then(|body| body.into_info(self.endpoints.web()).ok());
            match info {
                Some(info) => repositories.push(info),
                None => skipped += 1,
            }
        }
        if skipped > 0 {
            tracing::warn!(
                skipped,
                "left out repositories GitHub described unexpectedly"
            );
        }
        Ok((repositories, skipped))
    }

    /// Sends one request, retrying transient failures a bounded number of
    /// times. A rate limit is returned as is: backing off is the caller's call.
    async fn send(
        &self,
        auth: &HeaderValue,
        url: &str,
        validator: Option<&HeaderValue>,
    ) -> GitHubResult<Response> {
        let mut delays = self.config.retry_delays.iter();
        loop {
            let mut request = self
                .http
                .get(url)
                .header(ACCEPT, "application/vnd.github+json")
                .header("X-GitHub-Api-Version", API_VERSION)
                .header(AUTHORIZATION, auth.clone());
            if let Some(validator) = validator {
                request = request.header(IF_NONE_MATCH, validator.clone());
            }
            let outcome = request.send().await;
            let transient = match &outcome {
                Err(_) => true,
                Ok(response) => matches!(response.status().as_u16(), 502..=504),
            };
            if transient {
                if let Some(delay) = delays.next() {
                    tokio::time::sleep(*delay).await;
                    continue;
                }
            }
            return outcome.map_err(|error| network_error(&error));
        }
    }
}

impl GitHubApi for GitHubRestClient {
    fn list_repositories<'a>(
        &'a self,
        token: &'a SecretToken,
        previous: &'a [ListingPage],
    ) -> BoxFuture<'a, GitHubResult<RepositoryListing>> {
        Box::pin(self.list(token, previous))
    }
}
