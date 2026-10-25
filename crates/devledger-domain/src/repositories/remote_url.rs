/// An `owner/name` pair on GitHub, extracted from a Git remote URL.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GitHubRef {
    pub owner: String,
    pub name: String,
}

const HOSTS: [&str; 2] = ["github.com", "www.github.com"];
const SCHEMES: [&str; 4] = ["https", "http", "ssh", "git"];

impl GitHubRef {
    /// Recognises HTTPS, SSH, `git://` and scp-like (`git@github.com:o/r`)
    /// remote URLs for github.com. Returns `None` for anything else, for
    /// paths that are not exactly `owner/name`, and for unsafe characters.
    #[must_use]
    pub fn parse_remote(url: &str) -> Option<Self> {
        let url = url.trim();
        let path = if let Some((scheme, rest)) = url.split_once("://") {
            if !SCHEMES.iter().any(|s| s.eq_ignore_ascii_case(scheme)) {
                return None;
            }
            let (authority, path) = rest.split_once('/')?;
            host_matches(authority).then_some(path)?
        } else {
            let (authority, path) = url.split_once(':')?;
            host_matches(authority).then_some(path)?
        };

        let path = path.trim_matches('/');
        let path = path.strip_suffix(".git").unwrap_or(path);
        let (owner, name) = path.split_once('/')?;
        (valid_segment(owner) && valid_segment(name)).then(|| Self {
            owner: owner.to_owned(),
            name: name.to_owned(),
        })
    }

    /// Canonical credential-free HTTPS URL.
    #[must_use]
    pub fn canonical_url(&self) -> String {
        format!("https://github.com/{}/{}", self.owner, self.name)
    }
}

/// `authority` is `[user[:password]@]host[:port]`.
fn host_matches(authority: &str) -> bool {
    let host_and_port = authority
        .rsplit_once('@')
        .map_or(authority, |(_, host)| host);
    let host = host_and_port.split(':').next().unwrap_or_default();
    HOSTS.iter().any(|h| h.eq_ignore_ascii_case(host))
}

fn valid_segment(segment: &str) -> bool {
    !segment.is_empty()
        && !segment.starts_with('.')
        && segment
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(url: &str) -> Option<(String, String)> {
        GitHubRef::parse_remote(url).map(|r| (r.owner, r.name))
    }

    fn pair(owner: &str, name: &str) -> (String, String) {
        (owner.to_owned(), name.to_owned())
    }

    #[test]
    fn recognises_common_remote_formats() {
        for url in [
            "https://github.com/octo/app",
            "https://github.com/octo/app.git",
            "https://github.com/octo/app/",
            "https://user:token@github.com/octo/app.git",
            "http://www.github.com/octo/app",
            "git@github.com:octo/app.git",
            "ssh://git@github.com/octo/app.git",
            "ssh://git@github.com:22/octo/app.git",
            "git://github.com/octo/app.git",
            "HTTPS://GITHUB.COM/octo/app",
        ] {
            assert_eq!(parse(url), Some(pair("octo", "app")), "{url}");
        }
    }

    #[test]
    fn keeps_dots_and_dashes_in_names() {
        assert_eq!(
            parse("https://github.com/o/my.repo-v2.git"),
            Some(pair("o", "my.repo-v2"))
        );
    }

    #[test]
    fn rejects_other_hosts_and_shapes() {
        for url in [
            "https://gitlab.com/o/r.git",
            "https://github.com.evil.example/o/r",
            "https://evil.example/github.com/o/r",
            "https://github.com/o",
            "https://github.com/o/r/tree/main",
            "https://github.com//r",
            "ftp://github.com/o/r",
            "/srv/git/repo.git",
            "",
        ] {
            assert_eq!(parse(url), None, "{url}");
        }
    }

    #[test]
    fn rejects_unsafe_characters() {
        assert_eq!(parse("https://github.com/o/r%20x"), None);
        assert_eq!(parse("https://github.com/o/../x"), None);
        assert_eq!(parse("https://github.com/o/r name"), None);
    }

    #[test]
    fn canonical_url_has_no_credentials() {
        let r = GitHubRef::parse_remote("https://u:p@github.com/o/r.git").unwrap();
        assert_eq!(r.canonical_url(), "https://github.com/o/r");
    }
}
