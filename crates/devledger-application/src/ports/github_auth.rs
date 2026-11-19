use std::time::Duration;

use super::{BoxFuture, SecretToken};

/// What GitHub returns when a device sign-in starts.
#[derive(Debug, Clone)]
pub struct DeviceCode {
    /// Identifies this sign-in attempt to GitHub; kept secret.
    pub device_code: SecretToken,
    /// The short code the person types at `verification_uri`.
    pub user_code: String,
    pub verification_uri: String,
    pub expires_in: Duration,
    /// Minimum time between polls.
    pub interval: Duration,
}

/// The answer to one poll of a pending device sign-in.
#[derive(Debug, Clone, PartialEq)]
pub enum DevicePoll {
    /// The person has not finished yet.
    Pending,
    /// Poll less often: use this interval from now on.
    SlowDown {
        interval: Duration,
    },
    Authorized(SecretToken),
    /// The person declined.
    Denied,
    /// The code expired before it was used.
    Expired,
}

/// Who a token belongs to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GitHubAccountInfo {
    pub login: String,
    pub id: u64,
}

/// Failures talking to GitHub. Messages are safe to show.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum GitHubError {
    #[error("GitHub sign-in is not set up in this build of DevLedger")]
    NotConfigured,
    #[error("DevLedger could not reach GitHub")]
    Network,
    #[error("GitHub did not accept this token")]
    Unauthorized,
    #[error("GitHub is limiting requests; try again later")]
    RateLimited { retry_after: Option<Duration> },
    #[error("GitHub refused the request (HTTP {0})")]
    Rejected(u16),
    #[error("GitHub sent a response DevLedger could not understand")]
    InvalidResponse,
    #[error("sign-in with a device code is disabled for this application on GitHub")]
    DeviceFlowDisabled,
    #[error("the sign-in was declined on GitHub")]
    AccessDenied,
    #[error("the sign-in code expired; start again")]
    CodeExpired,
}

pub type GitHubResult<T> = Result<T, GitHubError>;

/// The parts of GitHub's API used to sign in. Implementations must never
/// log tokens or codes.
pub trait GitHubAuthApi: Send + Sync {
    /// Whether device sign-in has a client identifier to use.
    fn device_flow_available(&self) -> bool;

    fn request_device_code(&self) -> BoxFuture<'_, GitHubResult<DeviceCode>>;

    fn poll_device_code<'a>(
        &'a self,
        code: &'a DeviceCode,
    ) -> BoxFuture<'a, GitHubResult<DevicePoll>>;

    /// Looks up the account a token belongs to (also proves the token works).
    fn account<'a>(
        &'a self,
        token: &'a SecretToken,
    ) -> BoxFuture<'a, GitHubResult<GitHubAccountInfo>>;
}
