/// Where GitHub's web sign-in and REST API live.
///
/// Credentials only ever travel over HTTPS. Plain HTTP is accepted solely for
/// a loopback address, which is what tests use.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GitHubEndpoints {
    web: String,
    api: String,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum EndpointError {
    #[error("`{0}` must use https (plain http is only allowed for localhost)")]
    Insecure(String),
}

impl GitHubEndpoints {
    #[must_use]
    pub fn production() -> Self {
        Self {
            web: "https://github.com".to_owned(),
            api: "https://api.github.com".to_owned(),
        }
    }

    /// Custom endpoints (tests, and later GitHub Enterprise Server).
    pub fn custom(web: &str, api: &str) -> Result<Self, EndpointError> {
        Ok(Self {
            web: validate(web)?,
            api: validate(api)?,
        })
    }

    #[must_use]
    pub fn web(&self) -> &str {
        &self.web
    }

    #[must_use]
    pub fn api(&self) -> &str {
        &self.api
    }
}

fn validate(base: &str) -> Result<String, EndpointError> {
    let base = base.trim().trim_end_matches('/');
    let loopback = ["http://127.0.0.1", "http://localhost", "http://[::1]"]
        .iter()
        .any(|prefix| {
            base.strip_prefix(prefix)
                .is_some_and(|rest| rest.is_empty() || rest.starts_with(':'))
        });
    if base.starts_with("https://") && base.len() > "https://".len() || loopback {
        Ok(base.to_owned())
    } else {
        Err(EndpointError::Insecure(base.to_owned()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn production_endpoints_are_https() {
        let e = GitHubEndpoints::production();
        assert_eq!(
            (e.web(), e.api()),
            ("https://github.com", "https://api.github.com")
        );
    }

    #[test]
    fn https_and_loopback_are_accepted_and_slashes_trimmed() {
        let e = GitHubEndpoints::custom("https://ghe.example/", "http://127.0.0.1:8080/").unwrap();
        assert_eq!(
            (e.web(), e.api()),
            ("https://ghe.example", "http://127.0.0.1:8080")
        );
        assert!(GitHubEndpoints::custom("http://localhost:9", "http://[::1]:9").is_ok());
    }

    #[test]
    fn plain_http_elsewhere_and_lookalikes_are_refused() {
        for bad in [
            "http://github.com",
            "http://example.com",
            "http://127.0.0.1.evil.example",
            "http://localhost.evil.example",
            "ftp://github.com",
            "github.com",
            "https://",
            "",
        ] {
            assert!(
                GitHubEndpoints::custom(bad, "https://api.github.com").is_err(),
                "{bad}"
            );
        }
    }
}
