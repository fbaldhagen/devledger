use std::fmt;
use std::sync::Arc;
use std::time::Duration;

use tokio::time::Instant;

use crate::blocking::blocking;
use crate::cancel::CancelToken;
use crate::error::{ApplicationError, ApplicationResult};
use crate::ports::{
    CredentialStore, DeviceCode, DevicePoll, GitHubAccountInfo, GitHubAuthApi, GitHubError,
    PreferencesStore, SecretToken, StorageKind,
};

/// Key under which the GitHub token is kept in the credential store.
const CREDENTIAL_ACCOUNT: &str = "github";
/// Non-secret: which account is signed in (shown in the UI).
const LOGIN_PREFERENCE: &str = "github.login";

/// How often cancellation is noticed while waiting between polls.
const WAIT_SLICE: Duration = Duration::from_millis(500);
/// Never poll faster than this, whatever the server says.
const MIN_INTERVAL: Duration = Duration::from_secs(1);
/// Consecutive network failures tolerated while polling.
const MAX_TRANSIENT_FAILURES: u32 = 3;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AccountState {
    SignedOut,
    SignedIn { login: String },
}

/// Everything the UI needs to describe the GitHub connection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccountStatus {
    pub state: AccountState,
    pub storage: StorageKind,
    /// Whether "sign in with a device code" can be offered.
    pub device_flow_available: bool,
}

/// A device sign-in in progress: what to show the person.
#[derive(Clone)]
pub struct DeviceChallenge {
    pub user_code: String,
    pub verification_uri: String,
    pub expires_in: Duration,
    code: DeviceCode,
}

impl fmt::Debug for DeviceChallenge {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DeviceChallenge")
            .field("verification_uri", &self.verification_uri)
            .finish_non_exhaustive()
    }
}

/// Use cases for connecting a GitHub account.
#[derive(Clone)]
pub struct GitHubAccountService {
    inner: Arc<Inner>,
}

struct Inner {
    api: Arc<dyn GitHubAuthApi>,
    credentials: Arc<dyn CredentialStore>,
    preferences: Arc<dyn PreferencesStore>,
}

impl fmt::Debug for GitHubAccountService {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("GitHubAccountService")
            .finish_non_exhaustive()
    }
}

impl GitHubAccountService {
    #[must_use]
    pub fn new(
        api: Arc<dyn GitHubAuthApi>,
        credentials: Arc<dyn CredentialStore>,
        preferences: Arc<dyn PreferencesStore>,
    ) -> Self {
        Self {
            inner: Arc::new(Inner {
                api,
                credentials,
                preferences,
            }),
        }
    }

    /// Who is signed in. Blocking (reads the keyring); call from a worker thread.
    ///
    /// A remembered login without a stored token (for example after a restart
    /// when only session storage was available) counts as signed out, and the
    /// stale record is cleared.
    pub fn status(&self) -> ApplicationResult<AccountStatus> {
        let inner = &self.inner;
        let login = inner
            .preferences
            .get_preference(LOGIN_PREFERENCE)?
            .filter(|login| !login.is_empty());

        let state = match login {
            None => AccountState::SignedOut,
            Some(login) => {
                if inner.credentials.load(CREDENTIAL_ACCOUNT)?.is_some() {
                    AccountState::SignedIn { login }
                } else {
                    inner.preferences.set_preference(LOGIN_PREFERENCE, "")?;
                    AccountState::SignedOut
                }
            }
        };
        Ok(AccountStatus {
            state,
            storage: inner.credentials.kind(),
            device_flow_available: inner.api.device_flow_available(),
        })
    }

    /// Starts a device sign-in and returns the code to show.
    pub async fn begin_device_sign_in(&self) -> ApplicationResult<DeviceChallenge> {
        let code = self.inner.api.request_device_code().await?;
        Ok(DeviceChallenge {
            user_code: code.user_code.clone(),
            verification_uri: code.verification_uri.clone(),
            expires_in: code.expires_in,
            code,
        })
    }

    /// Waits for the person to authorise `challenge` on GitHub, then stores
    /// the token. Polls no faster than GitHub allows, backs off when asked,
    /// and stops on expiry, refusal or `cancel`.
    pub async fn finish_device_sign_in(
        &self,
        challenge: &DeviceChallenge,
        cancel: &CancelToken,
    ) -> ApplicationResult<GitHubAccountInfo> {
        let deadline = Instant::now() + challenge.code.expires_in;
        let mut interval = challenge.code.interval.max(MIN_INTERVAL);
        let mut failures = 0;

        loop {
            wait(interval, cancel, deadline).await?;
            match self.inner.api.poll_device_code(&challenge.code).await {
                Ok(DevicePoll::Pending) => failures = 0,
                Ok(DevicePoll::SlowDown { interval: slower }) => {
                    failures = 0;
                    interval = slower.max(interval);
                }
                Ok(DevicePoll::Authorized(token)) => return self.complete(token).await,
                Ok(DevicePoll::Denied) => return Err(GitHubError::AccessDenied.into()),
                Ok(DevicePoll::Expired) => return Err(GitHubError::CodeExpired.into()),
                // A flaky connection should not abort a sign-in the person is
                // in the middle of; repeated failure should.
                Err(error @ (GitHubError::Network | GitHubError::RateLimited { .. })) => {
                    failures += 1;
                    if failures >= MAX_TRANSIENT_FAILURES {
                        return Err(error.into());
                    }
                }
                Err(error) => return Err(error.into()),
            }
        }
    }

    /// Signs in with a token the person created on GitHub.
    pub async fn sign_in_with_token(&self, raw: &str) -> ApplicationResult<GitHubAccountInfo> {
        self.complete(SecretToken::new(raw)?).await
    }

    /// Forgets the account on this computer. (Revoking the token at GitHub is
    /// the person's choice; it is not possible without the app's secret.)
    pub fn sign_out(&self) -> ApplicationResult<()> {
        self.inner.credentials.delete(CREDENTIAL_ACCOUNT)?;
        self.inner
            .preferences
            .set_preference(LOGIN_PREFERENCE, "")?;
        Ok(())
    }

    /// Verifies `token` with GitHub, then stores it and the account name.
    async fn complete(&self, token: SecretToken) -> ApplicationResult<GitHubAccountInfo> {
        // Never store a token that GitHub does not accept.
        let account = self.inner.api.account(&token).await?;

        let inner = Arc::clone(&self.inner);
        let login = account.login.clone();
        blocking(move || -> ApplicationResult<()> {
            inner.credentials.save(CREDENTIAL_ACCOUNT, &token)?;
            if let Err(error) = inner.preferences.set_preference(LOGIN_PREFERENCE, &login) {
                // Do not leave a token behind that the app does not know about.
                let _ = inner.credentials.delete(CREDENTIAL_ACCOUNT);
                return Err(error.into());
            }
            Ok(())
        })
        .await??;
        Ok(account)
    }
}

/// Sleeps for `total` in short slices so cancellation is noticed promptly,
/// failing early if the sign-in code expires meanwhile.
async fn wait(total: Duration, cancel: &CancelToken, deadline: Instant) -> ApplicationResult<()> {
    let end = Instant::now() + total;
    loop {
        if cancel.is_cancelled() {
            return Err(ApplicationError::Cancelled);
        }
        let now = Instant::now();
        if now >= deadline {
            return Err(GitHubError::CodeExpired.into());
        }
        if now >= end {
            return Ok(());
        }
        tokio::time::sleep(WAIT_SLICE.min(end - now)).await;
    }
}
