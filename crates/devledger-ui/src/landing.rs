//! What the Git Explorer's landing page lists (pure logic; no widgets).
//!
//! Before any history is loaded the Explorer shows every registered checkout
//! as a row: its name, branch and projects, and what Git says about it right
//! now (the same readings and wording as the Overview's attention list, but
//! for *all* checkouts, calm ones included). Pinned repositories come first.
//! A click opens the checkout's graph (ADR 0035).

use devledger_application::overview::{Severity, StoredOverview, concerns};
use devledger_application::status::CheckoutStatus;
use devledger_domain::repositories::LocalCheckoutId;

use crate::overview::{
    AttentionRow, Badge, branch_text, checkout_label, concern_text, project_names, projects_of,
    repository_names,
};
use crate::status_text::problem_message;

/// Marks a pinned repository in a title.
const STAR: &str = "★ ";

/// The sort key for choosing among checkouts (the toolbar's drop-down and the
/// landing page agree): pinned first, then by name without regard to case.
#[must_use]
pub fn order_key(pinned: bool, label: &str) -> (bool, String) {
    (!pinned, label.to_lowercase())
}

/// Which checkout the Explorer opens when it is shown, or `None` for the
/// landing page.
///
/// A checkout asked for by another view (a click on an Overview row, say)
/// wins. Otherwise the one already open stays open, unless the person went back
/// to the list. A checkout that is no longer registered counts as not there.
/// Nothing is opened just because it comes first.
#[must_use]
pub fn checkout_to_show(
    asked_for: Option<LocalCheckoutId>,
    open: Option<LocalCheckoutId>,
    on_landing: bool,
    registered: &[LocalCheckoutId],
) -> Option<LocalCheckoutId> {
    let kept = if on_landing { None } else { open };
    asked_for.or(kept).filter(|id| registered.contains(id))
}

/// One row per registered checkout, pinned first, then by name. A checkout
/// with no reading yet says it is being read; one Git could not read shows why;
/// one with nothing to report is called all clear.
#[must_use]
pub fn landing_rows(stored: &StoredOverview, statuses: &[CheckoutStatus]) -> Vec<AttentionRow> {
    let names = repository_names(stored);
    let projects = project_names(stored);
    let pinned_repositories: std::collections::HashSet<_> = stored
        .repositories
        .iter()
        .filter(|repository| repository.is_pinned())
        .map(|repository| repository.id)
        .collect();

    let mut rows: Vec<(bool, AttentionRow)> = stored
        .checkouts
        .iter()
        .map(|checkout| {
            let pinned = checkout
                .repository_id
                .is_some_and(|id| pinned_repositories.contains(&id));
            let name = checkout_label(checkout, &names);
            let status = statuses.iter().find(|s| s.checkout_id == checkout.id);
            let found = status.map(|s| concerns(&s.observation)).unwrap_or_default();
            let severity = found.first().map_or(Severity::Notice, |c| c.severity());
            let badges = match status {
                None => vec![Badge {
                    text: "Reading…".to_owned(),
                    severity: Severity::Notice,
                }],
                Some(_) if found.is_empty() => vec![Badge {
                    text: "All clear".to_owned(),
                    severity: Severity::Notice,
                }],
                Some(_) => found
                    .into_iter()
                    .map(|concern| Badge {
                        text: concern_text(concern),
                        severity: concern.severity(),
                    })
                    .collect(),
            };
            let in_projects = projects_of(stored, &projects, checkout);
            let context: Vec<String> = status
                .and_then(|s| branch_text(&s.observation))
                .into_iter()
                .chain(
                    (!in_projects.is_empty())
                        .then(|| in_projects.iter().copied().collect::<Vec<_>>().join(", ")),
                )
                .collect();
            (
                pinned,
                AttentionRow {
                    checkout: checkout.id,
                    title: if pinned {
                        format!("{STAR}{name}")
                    } else {
                        name
                    },
                    context: context.join(" · "),
                    severity,
                    badges,
                    problem: status.and_then(|s| problem_message(&s.observation)),
                },
            )
        })
        .collect();
    rows.sort_by(|(a_pinned, a), (b_pinned, b)| {
        // The star is only on pinned titles, and the flag decides the group
        // first, so comparing whole titles inside a group is comparing names.
        order_key(*a_pinned, &a.title)
            .cmp(&order_key(*b_pinned, &b.title))
            .then_with(|| a.checkout.to_string().cmp(&b.checkout.to_string()))
    });
    rows.into_iter().map(|(_, row)| row).collect()
}

/// The line above the rows.
#[must_use]
pub fn caption(rows: &[AttentionRow]) -> String {
    let pinned = rows.iter().filter(|r| r.title.starts_with(STAR)).count();
    match (rows.len(), pinned) {
        (0, _) => "No repositories registered yet.".to_owned(),
        (n, 0) => format!(
            "{} to explore. Pin a repository in Repositories to keep it at the top.",
            crate::text::count(u32::try_from(n).unwrap_or(u32::MAX), "checkout")
        ),
        (n, p) => format!(
            "{} to explore, {p} pinned.",
            crate::text::count(u32::try_from(n).unwrap_or(u32::MAX), "checkout")
        ),
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use devledger_application::status::CheckoutObservation;
    use devledger_domain::common::Timestamp;
    use devledger_domain::git::{
        CommitId, HeadState, RepositorySnapshot, UpstreamState, WorkingTreeStatus,
    };
    use devledger_domain::projects::{Project, ProjectName, ProjectRepositoryLink};
    use devledger_domain::repositories::{LocalCheckout, Provider, Repository, RepositoryName};

    use super::*;

    fn at(ms: i64) -> Timestamp {
        Timestamp::from_unix_millis(ms)
    }

    fn stored() -> StoredOverview {
        StoredOverview {
            generated_at: at(1),
            projects: vec![],
            repositories: vec![],
            checkouts: vec![],
            links: vec![],
            open_actions: vec![],
            follow_ups: vec![],
            recent_entries: vec![],
            recent_decisions: vec![],
            sync: devledger_application::ports::RemoteSyncState::never(Provider::GitHub),
        }
    }

    /// A checkout of a repository called `name`, pinned or not.
    fn add(stored: &mut StoredOverview, name: &str, pinned: bool) -> LocalCheckout {
        let mut repository = Repository::new_local(RepositoryName::new(name).unwrap(), "", at(1));
        repository.pinned_at = pinned.then(|| at(5));
        let mut checkout = LocalCheckout::new(format!("/work/{name}"), at(1)).unwrap();
        checkout.repository_id = Some(repository.id);
        stored.repositories.push(repository);
        stored.checkouts.push(checkout.clone());
        checkout
    }

    fn snapshot(ahead: u32, unstaged: u32) -> RepositorySnapshot {
        RepositorySnapshot {
            root: PathBuf::from("/r"),
            head: HeadState::Branch {
                name: "main".into(),
                commit: CommitId::parse(&format!("{:040x}", 1)).unwrap(),
            },
            upstream: UpstreamState::Tracking {
                name: "origin/main".into(),
                ahead,
                behind: 0,
            },
            working_tree: WorkingTreeStatus {
                unstaged,
                ..WorkingTreeStatus::default()
            },
            operation: None,
            remotes: vec![],
            is_shallow: false,
        }
    }

    fn reading(checkout: &LocalCheckout, snapshot: RepositorySnapshot) -> CheckoutStatus {
        CheckoutStatus {
            checkout_id: checkout.id,
            observed_at: at(9),
            observation: CheckoutObservation::Snapshot(Box::new(snapshot)),
        }
    }

    fn titles(rows: &[AttentionRow]) -> Vec<&str> {
        rows.iter().map(|r| r.title.as_str()).collect()
    }

    #[test]
    fn pinned_checkouts_come_first_then_the_rest_by_name_ignoring_case() {
        let mut s = stored();
        add(&mut s, "zeta", true);
        add(&mut s, "Beta", false);
        add(&mut s, "alpha", false);
        add(&mut s, "mid", true);
        assert_eq!(
            titles(&landing_rows(&s, &[])),
            ["★ mid", "★ zeta", "alpha", "Beta"]
        );
    }

    #[test]
    fn the_star_does_not_change_where_a_name_sorts_inside_its_group() {
        let mut s = stored();
        add(&mut s, "b", true);
        add(&mut s, "a", true);
        assert_eq!(titles(&landing_rows(&s, &[])), ["★ a", "★ b"]);
    }

    #[test]
    fn a_checkout_not_yet_read_says_so_and_is_not_called_clear() {
        let mut s = stored();
        add(&mut s, "api", false);
        let rows = landing_rows(&s, &[]);
        assert_eq!(rows[0].badges[0].text, "Reading…");
        assert_eq!(rows[0].context, "", "no branch is known before the reading");
    }

    #[test]
    fn a_calm_checkout_is_all_clear_and_a_busy_one_lists_each_reason_most_urgent_first() {
        let mut s = stored();
        let calm = add(&mut s, "calm", false);
        let busy = add(&mut s, "busy", false);
        let statuses = [
            reading(&calm, snapshot(0, 0)),
            reading(&busy, snapshot(2, 3)),
        ];
        let rows = landing_rows(&s, &statuses);
        let by = |name: &str| rows.iter().find(|r| r.title == name).unwrap();

        assert_eq!(by("calm").badges.len(), 1);
        assert_eq!(by("calm").badges[0].text, "All clear");
        assert_eq!(by("calm").context, "main");

        let texts: Vec<&str> = by("busy").badges.iter().map(|b| b.text.as_str()).collect();
        assert_eq!(texts.len(), 2);
        assert!(texts[0].starts_with("Uncommitted") || texts[0].contains("ahead"));
        assert!(texts.iter().any(|t| t.contains("2 commits ahead")));
        assert_eq!(by("busy").severity, Severity::Attention);
    }

    #[test]
    fn a_checkout_git_could_not_read_shows_the_problem() {
        let mut s = stored();
        let gone = add(&mut s, "gone", false);
        let status = CheckoutStatus {
            checkout_id: gone.id,
            observed_at: at(9),
            observation: CheckoutObservation::PathMissing,
        };
        let rows = landing_rows(&s, &[status]);
        assert_eq!(rows[0].severity, Severity::Problem);
        assert!(rows[0].problem.is_some());
    }

    #[test]
    fn the_row_names_the_projects_the_repository_belongs_to() {
        let mut s = stored();
        let checkout = add(&mut s, "api", false);
        let project = Project::new(ProjectName::new("Ledger").unwrap(), "", at(1));
        s.links.push(ProjectRepositoryLink {
            project_id: project.id,
            repository_id: checkout.repository_id.unwrap(),
            role: None,
            position: 0,
        });
        s.projects.push(project);
        let rows = landing_rows(&s, &[reading(&checkout, snapshot(0, 0))]);
        assert_eq!(rows[0].context, "main · Ledger");
    }

    #[test]
    fn a_checkout_without_a_repository_is_listed_by_its_folder() {
        let mut s = stored();
        s.checkouts
            .push(LocalCheckout::new("/work/loose", at(1)).unwrap());
        assert_eq!(titles(&landing_rows(&s, &[])), ["loose"]);
    }

    fn ids(n: usize) -> Vec<LocalCheckoutId> {
        (0..n).map(|_| LocalCheckoutId::generate()).collect()
    }

    #[test]
    fn a_checkout_asked_for_by_another_view_wins_over_the_open_one_and_the_landing_page() {
        let all = ids(3);
        assert_eq!(
            checkout_to_show(Some(all[1]), Some(all[0]), false, &all),
            Some(all[1])
        );
        // Even when the person had gone back to the list.
        assert_eq!(
            checkout_to_show(Some(all[1]), Some(all[0]), true, &all),
            Some(all[1])
        );
    }

    #[test]
    fn the_open_checkout_stays_open_unless_the_person_went_back_to_the_list() {
        let all = ids(2);
        assert_eq!(
            checkout_to_show(None, Some(all[0]), false, &all),
            Some(all[0])
        );
        assert_eq!(checkout_to_show(None, Some(all[0]), true, &all), None);
    }

    #[test]
    fn with_nothing_asked_for_and_nothing_open_the_first_checkout_is_not_opened() {
        let all = ids(3);
        assert_eq!(checkout_to_show(None, None, false, &all), None);
        assert_eq!(checkout_to_show(None, None, true, &all), None);
    }

    #[test]
    fn a_checkout_that_is_no_longer_registered_is_not_shown() {
        let all = ids(2);
        let gone = LocalCheckoutId::generate();
        assert_eq!(checkout_to_show(None, Some(gone), false, &all), None);
        assert_eq!(checkout_to_show(Some(gone), None, false, &all), None);
        // An asked-for checkout that is gone does not fall back to the open one:
        // the landing page tells the person what is there.
        assert_eq!(
            checkout_to_show(Some(gone), Some(all[0]), false, &all),
            None
        );
    }

    #[test]
    fn the_toolbar_and_the_landing_page_share_one_order() {
        assert!(order_key(true, "zzz") < order_key(false, "aaa"));
        assert!(order_key(false, "Alpha") < order_key(false, "beta"));
        assert_eq!(order_key(false, "AbC"), order_key(false, "abc"));
    }

    #[test]
    fn the_caption_counts_checkouts_and_pins_and_suggests_pinning_when_there_are_none() {
        assert_eq!(caption(&[]), "No repositories registered yet.");
        let mut s = stored();
        add(&mut s, "a", false);
        add(&mut s, "b", false);
        assert!(caption(&landing_rows(&s, &[])).starts_with("2 checkouts to explore."));
        assert!(caption(&landing_rows(&s, &[])).contains("Pin a repository"));
        let mut t = stored();
        add(&mut t, "a", true);
        add(&mut t, "b", false);
        assert_eq!(
            caption(&landing_rows(&t, &[])),
            "2 checkouts to explore, 1 pinned."
        );
    }
}
