/// A configured Git remote. URLs never contain embedded credentials: the
/// adapter redacts them before values reach the domain.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GitRemote {
    pub name: String,
    pub fetch_url: Option<String>,
    pub push_url: Option<String>,
}

/// Picks the remote that identifies a repository: `origin` when present,
/// otherwise the only remote. With several non-origin remotes there is no
/// honest answer, so none is chosen.
#[must_use]
pub fn choose_primary_remote(remotes: &[GitRemote]) -> Option<&GitRemote> {
    remotes
        .iter()
        .find(|r| r.name == "origin")
        .or(match remotes {
            [only] => Some(only),
            _ => None,
        })
}

/// Removes `user:password@` / `token@` from `scheme://` URLs.
///
/// scp-like addresses (`git@host:path`) are left alone: the user part there
/// is a login name, not a secret.
#[must_use]
pub fn redact_url_credentials(url: &str) -> String {
    let Some((scheme, rest)) = url.split_once("://") else {
        return url.to_owned();
    };
    let (authority, path) = match rest.find('/') {
        Some(index) => rest.split_at(index),
        None => (rest, ""),
    };
    match authority.rsplit_once('@') {
        // ssh://git@host is a login name; only strip when a secret may be present.
        Some((userinfo, host)) if scheme != "ssh" || userinfo.contains(':') => {
            format!("{scheme}://{host}{path}")
        }
        _ => url.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn remote(name: &str) -> GitRemote {
        GitRemote {
            name: name.to_owned(),
            fetch_url: None,
            push_url: None,
        }
    }

    #[test]
    fn prefers_origin_then_a_sole_remote() {
        let both = [remote("fork"), remote("origin")];
        assert_eq!(
            choose_primary_remote(&both).map(|r| r.name.as_str()),
            Some("origin")
        );
        let sole = [remote("upstream")];
        assert_eq!(
            choose_primary_remote(&sole).map(|r| r.name.as_str()),
            Some("upstream")
        );
    }

    #[test]
    fn refuses_to_guess_between_several_non_origin_remotes() {
        assert!(choose_primary_remote(&[remote("a"), remote("b")]).is_none());
        assert!(choose_primary_remote(&[]).is_none());
    }

    #[test]
    fn redacts_embedded_credentials() {
        assert_eq!(
            redact_url_credentials("https://user:s3cret@github.com/o/r.git"),
            "https://github.com/o/r.git"
        );
        assert_eq!(
            redact_url_credentials("https://ghp_token@github.com/o/r"),
            "https://github.com/o/r"
        );
    }

    #[test]
    fn leaves_credential_free_urls_alone() {
        for url in [
            "https://github.com/o/r.git",
            "git@github.com:o/r.git",
            "ssh://git@github.com/o/r.git",
            "/srv/git/local.git",
        ] {
            assert_eq!(redact_url_credentials(url), url);
        }
    }
}
