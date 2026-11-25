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
/// Non-secret: GitHub's numeric id of the signed-in account. Unlike the login
/// it survives renames, and it is how "owned by me" is told from "shared".
const ACCOUNT_ID_PREFERENCE: &str = "github.account_id";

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

/// A signed-in GitHub account, with the token to act as it. Never logged: the
/// token's own `Debug` is redacted.
#[derive(Debug, Clone)]
pub struct GitHubSession {
    pub token: SecretToken,
    pub account_id: u64,
    pub login: String,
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

    /// The signed-in account and its token, or `None` when signed out.
    ///
    /// The account's numeric id is remembered at sign-in; for a sign-in made
    /// before that was recorded it is asked of GitHub once and remembered.
    pub async fn session(&self) -> ApplicationResult<Option<GitHubSession>> {
        let inner = Arc::clone(&self.inner);
        let stored = blocking(move || -> ApplicationResult<_> {
            let login = inner
                .preferences
                .get_preference(LOGIN_PREFERENCE)?
                .filter(|login| !login.is_empty());
            let token = inner.credentials.load(CREDENTIAL_ACCOUNT)?;
            let id = inner
                .preferences
                .get_preference(ACCOUNT_ID_PREFERENCE)?
                .and_then(|id| id.parse::<u64>().ok());
            Ok((login, token, id))
        })
        .await??;

        let (Some(login), Some(token)) = (stored.0, stored.1) else {
            return Ok(None);
        };
        let account_id = if let Some(id) = stored.2 {
            id
        } else {
            let account = self.inner.api.account(&token).await?;
            let inner = Arc::clone(&self.inner);
            let id = account.id;
            blocking(move || {
                inner
                    .preferences
                    .set_preference(ACCOUNT_ID_PREFERENCE, &id.to_string())
            })
            .await??;
            id
        };
        Ok(Some(GitHubSession {
            token,
            account_id,
            login,
        }))
    }

    /// The saved token, if signed in. Blocking only on the keyring; never
    /// contacts GitHub, so it works offline (a fetch of a public or SSH
    /// remote must not depend on the network being up for sign-in).
    pub async fn token(&self) -> ApplicationResult<Option<SecretToken>> {
        let inner = Arc::clone(&self.inner);
        blocking(move || -> ApplicationResult<_> {
            let signed_in = inner
                .preferences
                .get_preference(LOGIN_PREFERENCE)?
                .is_some_and(|login| !login.is_empty());
            if !signed_in {
                return Ok(None);
            }
            Ok(inner.credentials.load(CREDENTIAL_ACCOUNT)?)
        })
        .await?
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
        self.inner
            .preferences
            .set_preference(ACCOUNT_ID_PREFERENCE, "")?;
        Ok(())
    }

    /// Verifies `token` with GitHub, then stores it and the account name.
    async fn complete(&self, token: SecretToken) -> ApplicationResult<GitHubAccountInfo> {
        // Never store a token that GitHub does not accept.
        let account = self.inner.api.account(&token).await?;

        let inner = Arc::clone(&self.inner);
        let login = account.login.clone();
        let account_id = account.id.to_string();
        blocking(move || -> ApplicationResult<()> {
            inner.credentials.save(CREDENTIAL_ACCOUNT, &token)?;
            let remembered = inner
                .preferences
                .set_preference(ACCOUNT_ID_PREFERENCE, &account_id)
                .and_then(|()| inner.preferences.set_preference(LOGIN_PREFERENCE, &login));
            if let Err(error) = remembered {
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
