use std::collections::HashSet;

use devledger_domain::common::Timestamp;
use devledger_domain::repositories::{OwnerKind, RepositoryName, Visibility};

use super::{BoxFuture, GitHubError, GitHubResult, SecretToken};

/// What GitHub says about one repository, in DevLedger's own terms.
///
/// This is the normalised result of the provider adapter: no wire types leak
/// through it. How the signed-in account relates to the repository is derived
/// from `owner_kind` and `owner_id` (see `RemoteRelationship`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteRepositoryInfo {
    /// GitHub's numeric repository id, as text. Stable across renames.
    pub remote_id: String,
    pub owner: String,
    pub owner_id: u64,
    pub owner_kind: OwnerKind,
    pub name: RepositoryName,
    pub description: Option<String>,
    /// The repository's web page, only when it is on GitHub's own site.
    pub url: Option<String>,
    pub visibility: Visibility,
    pub default_branch: Option<String>,
    /// Primary language as detected by GitHub.
    pub language: Option<String>,
    pub is_fork: bool,
    pub is_archived: bool,
    /// When the repository last received a push.
    pub pushed_at: Option<Timestamp>,
}

/// One page of the repository list, as read (or revalidated) in one request.
///
/// A page is also a cache entry: keep `url` and `etag`, hand them back on the
/// next listing, and GitHub can answer "unchanged" without resending (and
/// without costing rate limit).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListingPage {
    /// The exact address of this page. It is the cache key.
    pub url: String,
    /// The validator GitHub sent for this page, when it sent one.
    pub etag: Option<String>,
    /// The address of the following page, when there is one.
    pub next: Option<String>,
    pub repositories: Vec<RemoteRepositoryInfo>,
    /// Entries GitHub sent that DevLedger could not understand and left out.
    pub skipped: usize,
    /// `true` when GitHub confirmed the cached page was still current in
    /// this very request, rather than sending it again.
    pub revalidated: bool,
}

/// How far a listing got.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ListingStatus {
    /// Every page was read. Only a complete listing says which repositories
    /// are *no longer* accessible.
    Complete,
    /// Reading stopped early because of `error`. The pages before it are
    /// valid; nothing is known about the rest.
    Partial { error: GitHubError },
    /// The page limit was reached while more pages remained.
    Truncated,
}

/// GitHub's rate-limit position at the end of the last response.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RateLimit {
    pub remaining: u64,
    pub resets_at: Option<Timestamp>,
}

/// The outcome of listing the repositories an account can access.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepositoryListing {
    /// Pages that were read, in order.
    pub pages: Vec<ListingPage>,
    pub status: ListingStatus,
    pub rate_limit: Option<RateLimit>,
}

impl RepositoryListing {
    #[must_use]
    pub fn is_complete(&self) -> bool {
        self.status == ListingStatus::Complete
    }

    /// Every repository read, in order, each repository once. Pages can
    /// overlap when repositories change while a listing is in progress; the
    /// first occurrence wins.
    #[must_use]
    pub fn repositories(&self) -> Vec<&RemoteRepositoryInfo> {
        let mut seen = HashSet::new();
        self.pages
            .iter()
            .flat_map(|page| &page.repositories)
            .filter(|repository| seen.insert(repository.remote_id.as_str()))
            .collect()
    }

    /// How many entries were left out because they could not be understood.
    #[must_use]
    pub fn skipped(&self) -> usize {
        self.pages.iter().map(|page| page.skipped).sum()
    }
}

/// The parts of GitHub's REST API used to inventory repositories.
///
/// Implementations must never log tokens, must send the token only to
/// GitHub's own API address, and must stop politely (rather than retry in a
/// loop) when GitHub limits requests.
pub trait GitHubApi: Send + Sync {
    /// Lists the repositories `token` can access.
    ///
    /// `previous` holds pages from an earlier listing; pages whose address
    /// matches are revalidated instead of downloaded again.
    ///
    /// Fails only when not even the first page could be read. Trouble on a
    /// later page produces a [`ListingStatus::Partial`] listing instead, so
    /// that what was read is not thrown away. Dropping the future cancels the
    /// listing.
    fn list_repositories<'a>(
        &'a self,
        token: &'a SecretToken,
        previous: &'a [ListingPage],
    ) -> BoxFuture<'a, GitHubResult<RepositoryListing>>;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn info(id: &str, name: &str) -> RemoteRepositoryInfo {
        RemoteRepositoryInfo {
            remote_id: id.to_owned(),
            owner: "octo".to_owned(),
            owner_id: 1,
            owner_kind: OwnerKind::User,
            name: RepositoryName::new(name).unwrap(),
            description: None,
            url: None,
            visibility: Visibility::Public,
            default_branch: None,
            language: None,
            is_fork: false,
            is_archived: false,
            pushed_at: None,
        }
    }

    fn page(url: &str, repositories: Vec<RemoteRepositoryInfo>, skipped: usize) -> ListingPage {
        ListingPage {
            url: url.to_owned(),
            etag: None,
            next: None,
            repositories,
            skipped,
            revalidated: false,
        }
    }

    #[test]
    fn repositories_are_flattened_in_order_and_deduplicated_by_id() {
        let listing = RepositoryListing {
            pages: vec![
                page("p1", vec![info("1", "a"), info("2", "b")], 0),
                page("p2", vec![info("2", "b-moved"), info("3", "c")], 0),
            ],
            status: ListingStatus::Complete,
            rate_limit: None,
        };
        let names: Vec<_> = listing
            .repositories()
            .iter()
            .map(|r| r.name.as_str())
            .collect();
        assert_eq!(names, ["a", "b", "c"]);
    }

    #[test]
    fn only_a_complete_listing_is_complete_and_skips_are_summed() {
        let mut listing = RepositoryListing {
            pages: vec![page("p1", vec![], 2), page("p2", vec![], 3)],
            status: ListingStatus::Truncated,
            rate_limit: None,
        };
        assert!(!listing.is_complete());
        assert_eq!(listing.skipped(), 5);

        listing.status = ListingStatus::Partial {
            error: GitHubError::Network,
        };
        assert!(!listing.is_complete());
        listing.status = ListingStatus::Complete;
        assert!(listing.is_complete());
    }
}
