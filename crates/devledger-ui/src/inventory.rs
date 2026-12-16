//! What the repository inventory shows and how it is filtered (pure logic).
//!
//! Nothing here touches GTK. Times are formatted by a function the caller
//! passes in, always as absolute times: "2 minutes ago" goes stale on screen.

use std::fmt::Write as _;

use devledger_application::ports::{RemoteSyncState, SyncFailure, SyncOutcome};
use devledger_application::remote::RefreshReport;
use devledger_domain::common::Timestamp;
use devledger_domain::repositories::{RemoteRelationship, Repository, Visibility};

/// "1 repository", "12 repositories".
fn repositories(n: u32) -> String {
    if n == 1 {
        "1 repository".to_owned()
    } else {
        format!("{n} repositories")
    }
}

/// A repository and whether this computer has a checkout of it.
#[derive(Debug, Clone)]
pub struct InventoryEntry {
    pub repository: Repository,
    pub has_checkout: bool,
}

/// Which repositories to list by where they live.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Scope {
    #[default]
    All,
    /// Repositories with at least one local checkout.
    WithCheckout,
    /// Known to GitHub but not checked out here.
    RemoteOnly,
    /// The ones the person pinned.
    Pinned,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Sort {
    #[default]
    Name,
    /// Most recently pushed first; repositories never pushed to come last.
    RecentPush,
}

/// What the person asked to see. A repository whose provider facts are not
/// known (never synchronised) cannot satisfy an owner, visibility or language
/// filter, rather than being guessed at.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Filter {
    pub scope: Scope,
    pub relationship: Option<RemoteRelationship>,
    pub visibility: Option<Visibility>,
    pub language: Option<String>,
}

impl Filter {
    #[must_use]
    pub fn matches(&self, entry: &InventoryEntry, account_id: Option<u64>) -> bool {
        let remote = entry.repository.remote.as_ref();
        let scope = match self.scope {
            Scope::All => true,
            Scope::WithCheckout => entry.has_checkout,
            Scope::RemoteOnly => remote.is_some() && !entry.has_checkout,
            Scope::Pinned => entry.repository.is_pinned(),
        };
        let relationship = self
            .relationship
            .is_none_or(|wanted| remote.and_then(|r| r.relationship(account_id)) == Some(wanted));
        let visibility = self
            .visibility
            .is_none_or(|wanted| remote.and_then(|r| r.visibility) == Some(wanted));
        let language = self.language.as_deref().is_none_or(|wanted| {
            remote
                .and_then(|r| r.details.as_ref())
                .and_then(|d| d.language.as_deref())
                == Some(wanted)
        });
        scope && relationship && visibility && language
    }
}

/// The entries that pass `filter`, pinned ones first, each group in `sort`
/// order.
#[must_use]
pub fn apply(
    entries: &[InventoryEntry],
    filter: &Filter,
    sort: Sort,
    account_id: Option<u64>,
) -> Vec<InventoryEntry> {
    let mut shown: Vec<InventoryEntry> = entries
        .iter()
        .filter(|entry| filter.matches(entry, account_id))
        .cloned()
        .collect();
    let pushed = |entry: &InventoryEntry| {
        entry
            .repository
            .remote
            .as_ref()
            .and_then(|r| r.details.as_ref())
            .and_then(|d| d.pushed_at)
    };
    shown.sort_by(|a, b| {
        // `false` orders before `true`, so the pinned (compared the other way
        // round) come first, whatever the sort.
        let by_pin = b.repository.is_pinned().cmp(&a.repository.is_pinned());
        let by_name = || {
            a.repository
                .name
                .as_str()
                .to_lowercase()
                .cmp(&b.repository.name.as_str().to_lowercase())
        };
        by_pin.then_with(|| match sort {
            Sort::Name => by_name(),
            // `Option` orders `None` first; reversed, never-pushed goes last.
            Sort::RecentPush => pushed(b).cmp(&pushed(a)).then_with(by_name),
        })
    });
    shown
}

/// Every language present, for the filter menu, without repeats.
#[must_use]
pub fn languages(entries: &[InventoryEntry]) -> Vec<String> {
    let mut found: Vec<String> = entries
        .iter()
        .filter_map(|entry| {
            entry
                .repository
                .remote
                .as_ref()?
                .details
                .as_ref()?
                .language
                .clone()
        })
        .collect();
    found.sort_by_key(|language| language.to_lowercase());
    found.dedup();
    found
}

/// Whether GitHub still lists a repository, as of the last complete refresh.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Seen {
    /// No refresh has confirmed it (a local-only record, or never synced).
    Unconfirmed,
    Listed,
    /// Confirmed once, but absent from the most recent *complete* refresh:
    /// deleted, renamed away, or access was lost. Never concluded from a
    /// partial refresh.
    NotListed,
}

#[must_use]
pub fn seen(repository: &Repository, state: &RemoteSyncState) -> Seen {
    let Some(confirmed) = repository.remote.as_ref().and_then(|r| r.last_synced_at) else {
        return Seen::Unconfirmed;
    };
    match state.last_complete_at {
        Some(complete) if confirmed < complete => Seen::NotListed,
        _ => Seen::Listed,
    }
}

fn relationship_label(relationship: RemoteRelationship) -> &'static str {
    match relationship {
        RemoteRelationship::Owned => "Yours",
        RemoteRelationship::Organization => "Organization",
        RemoteRelationship::Other => "Shared with you",
    }
}

fn visibility_label(visibility: Visibility) -> &'static str {
    match visibility {
        Visibility::Public => "Public",
        Visibility::Private => "Private",
        Visibility::Internal => "Internal",
    }
}

/// The first line of a list row: the name, with a star in front of a pinned
/// repository.
#[must_use]
pub fn row_title(repository: &Repository) -> String {
    if repository.is_pinned() {
        format!("★ {}", repository.name)
    } else {
        repository.name.to_string()
    }
}

/// What the pin button in the detail pane offers to do.
#[must_use]
pub fn pin_button_label(repository: &Repository) -> &'static str {
    if repository.is_pinned() {
        "Unpin"
    } else {
        "Pin"
    }
}

/// The second line of a list row.
#[must_use]
pub fn row_subtitle(
    entry: &InventoryEntry,
    account_id: Option<u64>,
    state: &RemoteSyncState,
) -> String {
    let repository = &entry.repository;
    let Some(remote) = &repository.remote else {
        return "Local only".to_owned();
    };
    let mut parts = vec![format!("GitHub · {}", remote.owner)];
    if let Some(visibility) = remote.visibility {
        parts.push(visibility_label(visibility).to_owned());
    }
    if let Some(details) = &remote.details {
        if let Some(language) = &details.language {
            parts.push(language.clone());
        }
        if details.is_archived {
            parts.push("Archived".to_owned());
        }
        if details.is_fork {
            parts.push("Fork".to_owned());
        }
    }
    if let Some(relationship) = remote.relationship(account_id) {
        if relationship != RemoteRelationship::Owned {
            parts.push(relationship_label(relationship).to_owned());
        }
    }
    parts.push(
        if entry.has_checkout {
            "Checked out here"
        } else {
            "Remote only"
        }
        .to_owned(),
    );
    if seen(repository, state) == Seen::NotListed {
        parts.push("Not in the last refresh".to_owned());
    }
    parts.join(" · ")
}

/// Plain-text facts for the detail pane.
#[must_use]
pub fn detail_lines(
    repository: &Repository,
    account_id: Option<u64>,
    state: &RemoteSyncState,
    time: &dyn Fn(Timestamp) -> String,
) -> Vec<String> {
    let Some(remote) = &repository.remote else {
        return vec!["Local only. Not linked to a remote repository.".to_owned()];
    };
    let mut lines = vec!["Provider: GitHub".to_owned()];
    let relationship = remote
        .relationship(account_id)
        .map(|relationship| format!(" ({})", relationship_label(relationship).to_lowercase()))
        .unwrap_or_default();
    lines.push(format!("Owner: {}{relationship}", remote.owner));
    if let Some(url) = &remote.url {
        lines.push(format!("URL: {url}"));
    }
    if let Some(visibility) = remote.visibility {
        lines.push(format!("Visibility: {}", visibility_label(visibility)));
    }
    if let Some(branch) = &remote.default_branch {
        lines.push(format!("Default branch: {branch}"));
    }
    if let Some(details) = &remote.details {
        if let Some(language) = &details.language {
            lines.push(format!("Language: {language}"));
        }
        if details.is_fork {
            lines.push("This is a fork.".to_owned());
        }
        if details.is_archived {
            lines.push("Archived on GitHub (read-only).".to_owned());
        }
        if let Some(pushed) = details.pushed_at {
            lines.push(format!("Last push to GitHub: {}", time(pushed)));
        }
    }
    match (seen(repository, state), remote.last_synced_at) {
        (Seen::Listed, Some(at)) => lines.push(format!("Last confirmed by GitHub: {}", time(at))),
        (Seen::NotListed, Some(at)) => lines.push(format!(
            "Last confirmed by GitHub: {}. It was not in the most recent complete refresh: \
             it may have been deleted, renamed or made inaccessible.",
            time(at)
        )),
        _ => lines.push(
            "Not yet confirmed by GitHub. Refresh in the Repositories list to check.".to_owned(),
        ),
    }
    lines
}

/// What to say when a repository has no local checkout, so no comparison of
/// local and remote state is possible.
pub const REMOTE_ONLY_NOTE: &str = "No local checkout. DevLedger shows what GitHub reports about this repository, \
     but cannot compare it with any local work until you add a checkout.";

/// The line above the list about how current the GitHub data is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SyncLine {
    pub text: String,
    /// Draw attention: the data is incomplete or an attempt failed.
    pub warn: bool,
}

#[must_use]
pub fn sync_line(
    state: &RemoteSyncState,
    signed_in: bool,
    time: &dyn Fn(Timestamp) -> String,
    now: Timestamp,
) -> SyncLine {
    let reason = |failure: Option<SyncFailure>| {
        failure.map_or_else(String::new, |failure| format!(" ({failure})"))
    };
    let (mut text, mut warn) = match (state.outcome, state.last_success_at) {
        (SyncOutcome::Never, _) | (_, None) if state.last_attempt_at.is_none() => (
            if signed_in {
                "GitHub repositories have not been refreshed yet.".to_owned()
            } else {
                "Sign in to GitHub in Settings to list your remote repositories.".to_owned()
            },
            false,
        ),
        (SyncOutcome::Complete, Some(at)) => (format!("Last refreshed {}.", time(at)), false),
        (SyncOutcome::Partial, Some(at)) => (
            format!(
                "Last refreshed {} · ⚠ incomplete{}. Repositories already known are kept.",
                time(at),
                reason(state.failure)
            ),
            true,
        ),
        (SyncOutcome::Truncated, Some(at)) => (
            format!(
                "Last refreshed {} · ⚠ only the first {} were read.",
                time(at),
                repositories(state.repositories_seen)
            ),
            true,
        ),
        (_, Some(at)) => (
            format!(
                "Last refresh attempt failed{}. Showing GitHub data from {}.",
                reason(state.failure),
                time(at)
            ),
            true,
        ),
        (_, None) => (
            format!(
                "Last refresh attempt failed{}. Nothing has been read from GitHub yet.",
                reason(state.failure)
            ),
            true,
        ),
    };
    if let Some(until) = state
        .retry_not_before
        .filter(|_| state.wait_remaining(now).is_some())
    {
        let _ = write!(text, " GitHub asked to wait until {}.", time(until));
        warn = true;
    }
    if !signed_in && state.last_attempt_at.is_some() {
        text.push_str(" Signed out: sign in again in Settings to refresh.");
    }
    SyncLine { text, warn }
}

/// One-line result of a refresh, for the banner.
#[must_use]
pub fn refresh_summary(report: &RefreshReport) -> String {
    let mut text = format!(
        "GitHub: {} listed, {} new, {} changed.",
        repositories(u32::try_from(report.repositories_seen).unwrap_or(u32::MAX)),
        report.added,
        report.changed
    );
    match report.outcome {
        SyncOutcome::Partial => {
            let why = report
                .failure
                .map_or_else(String::new, |failure| format!(" ({failure})"));
            let _ = write!(
                text,
                " The refresh stopped early{why}; what was read has been kept."
            );
        }
        SyncOutcome::Truncated => {
            text.push_str(" Only the first pages were read.");
        }
        _ => {}
    }
    if report.skipped > 0 {
        if report.skipped == 1 {
            text.push_str(" 1 entry could not be understood and was left out.");
        } else {
            let _ = write!(
                text,
                " {} entries could not be understood and were left out.",
                report.skipped
            );
        }
    }
    text
}

#[cfg(test)]
mod tests {
    use devledger_domain::repositories::{
        OwnerKind, Provider, RemoteDetails, RemoteRepository, RepositoryName,
    };

    use super::*;

    fn at(secs: i64) -> Timestamp {
        Timestamp::from_unix_millis(secs * 1000)
    }

    fn clock(t: Timestamp) -> String {
        format!("T{}", t.unix_millis() / 1000)
    }

    #[derive(Clone, Copy)]
    struct Spec<'a> {
        name: &'a str,
        owner_kind: OwnerKind,
        owner_id: u64,
        visibility: Visibility,
        language: Option<&'a str>,
        pushed: Option<i64>,
        confirmed: i64,
        checkout: bool,
    }

    fn entry(spec: Spec<'_>) -> InventoryEntry {
        let mut repository =
            Repository::new_local(RepositoryName::new(spec.name).unwrap(), "", at(1));
        repository.remote = Some(RemoteRepository {
            provider: Provider::GitHub,
            remote_id: Some(spec.name.to_owned()),
            owner: "octo".to_owned(),
            url: None,
            visibility: Some(spec.visibility),
            default_branch: None,
            last_synced_at: Some(at(spec.confirmed)),
            details: Some(RemoteDetails {
                description: None,
                language: spec.language.map(str::to_owned),
                is_fork: false,
                is_archived: false,
                pushed_at: spec.pushed.map(at),
                owner_kind: spec.owner_kind,
                owner_id: spec.owner_id,
            }),
        });
        InventoryEntry {
            repository,
            has_checkout: spec.checkout,
        }
    }

    const BASE: Spec<'static> = Spec {
        name: "base",
        owner_kind: OwnerKind::User,
        owner_id: 7,
        visibility: Visibility::Public,
        language: Some("Rust"),
        pushed: Some(100),
        confirmed: 500,
        checkout: false,
    };

    fn local_only(name: &str) -> InventoryEntry {
        InventoryEntry {
            repository: Repository::new_local(RepositoryName::new(name).unwrap(), "", at(1)),
            has_checkout: true,
        }
    }

    fn complete_at(secs: i64) -> RemoteSyncState {
        let mut state = RemoteSyncState::never(Provider::GitHub);
        state.outcome = SyncOutcome::Complete;
        state.last_success_at = Some(at(secs));
        state.last_complete_at = Some(at(secs));
        state.last_attempt_at = Some(at(secs));
        state
    }

    fn names(entries: &[InventoryEntry]) -> Vec<&str> {
        entries.iter().map(|e| e.repository.name.as_str()).collect()
    }

    // ---------------------------------------------------------- filtering

    fn pinned(mut entry: InventoryEntry, secs: i64) -> InventoryEntry {
        entry.repository.pinned_at = Some(at(secs));
        entry
    }

    fn sample() -> Vec<InventoryEntry> {
        vec![
            entry(Spec {
                name: "mine-rust",
                checkout: true,
                ..BASE
            }),
            entry(Spec {
                name: "mine-go",
                language: Some("Go"),
                visibility: Visibility::Private,
                ..BASE
            }),
            entry(Spec {
                name: "work-rust",
                owner_kind: OwnerKind::Organization,
                owner_id: 99,
                ..BASE
            }),
            entry(Spec {
                name: "friend",
                owner_id: 8,
                language: None,
                pushed: None,
                ..BASE
            }),
            local_only("scratch"),
        ]
    }

    #[test]
    fn pinned_repositories_come_first_whatever_the_sort_and_keep_the_sort_inside_each_group() {
        let mut all = sample();
        // `friend` (never pushed) and `work-rust` are pinned.
        for entry in &mut all {
            if matches!(entry.repository.name.as_str(), "friend" | "work-rust") {
                entry.repository.pinned_at = Some(at(5));
            }
        }
        let by_name = apply(&all, &Filter::default(), Sort::Name, Some(7));
        assert_eq!(
            names(&by_name),
            ["friend", "work-rust", "mine-go", "mine-rust", "scratch"]
        );
        // Recent push: `friend` never pushed, yet it stays in the pinned group,
        // there last; the others keep their own order below.
        let by_push = apply(&all, &Filter::default(), Sort::RecentPush, Some(7));
        assert_eq!(
            names(&by_push),
            ["work-rust", "friend", "mine-go", "mine-rust", "scratch"]
        );
    }

    #[test]
    fn the_pinned_scope_shows_only_pinned_repositories_and_none_when_nothing_is_pinned() {
        let filter = Filter {
            scope: Scope::Pinned,
            ..Filter::default()
        };
        let mut all = sample();
        assert!(apply(&all, &filter, Sort::Name, Some(7)).is_empty());
        all[3] = pinned(all[3].clone(), 9);
        all[4] = pinned(all[4].clone(), 9);
        assert_eq!(
            names(&apply(&all, &filter, Sort::Name, Some(7))),
            ["friend", "scratch"]
        );
    }

    #[test]
    fn a_pinned_repository_shows_a_star_and_offers_unpin() {
        let plain = sample()[0].repository.clone();
        assert_eq!(row_title(&plain), "mine-rust");
        assert_eq!(pin_button_label(&plain), "Pin");
        let mut starred = plain;
        starred.pinned_at = Some(at(1));
        assert_eq!(row_title(&starred), "★ mine-rust");
        assert_eq!(pin_button_label(&starred), "Unpin");
    }

    #[test]
    fn scope_separates_local_copies_from_remote_only_and_local_only() {
        let all = sample();
        let pick = |scope| {
            let filter = Filter {
                scope,
                ..Filter::default()
            };
            apply(&all, &filter, Sort::Name, Some(7))
        };
        assert_eq!(pick(Scope::All).len(), 5);
        assert_eq!(names(&pick(Scope::WithCheckout)), ["mine-rust", "scratch"]);
        // A local-only record is not "remote only".
        assert_eq!(
            names(&pick(Scope::RemoteOnly)),
            ["friend", "mine-go", "work-rust"]
        );
    }

    #[test]
    fn owner_filter_tells_yours_from_organisation_from_shared() {
        let all = sample();
        let pick = |relationship| {
            let filter = Filter {
                relationship: Some(relationship),
                ..Filter::default()
            };
            names(&apply(&all, &filter, Sort::Name, Some(7))).join(",")
        };
        assert_eq!(pick(RemoteRelationship::Owned), "mine-go,mine-rust");
        assert_eq!(pick(RemoteRelationship::Organization), "work-rust");
        assert_eq!(pick(RemoteRelationship::Other), "friend");
    }

    #[test]
    fn without_knowing_the_account_user_owned_repositories_match_no_owner_filter() {
        let all = sample();
        let filter = Filter {
            relationship: Some(RemoteRelationship::Owned),
            ..Filter::default()
        };
        assert!(apply(&all, &filter, Sort::Name, None).is_empty());
        // Organisation repositories are still recognisable.
        let org = Filter {
            relationship: Some(RemoteRelationship::Organization),
            ..Filter::default()
        };
        assert_eq!(apply(&all, &org, Sort::Name, None).len(), 1);
    }

    #[test]
    fn visibility_and_language_filters_combine_and_skip_unknowns() {
        let all = sample();
        let filter = Filter {
            visibility: Some(Visibility::Private),
            language: Some("Go".to_owned()),
            ..Filter::default()
        };
        assert_eq!(
            names(&apply(&all, &filter, Sort::Name, Some(7))),
            ["mine-go"]
        );

        // A local-only record has no language, so it satisfies no language filter.
        let rust = Filter {
            language: Some("Rust".to_owned()),
            ..Filter::default()
        };
        assert!(!names(&apply(&all, &rust, Sort::Name, Some(7))).contains(&"scratch"));
    }

    #[test]
    fn languages_are_listed_once_in_order_without_unknowns() {
        let mut all = sample();
        all.push(entry(Spec {
            name: "x",
            language: Some("go"),
            ..BASE
        }));
        assert_eq!(languages(&all), ["Go", "go", "Rust"]);
        assert!(languages(&[local_only("a")]).is_empty());
    }

    #[test]
    fn sorting_by_name_ignores_case_and_by_push_puts_never_pushed_last() {
        let all = vec![
            entry(Spec {
                name: "Banana",
                pushed: Some(10),
                ..BASE
            }),
            entry(Spec {
                name: "apple",
                pushed: Some(30),
                ..BASE
            }),
            entry(Spec {
                name: "cherry",
                pushed: None,
                ..BASE
            }),
            local_only("date"),
        ];
        let any = Filter::default();
        assert_eq!(
            names(&apply(&all, &any, Sort::Name, None)),
            ["apple", "Banana", "cherry", "date"]
        );
        assert_eq!(
            names(&apply(&all, &any, Sort::RecentPush, None)),
            ["apple", "Banana", "cherry", "date"]
        );
        let flipped = vec![
            entry(Spec {
                name: "a",
                pushed: Some(1),
                ..BASE
            }),
            entry(Spec {
                name: "b",
                pushed: Some(9),
                ..BASE
            }),
            entry(Spec {
                name: "c",
                pushed: None,
                ..BASE
            }),
        ];
        assert_eq!(
            names(&apply(&flipped, &any, Sort::RecentPush, None)),
            ["b", "a", "c"]
        );
    }

    // ------------------------------------------------------ freshness text

    #[test]
    fn a_repository_missing_from_the_latest_complete_refresh_is_flagged_but_never_from_a_partial_one()
     {
        let old = entry(Spec {
            confirmed: 100,
            ..BASE
        });
        assert_eq!(seen(&old.repository, &complete_at(500)), Seen::NotListed);
        assert_eq!(seen(&old.repository, &complete_at(100)), Seen::Listed);

        // Only a partial refresh since: no complete one to conclude from.
        let mut partial = RemoteSyncState::never(Provider::GitHub);
        partial.outcome = SyncOutcome::Partial;
        partial.last_success_at = Some(at(900));
        assert_eq!(seen(&old.repository, &partial), Seen::Listed);

        assert_eq!(
            seen(&local_only("x").repository, &complete_at(500)),
            Seen::Unconfirmed
        );
    }

    #[test]
    fn rows_say_where_the_repository_lives_and_what_is_unusual_about_it() {
        let state = complete_at(500);
        let plain = entry(BASE);
        assert_eq!(
            row_subtitle(&plain, Some(7), &state),
            "GitHub · octo · Public · Rust · Remote only"
        );

        let shared = entry(Spec {
            owner_id: 8,
            checkout: true,
            ..BASE
        });
        assert_eq!(
            row_subtitle(&shared, Some(7), &state),
            "GitHub · octo · Public · Rust · Shared with you · Checked out here"
        );

        let gone = entry(Spec {
            confirmed: 100,
            ..BASE
        });
        assert!(row_subtitle(&gone, Some(7), &state).ends_with("Not in the last refresh"));
        assert_eq!(row_subtitle(&local_only("x"), None, &state), "Local only");
    }

    #[test]
    fn rows_for_archived_forks_say_so() {
        let mut e = entry(BASE);
        let details = e
            .repository
            .remote
            .as_mut()
            .unwrap()
            .details
            .as_mut()
            .unwrap();
        details.is_archived = true;
        details.is_fork = true;
        let text = row_subtitle(&e, Some(7), &complete_at(500));
        assert!(text.contains("Archived") && text.contains("Fork"), "{text}");
    }

    #[test]
    fn details_name_the_facts_and_never_overclaim() {
        let state = complete_at(500);
        let lines = detail_lines(&entry(BASE).repository, Some(7), &state, &clock);
        let text = lines.join("\n");
        assert!(text.contains("Owner: octo (yours)"), "{text}");
        assert!(text.contains("Language: Rust"));
        assert!(text.contains("Last push to GitHub: T100"));
        assert!(text.contains("Last confirmed by GitHub: T500"));
        assert!(!text.contains("not in the most recent"));

        let gone = entry(Spec {
            confirmed: 100,
            ..BASE
        });
        let text = detail_lines(&gone.repository, Some(7), &state, &clock).join("\n");
        assert!(
            text.contains("was not in the most recent complete refresh"),
            "{text}"
        );

        let url_only = {
            let mut e = entry(BASE);
            let remote = e.repository.remote.as_mut().unwrap();
            remote.details = None;
            remote.last_synced_at = None;
            e
        };
        let text = detail_lines(&url_only.repository, Some(7), &state, &clock).join("\n");
        assert!(text.contains("Not yet confirmed by GitHub"), "{text}");

        assert_eq!(
            detail_lines(&local_only("x").repository, None, &state, &clock),
            ["Local only. Not linked to a remote repository."]
        );
    }

    // ---------------------------------------------------------- sync line

    fn line(state: &RemoteSyncState, signed_in: bool, now: i64) -> SyncLine {
        sync_line(state, signed_in, &clock, at(now))
    }

    #[test]
    fn the_header_explains_every_state_without_relative_times() {
        let never = RemoteSyncState::never(Provider::GitHub);
        assert_eq!(
            line(&never, true, 0).text,
            "GitHub repositories have not been refreshed yet."
        );
        assert!(line(&never, false, 0).text.starts_with("Sign in to GitHub"));

        let ok = line(&complete_at(500), true, 600);
        assert_eq!(ok.text, "Last refreshed T500.");
        assert!(!ok.warn);

        let mut partial = complete_at(500);
        partial.outcome = SyncOutcome::Partial;
        partial.failure = Some(SyncFailure::Network);
        let shown = line(&partial, true, 600);
        assert!(shown.warn);
        assert!(
            shown
                .text
                .contains("incomplete (GitHub could not be reached)")
        );
        assert!(shown.text.contains("T500"));

        let mut truncated = complete_at(500);
        truncated.outcome = SyncOutcome::Truncated;
        truncated.repositories_seen = 5000;
        assert!(
            line(&truncated, true, 600)
                .text
                .contains("only the first 5000 repositories")
        );

        let mut failed = complete_at(500);
        failed.outcome = SyncOutcome::Failed;
        failed.failure = Some(SyncFailure::Unauthorized);
        failed.last_attempt_at = Some(at(550));
        let shown = line(&failed, true, 600);
        assert!(shown.warn);
        assert!(shown.text.contains("attempt failed"));
        assert!(shown.text.contains("Showing GitHub data from T500"));

        let mut never_worked = RemoteSyncState::never(Provider::GitHub);
        never_worked.outcome = SyncOutcome::Failed;
        never_worked.last_attempt_at = Some(at(550));
        never_worked.failure = Some(SyncFailure::Network);
        assert!(
            line(&never_worked, true, 600)
                .text
                .contains("Nothing has been read")
        );
    }

    #[test]
    fn a_rate_limit_wait_is_shown_until_it_ends_and_signed_out_is_said() {
        let mut state = complete_at(500);
        state.retry_not_before = Some(at(700));
        assert!(line(&state, true, 600).text.contains("wait until T700"));
        assert!(!line(&state, true, 800).text.contains("wait until"));
        assert!(line(&state, false, 800).text.contains("Signed out"));
    }

    #[test]
    fn refresh_summaries_report_partial_and_skipped_results() {
        let report = |outcome, failure, skipped| RefreshReport {
            outcome,
            failure,
            repositories_seen: 12,
            added: 3,
            changed: 1,
            skipped,
            pages_read: 1,
            pages_unchanged: 0,
        };
        assert_eq!(
            refresh_summary(&report(SyncOutcome::Complete, None, 0)),
            "GitHub: 12 repositories listed, 3 new, 1 changed."
        );
        let partial = refresh_summary(&report(
            SyncOutcome::Partial,
            Some(SyncFailure::RateLimited),
            1,
        ));
        assert!(
            partial.contains("stopped early (GitHub asked DevLedger to slow down)"),
            "{partial}"
        );
        assert!(
            partial.contains("1 entry could not be understood and was left out"),
            "{partial}"
        );
        assert!(refresh_summary(&report(SyncOutcome::Truncated, None, 2)).contains("2 entries"));
    }
}
