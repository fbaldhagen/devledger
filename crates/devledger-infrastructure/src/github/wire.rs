//! Shapes of GitHub's JSON responses (private to the adapter).

use devledger_application::ports::RemoteRepositoryInfo;
use devledger_domain::common::Timestamp;
use devledger_domain::repositories::{OwnerKind, RepositoryName, Visibility};
use serde::Deserialize;

#[derive(Debug, Deserialize)]
pub(super) struct DeviceCodeBody {
    pub device_code: Option<String>,
    pub user_code: Option<String>,
    pub verification_uri: Option<String>,
    pub expires_in: Option<u64>,
    pub interval: Option<u64>,
    pub error: Option<String>,
}

#[derive(Debug, Deserialize)]
pub(super) struct TokenBody {
    pub access_token: Option<String>,
    pub error: Option<String>,
    pub interval: Option<u64>,
}

#[derive(Debug, Deserialize)]
pub(super) struct UserBody {
    pub login: String,
    pub id: u64,
}

// ------------------------------------------------------------ repositories

/// One entry of `GET /user/repos`. Only what DevLedger shows is read; unknown
/// fields are ignored so GitHub can add more without breaking anything.
#[derive(Debug, Deserialize)]
pub(super) struct RepoBody {
    pub id: u64,
    pub name: String,
    pub owner: OwnerBody,
    pub description: Option<String>,
    pub private: Option<bool>,
    pub visibility: Option<String>,
    pub fork: Option<bool>,
    pub archived: Option<bool>,
    pub html_url: Option<String>,
    pub default_branch: Option<String>,
    pub language: Option<String>,
    pub pushed_at: Option<String>,
}

#[derive(Debug, Deserialize)]
pub(super) struct OwnerBody {
    pub login: String,
    pub id: u64,
    #[serde(rename = "type")]
    pub kind: Option<String>,
}

/// GitHub's descriptions are short; this only bounds a misbehaving server.
const MAX_DESCRIPTION_CHARS: usize = 1_000;

/// Why one entry could not be turned into a [`RemoteRepositoryInfo`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Unusable;

impl RepoBody {
    /// Maps the wire shape to DevLedger's own. `web_base` is GitHub's website
    /// address; a repository link elsewhere is dropped rather than trusted.
    pub(super) fn into_info(self, web_base: &str) -> Result<RemoteRepositoryInfo, Unusable> {
        let visibility = match (self.visibility.as_deref(), self.private) {
            (Some(text), private) => text.parse().ok().or_else(|| from_private(private)),
            (None, private) => from_private(private),
        }
        .ok_or(Unusable)?;

        let owner_login = self.owner.login.trim();
        if owner_login.is_empty() {
            return Err(Unusable);
        }
        let owner_kind = match self.owner.kind.as_deref() {
            Some("Organization") => OwnerKind::Organization,
            _ => OwnerKind::User,
        };

        let url = self
            .html_url
            .filter(|url| url.starts_with(&format!("{web_base}/")));

        Ok(RemoteRepositoryInfo {
            remote_id: self.id.to_string(),
            owner: owner_login.to_owned(),
            owner_id: self.owner.id,
            owner_kind,
            name: RepositoryName::new(&self.name).map_err(|_| Unusable)?,
            description: self
                .description
                .map(|text| text.chars().take(MAX_DESCRIPTION_CHARS).collect::<String>())
                .filter(|text| !text.trim().is_empty()),
            url,
            visibility,
            default_branch: self.default_branch.filter(|b| !b.trim().is_empty()),
            language: self.language.filter(|l| !l.trim().is_empty()),
            is_fork: self.fork.unwrap_or(false),
            is_archived: self.archived.unwrap_or(false),
            pushed_at: self
                .pushed_at
                .as_deref()
                .and_then(super::timestamp::parse_unix_millis)
                .map(Timestamp::from_unix_millis),
        })
    }
}

fn from_private(private: Option<bool>) -> Option<Visibility> {
    private.map(|private| {
        if private {
            Visibility::Private
        } else {
            Visibility::Public
        }
    })
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    const WEB: &str = "https://github.com";

    fn body(value: serde_json::Value) -> RepoBody {
        serde_json::from_value(value).unwrap()
    }

    fn full() -> serde_json::Value {
        json!({
            "id": 1_296_269,
            "name": "Hello-World",
            "full_name": "octocat/Hello-World",
            "owner": {"login": "octocat", "id": 1, "type": "User", "site_admin": false},
            "private": false,
            "visibility": "public",
            "description": "My first repository",
            "fork": false,
            "archived": false,
            "html_url": "https://github.com/octocat/Hello-World",
            "default_branch": "main",
            "language": "Rust",
            "pushed_at": "2024-02-29T12:00:00Z",
            "something_new": {"nested": [1, 2, 3]}
        })
    }

    #[test]
    fn a_full_entry_maps_every_field_and_ignores_unknown_ones() {
        let info = body(full()).into_info(WEB).unwrap();
        assert_eq!(info.remote_id, "1296269");
        assert_eq!((info.owner.as_str(), info.owner_id), ("octocat", 1));
        assert_eq!(info.owner_kind, OwnerKind::User);
        assert_eq!(info.name.as_str(), "Hello-World");
        assert_eq!(info.description.as_deref(), Some("My first repository"));
        assert_eq!(
            info.url.as_deref(),
            Some("https://github.com/octocat/Hello-World")
        );
        assert_eq!(info.visibility, Visibility::Public);
        assert_eq!(info.default_branch.as_deref(), Some("main"));
        assert_eq!(info.language.as_deref(), Some("Rust"));
        assert!(!info.is_fork && !info.is_archived);
        assert_eq!(
            info.pushed_at,
            Some(Timestamp::from_unix_millis(1_709_208_000_000))
        );
    }

    #[test]
    fn null_and_missing_optional_fields_are_fine() {
        let info = body(json!({
            "id": 2, "name": ".github",
            "owner": {"login": "acme", "id": 9, "type": "Organization"},
            "private": true,
            "description": null, "language": null, "pushed_at": null,
            "default_branch": null
        }))
        .into_info(WEB)
        .unwrap();
        assert_eq!(info.name.as_str(), ".github");
        assert_eq!(info.owner_kind, OwnerKind::Organization);
        assert_eq!(info.visibility, Visibility::Private);
        assert!(info.description.is_none() && info.language.is_none());
        assert!(info.pushed_at.is_none() && info.default_branch.is_none());
    }

    #[test]
    fn visibility_falls_back_to_the_private_flag_and_internal_is_kept() {
        let mut v = full();
        v["visibility"] = json!("internal");
        assert_eq!(
            body(v).into_info(WEB).unwrap().visibility,
            Visibility::Internal
        );

        let mut v = full();
        v["visibility"] = json!("a-future-kind");
        v["private"] = json!(true);
        assert_eq!(
            body(v).into_info(WEB).unwrap().visibility,
            Visibility::Private
        );
    }

    #[test]
    fn visibility_is_never_guessed() {
        let mut v = full();
        v.as_object_mut().unwrap().remove("visibility");
        v.as_object_mut().unwrap().remove("private");
        assert_eq!(body(v).into_info(WEB), Err(Unusable));
    }

    #[test]
    fn links_off_github_are_dropped_but_the_repository_is_kept() {
        for url in [
            "https://evil.example/octocat/Hello-World",
            "https://github.com.evil.example/x/y",
            "javascript:alert(1)",
        ] {
            let mut v = full();
            v["html_url"] = json!(url);
            assert_eq!(body(v).into_info(WEB).unwrap().url, None, "{url}");
        }
    }

    #[test]
    fn unusable_entries_are_reported_not_guessed() {
        let mut blank_name = full();
        blank_name["name"] = json!("  ");
        assert_eq!(body(blank_name).into_info(WEB), Err(Unusable));

        let mut blank_owner = full();
        blank_owner["owner"]["login"] = json!("");
        assert_eq!(body(blank_owner).into_info(WEB), Err(Unusable));

        // A missing id is not even parseable.
        let mut no_id = full();
        no_id.as_object_mut().unwrap().remove("id");
        assert!(serde_json::from_value::<RepoBody>(no_id).is_err());
    }

    #[test]
    fn overlong_descriptions_are_bounded_and_odd_timestamps_ignored() {
        let mut v = full();
        v["description"] = json!("x".repeat(5_000));
        v["pushed_at"] = json!("not a date");
        let info = body(v).into_info(WEB).unwrap();
        assert_eq!(info.description.unwrap().chars().count(), 1_000);
        assert!(info.pushed_at.is_none());
    }
}
