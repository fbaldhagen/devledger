use std::time::{Duration, SystemTime, UNIX_EPOCH};

use devledger_application::ports::{
    BoxFuture, DeviceCode, DevicePoll, GitHubAccountInfo, GitHubAuthApi, GitHubError, GitHubResult,
    SecretToken,
};
use reqwest::header::{ACCEPT, AUTHORIZATION, RETRY_AFTER};
use reqwest::redirect::Policy;
use reqwest::{Client, Response, StatusCode};
use serde::de::DeserializeOwned;

use super::endpoints::GitHubEndpoints;
use super::wire::{DeviceCodeBody, TokenBody, UserBody};

const API_VERSION: &str = "2022-11-28";
const MAX_BODY_BYTES: usize = 1024 * 1024;
const DEVICE_GRANT: &str = "urn:ietf:params:oauth:grant-type:device_code";
/// GitHub's documented default when `slow_down` carries no interval.
const DEFAULT_SLOWED_INTERVAL: Duration = Duration::from_secs(10);
const DEFAULT_EXPIRY: Duration = Duration::from_secs(900);
const DEFAULT_INTERVAL: Duration = Duration::from_secs(5);

/// Signs in to GitHub with the OAuth device flow, and looks up accounts.
///
/// Safety properties: only HTTPS (see [`GitHubEndpoints`]); redirects are
/// never followed (a redirect could carry a token to another host); responses
/// are size-capped; tokens and codes are never logged.
#[derive(Debug, Clone)]
pub struct GitHubAuthClient {
    http: Client,
    endpoints: GitHubEndpoints,
    client_id: Option<String>,
    scope: Option<String>,
}

impl GitHubAuthClient {
    /// `client_id` is the public identifier of the GitHub App or OAuth App
    /// DevLedger signs in through. Without one, device sign-in is unavailable
    /// but a pasted token still works. `scope` is only used by OAuth Apps.
    pub fn new(
        endpoints: GitHubEndpoints,
        client_id: Option<String>,
        scope: Option<String>,
    ) -> Result<Self, reqwest::Error> {
        let http = Client::builder()
            .user_agent(concat!("DevLedger/", env!("CARGO_PKG_VERSION")))
            .connect_timeout(Duration::from_secs(10))
            .timeout(Duration::from_secs(20))
            .redirect(Policy::none())
            .build()?;
        Ok(Self {
            http,
            endpoints,
            client_id: client_id.filter(|id| !id.trim().is_empty()),
            scope: scope.filter(|s| !s.trim().is_empty()),
        })
    }

    async fn read_device_code(&self) -> GitHubResult<DeviceCode> {
        let client_id = self
            .client_id
            .as_deref()
            .ok_or(GitHubError::NotConfigured)?;
        let mut form = vec![("client_id", client_id)];
        if let Some(scope) = &self.scope {
            form.push(("scope", scope));
        }
        let response = self
            .http
            .post(format!("{}/login/device/code", self.endpoints.web()))
            .header(ACCEPT, "application/json")
            .form(&form)
            .send()
            .await
            .map_err(|error| network_error(&error))?;
        let (status, body) = read_json::<DeviceCodeBody>(response).await?;

        if let Some(error) = body.error.as_deref() {
            return Err(match error {
                "device_flow_disabled" => GitHubError::DeviceFlowDisabled,
                _ => GitHubError::Rejected(status.as_u16()),
            });
        }
        if !status.is_success() {
            return Err(GitHubError::Rejected(status.as_u16()));
        }

        let (Some(device_code), Some(user_code), Some(verification_uri)) =
            (body.device_code, body.user_code, body.verification_uri)
        else {
            return Err(GitHubError::InvalidResponse);
        };
        // The person is asked to open this address, so it must be GitHub's.
        if !verification_uri.starts_with(self.endpoints.web()) {
            tracing::warn!("GitHub returned a verification address outside its own site");
            return Err(GitHubError::InvalidResponse);
        }
        Ok(DeviceCode {
            device_code: SecretToken::new(device_code).map_err(|_| GitHubError::InvalidResponse)?,
            user_code,
            verification_uri,
            expires_in: body.expires_in.map_or(DEFAULT_EXPIRY, Duration::from_secs),
            interval: body.interval.map_or(DEFAULT_INTERVAL, Duration::from_secs),
        })
    }

    async fn read_poll(&self, code: &DeviceCode) -> GitHubResult<DevicePoll> {
        let client_id = self
            .client_id
            .as_deref()
            .ok_or(GitHubError::NotConfigured)?;
        let form = [
            ("client_id", client_id),
            ("device_code", code.device_code.expose()),
            ("grant_type", DEVICE_GRANT),
        ];
        let response = self
            .http
            .post(format!("{}/login/oauth/access_token", self.endpoints.web()))
            .header(ACCEPT, "application/json")
            .form(&form)
            .send()
            .await
            .map_err(|error| network_error(&error))?;
        let (status, body) = read_json::<TokenBody>(response).await?;

        if let Some(token) = body.access_token {
            let token = SecretToken::new(token).map_err(|_| GitHubError::InvalidResponse)?;
            return Ok(DevicePoll::Authorized(token));
        }
        match body.error.as_deref() {
            Some("authorization_pending") => Ok(DevicePoll::Pending),
            Some("slow_down") => Ok(DevicePoll::SlowDown {
                interval: body
                    .interval
                    .map_or(DEFAULT_SLOWED_INTERVAL, Duration::from_secs),
            }),
            Some("expired_token") => Ok(DevicePoll::Expired),
            Some("access_denied") => Ok(DevicePoll::Denied),
            Some("device_flow_disabled") => Err(GitHubError::DeviceFlowDisabled),
            Some(_) => Err(GitHubError::Rejected(status.as_u16())),
            None => Err(GitHubError::InvalidResponse),
        }
    }

    async fn read_account(&self, token: &SecretToken) -> GitHubResult<GitHubAccountInfo> {
        let response = self
            .http
            .get(format!("{}/user", self.endpoints.api()))
            .header(ACCEPT, "application/vnd.github+json")
            .header("X-GitHub-Api-Version", API_VERSION)
            .header(AUTHORIZATION, format!("Bearer {}", token.expose()))
            .send()
            .await
            .map_err(|error| network_error(&error))?;

        match response.status() {
            StatusCode::UNAUTHORIZED => return Err(GitHubError::Unauthorized),
            StatusCode::FORBIDDEN | StatusCode::TOO_MANY_REQUESTS => {
                return Err(rate_limit_or_rejection(&response));
            }
            status if !status.is_success() => return Err(GitHubError::Rejected(status.as_u16())),
            _ => {}
        }
        let (_, user) = read_json::<UserBody>(response).await?;
        Ok(GitHubAccountInfo {
            login: user.login,
            id: user.id,
        })
    }
}

impl GitHubAuthApi for GitHubAuthClient {
    fn device_flow_available(&self) -> bool {
        self.client_id.is_some()
    }

    fn request_device_code(&self) -> BoxFuture<'_, GitHubResult<DeviceCode>> {
        Box::pin(self.read_device_code())
    }

    fn poll_device_code<'a>(
        &'a self,
        code: &'a DeviceCode,
    ) -> BoxFuture<'a, GitHubResult<DevicePoll>> {
        Box::pin(self.read_poll(code))
    }

    fn account<'a>(
        &'a self,
        token: &'a SecretToken,
    ) -> BoxFuture<'a, GitHubResult<GitHubAccountInfo>> {
        Box::pin(self.read_account(token))
    }
}

fn network_error(error: &reqwest::Error) -> GitHubError {
    // The error describes the failure kind, not request contents; still only
    // logged at debug level.
    tracing::debug!(%error, "GitHub request failed");
    GitHubError::Network
}

/// A 403/429 is a rate limit when GitHub says so; otherwise a plain refusal.
fn rate_limit_or_rejection(response: &Response) -> GitHubError {
    let headers = response.headers();
    let number = |name: &str| headers.get(name)?.to_str().ok()?.trim().parse::<u64>().ok();

    let retry_after = number(RETRY_AFTER.as_str())
        .map(Duration::from_secs)
        .or_else(|| {
            let reset = number("x-ratelimit-reset")?;
            let now = SystemTime::now().duration_since(UNIX_EPOCH).ok()?.as_secs();
            Some(Duration::from_secs(reset.saturating_sub(now)))
        });
    let limited = response.status() == StatusCode::TOO_MANY_REQUESTS
        || number("x-ratelimit-remaining") == Some(0)
        || headers.contains_key(RETRY_AFTER);
    if limited {
        GitHubError::RateLimited { retry_after }
    } else {
        GitHubError::Rejected(response.status().as_u16())
    }
}

/// Reads at most [`MAX_BODY_BYTES`] and parses it as JSON. Returns the status
/// too, because GitHub reports some errors as `200 {"error": ...}`.
async fn read_json<T: DeserializeOwned>(mut response: Response) -> GitHubResult<(StatusCode, T)> {
    let status = response.status();
    let mut bytes = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|error| network_error(&error))?
    {
        if bytes.len() + chunk.len() > MAX_BODY_BYTES {
            return Err(GitHubError::InvalidResponse);
        }
        bytes.extend_from_slice(&chunk);
    }
    match serde_json::from_slice(&bytes) {
        Ok(body) => Ok((status, body)),
        // An error status with an unparsable body is still a refusal.
        Err(_) if !status.is_success() => Err(GitHubError::Rejected(status.as_u16())),
        Err(_) => Err(GitHubError::InvalidResponse),
    }
}

/// Stands in when the HTTP client cannot be created (for example the TLS
/// stack failed to initialise), so the rest of the application keeps working.
#[derive(Debug, Clone, Copy, Default)]
pub struct UnavailableGitHub;

impl GitHubAuthApi for UnavailableGitHub {
    fn device_flow_available(&self) -> bool {
        false
    }

    fn request_device_code(&self) -> BoxFuture<'_, GitHubResult<DeviceCode>> {
        Box::pin(async { Err(GitHubError::Network) })
    }

    fn poll_device_code<'a>(
        &'a self,
        _code: &'a DeviceCode,
    ) -> BoxFuture<'a, GitHubResult<DevicePoll>> {
        Box::pin(async { Err(GitHubError::Network) })
    }

    fn account<'a>(
        &'a self,
        _token: &'a SecretToken,
    ) -> BoxFuture<'a, GitHubResult<GitHubAccountInfo>> {
        Box::pin(async { Err(GitHubError::Network) })
    }
}
