//! Fetching: the one operation that adds to a repository (see [`GitFetch`]).

use std::path::Path;

use devledger_application::ports::{BoxFuture, GitError, GitFetch, GitResult, SecretToken};

use super::askpass::origin_of;
use super::cli::GitCli;
use super::runner::FetchSecret;

/// Repository-local settings that make Git run a program (or pull in more
/// settings that could). A repository that has any is not fetched: a cloned
/// repository's own configuration is untrusted input.
const PROGRAM_SETTINGS: &str = r"^(core\.(sshcommand|gitproxy|askpass)|credential\.(.*\.)?helper|remote\..+\.(uploadpack|vcs)|include\.path|includeif\..+\.path)$";

impl GitCli {
    /// Fails when the repository's own configuration names a program Git
    /// would run during a fetch.
    async fn refuse_program_settings(&self, root: &Path) -> GitResult<()> {
        // Exit code 1 means no setting matched, which is what we want.
        let output = self
            .runner
            .run(
                Some(root),
                &["config", "--local", "-z", "--get-regexp", PROGRAM_SETTINGS],
                &[1],
            )
            .await?;
        if output.is_empty() {
            Ok(())
        } else {
            Err(GitError::UnsafeConfiguration)
        }
    }

    /// The address `remote` really fetches from, with `url.*.insteadOf`
    /// rewriting applied (so a rewrite cannot hide where the token goes).
    async fn fetch_url(&self, root: &Path, remote: &str) -> GitResult<String> {
        let output = self
            .runner
            .run(Some(root), &["remote", "get-url", "--", remote], &[])
            .await?;
        Ok(String::from_utf8_lossy(&output).trim().to_owned())
    }

    async fn fetch_remote(
        &self,
        root: &Path,
        remote: &str,
        token: Option<&SecretToken>,
    ) -> GitResult<()> {
        if remote.is_empty()
            || remote.starts_with('-')
            || remote.chars().any(|c| c.is_control() || c.is_whitespace())
        {
            return Err(GitError::InvalidRequest);
        }
        // The name must be one the repository really has: it is repository
        // data, never trusted on its own.
        if !self
            .read_remotes(root)
            .await?
            .iter()
            .any(|known| known.name == remote)
        {
            return Err(GitError::NoRemote);
        }
        self.refuse_program_settings(root).await?;

        // The token is offered only to GitHub's own website address.
        let secret = match (token, self.fetch.github_origin.as_deref()) {
            (Some(token), Some(allowed)) => {
                let url = self.fetch_url(root, remote).await?;
                let program = self
                    .fetch
                    .askpass_program
                    .clone()
                    .or_else(|| std::env::current_exe().ok());
                match (origin_of(&url), origin_of(allowed), program) {
                    (Some(actual), Some(allowed), Some(program)) if actual == allowed => {
                        Some((token, program, allowed))
                    }
                    _ => None,
                }
            }
            _ => None,
        };
        let secret = secret.as_ref().map(|(token, program, origin)| FetchSecret {
            token,
            askpass_program: program,
            origin,
        });

        self.runner
            .run_fetch(root, remote, secret.as_ref(), self.fetch.timeout)
            .await
    }
}

impl GitFetch for GitCli {
    fn fetch<'a>(
        &'a self,
        root: &'a Path,
        remote: &'a str,
        token: Option<&'a SecretToken>,
    ) -> BoxFuture<'a, GitResult<()>> {
        Box::pin(self.fetch_remote(root, remote, token))
    }
}
