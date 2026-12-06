//! What the Overview shows and how it is worded (pure logic; no widgets).
//!
//! The page mixes three kinds of information and says which is which:
//! **live** readings of local checkouts (taken when the page is shown or
//! refreshed), **cached** GitHub data (as old as the last refresh) and
//! **stored** notes, decisions and actions (DevLedger's own data). Times are
//! formatted by a function the caller passes in, always as absolute times:
//! "2 minutes ago" goes stale on screen.

use std::collections::{BTreeSet, HashMap};
use std::fmt::Write as _;

use devledger_application::overview::{
    Concern, MAX_LIST, RecentCommit, RecentCommits, Severity, StoredOverview, concerns,
};
use devledger_application::ports::{RemoteSyncState, SearchTarget};
use devledger_application::status::{CheckoutObservation, CheckoutStatus};
use devledger_domain::common::Timestamp;
use devledger_domain::git::HeadState;
use devledger_domain::next_actions::{NextAction, NextActionId};
use devledger_domain::repositories::{LocalCheckout, LocalCheckoutId, RepositoryId};

use crate::decisions::status_label;
use crate::inventory::sync_line;
use crate::status_text::problem_message;
use crate::text::count;

/// GitHub data older than this is called out as possibly out of date.
pub const STALE_AFTER_MS: i64 = 24 * 60 * 60 * 1000;

type Clock<'a> = &'a dyn Fn(Timestamp) -> String;

// ---- local repositories: live ------------------------------------------------

/// One short phrase about a checkout, coloured by how urgent it is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Badge {
    pub text: String,
    pub severity: Severity,
}

/// A checkout that deserves a look.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AttentionRow {
    pub checkout: LocalCheckoutId,
    pub title: String,
    /// Branch and the projects the repository belongs to.
    pub context: String,
    /// The most urgent reason.
    pub severity: Severity,
    pub badges: Vec<Badge>,
    /// Why a checkout could not be read, in a sentence.
    pub problem: Option<String>,
}

/// The name a checkout goes by: its repository, else the name it was given,
/// else the last part of its folder.
#[must_use]
pub fn checkout_label(
    checkout: &LocalCheckout,
    repository_names: &HashMap<RepositoryId, String>,
) -> String {
    checkout
        .repository_id
        .and_then(|id| repository_names.get(&id).cloned())
        .or_else(|| {
            checkout
                .display_name
                .clone()
                .filter(|name| !name.is_empty())
        })
        .or_else(|| {
            checkout
                .path
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
        })
        .unwrap_or_else(|| checkout.path.display().to_string())
}

fn repository_names(stored: &StoredOverview) -> HashMap<RepositoryId, String> {
    stored
        .repositories
        .iter()
        .map(|repository| (repository.id, repository.name.to_string()))
        .collect()
}

fn project_names(stored: &StoredOverview) -> HashMap<devledger_domain::projects::ProjectId, &str> {
    stored
        .projects
        .iter()
        .map(|project| (project.id, project.name.as_str()))
        .collect()
}

/// The checkouts that need attention, most urgent first, then by name.
#[must_use]
pub fn attention_rows(stored: &StoredOverview, statuses: &[CheckoutStatus]) -> Vec<AttentionRow> {
    let checkouts: HashMap<LocalCheckoutId, &LocalCheckout> =
        stored.checkouts.iter().map(|c| (c.id, c)).collect();
    let names = repository_names(stored);
    let projects = project_names(stored);

    let mut rows: Vec<AttentionRow> = statuses
        .iter()
        .filter_map(|status| {
            let checkout = checkouts.get(&status.checkout_id)?;
            let found = concerns(&status.observation);
            let severity = found.first()?.severity();
            let in_projects: BTreeSet<&str> = stored
                .links
                .iter()
                .filter(|link| Some(link.repository_id) == checkout.repository_id)
                .filter_map(|link| projects.get(&link.project_id).copied())
                .collect();
            let context: Vec<String> = branch_text(&status.observation)
                .into_iter()
                .chain(
                    (!in_projects.is_empty())
                        .then(|| in_projects.iter().copied().collect::<Vec<_>>().join(", ")),
                )
                .collect();
            Some(AttentionRow {
                checkout: checkout.id,
                title: checkout_label(checkout, &names),
                context: context.join(" · "),
                severity,
                badges: found
                    .into_iter()
                    .map(|concern| Badge {
                        text: concern_text(concern),
                        severity: concern.severity(),
                    })
                    .collect(),
                problem: problem_message(&status.observation),
            })
        })
        .collect();
    rows.sort_by(|a, b| {
        b.severity
            .cmp(&a.severity)
            .then_with(|| a.title.to_lowercase().cmp(&b.title.to_lowercase()))
            .then_with(|| a.checkout.to_string().cmp(&b.checkout.to_string()))
    });
    rows
}

fn branch_text(observation: &CheckoutObservation) -> Option<String> {
    let CheckoutObservation::Snapshot(snapshot) = observation else {
        return None;
    };
    Some(match &snapshot.head {
        HeadState::Branch { name, .. } => name.clone(),
        HeadState::Unborn { branch } => format!("{branch} (no commits yet)"),
        HeadState::Detached { commit } => format!("detached at {}", commit.short()),
    })
}

/// The short phrase for one reason. Upstream comparisons are against the
/// remote-tracking ref as last fetched; the section says so once.
#[must_use]
pub fn concern_text(concern: Concern) -> String {
    match concern {
        Concern::Unreadable => "Cannot be read".to_owned(),
        Concern::Conflicts { files } => format!("{} in conflict", count(files, "file")),
        Concern::OperationInProgress(operation) => operation.label().to_owned(),
        Concern::Diverged { ahead, behind } => {
            format!("Diverged: {ahead} ahead, {behind} behind")
        }
        Concern::Behind(n) => format!("{} behind", count(n, "commit")),
        Concern::Ahead(n) => format!("{} ahead", count(n, "commit")),
        Concern::Uncommitted {
            staged,
            unstaged,
            untracked,
        } => {
            let parts: Vec<String> = [
                (staged, "staged"),
                (unstaged, "unstaged"),
                (untracked, "untracked"),
            ]
            .into_iter()
            .filter(|(n, _)| *n > 0)
            .map(|(n, label)| format!("{n} {label}"))
            .collect();
            format!("Uncommitted: {}", parts.join(", "))
        }
        Concern::UpstreamGone => "Upstream no longer exists".to_owned(),
        Concern::DetachedHead => "Detached HEAD".to_owned(),
        Concern::NoUpstream { has_remote: true } => "No upstream branch".to_owned(),
        Concern::NoUpstream { has_remote: false } => "No remote configured".to_owned(),
    }
}

/// One line above the list of checkouts.
#[must_use]
pub fn attention_summary(checkouts: usize, rows: &[AttentionRow]) -> String {
    if checkouts == 0 {
        return "No local repositories are registered.".to_owned();
    }
    let total = u32::try_from(checkouts).unwrap_or(u32::MAX);
    if rows.is_empty() {
        return format!("Nothing needs attention in {}.", count(total, "checkout"));
    }
    let listed = u32::try_from(rows.len()).unwrap_or(u32::MAX);
    let problems = rows
        .iter()
        .filter(|row| row.severity == Severity::Problem)
        .count();
    let mut text = format!("{listed} of {} listed", count(total, "checkout"));
    if problems > 0 {
        let _ = write!(
            text,
            ", {} with a problem",
            u32::try_from(problems).unwrap_or(u32::MAX)
        );
    }
    text.push('.');
    text
}

/// Where the live readings came from.
#[must_use]
pub fn live_label(statuses: &[CheckoutStatus], time: Clock<'_>) -> String {
    statuses.iter().map(|s| s.observed_at).max().map_or_else(
        || "Live · not read yet".to_owned(),
        |latest| format!("Live · read {}", time(latest)),
    )
}

/// What the comparison with upstreams means, shown once under the heading.
pub const UPSTREAM_NOTE: &str = "Ahead and behind compare with each upstream as last fetched; \
     DevLedger does not contact GitHub to read them.";

// ---- cached GitHub data ----------------------------------------------------------

/// How current the cached GitHub data is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GithubLine {
    pub text: String,
    /// Incomplete, failed or old: draw attention.
    pub warn: bool,
}

#[must_use]
pub fn github_line(
    state: &RemoteSyncState,
    signed_in: bool,
    time: Clock<'_>,
    now: Timestamp,
) -> GithubLine {
    let line = sync_line(state, signed_in, time, now);
    let old = state
        .last_success_at
        .is_some_and(|at| now.unix_millis().saturating_sub(at.unix_millis()) > STALE_AFTER_MS);
    let mut text = format!("Cached · {}", line.text);
    if old {
        text.push_str(" This data is more than a day old and may be out of date.");
    }
    GithubLine {
        text,
        warn: line.warn || old,
    }
}

// ---- stored data -------------------------------------------------------------------

/// A line in one of the stored lists.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ItemRow<Id> {
    pub id: Id,
    pub title: String,
    pub detail: String,
    /// Where clicking goes; `None` when there is nowhere to go.
    pub target: Option<SearchTarget>,
}

/// A list cut to what fits, with what was left out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shown<T> {
    pub rows: Vec<T>,
    /// How many more exist, when known.
    pub hidden: Option<usize>,
}

/// Where a next action leads: its decision, else its note, else its project,
/// else its repository.
#[must_use]
pub fn action_target(action: &NextAction) -> Option<SearchTarget> {
    action
        .decision
        .map(SearchTarget::Decision)
        .or_else(|| action.journal_entry.map(SearchTarget::JournalEntry))
        .or_else(|| action.project.map(SearchTarget::Project))
        .or_else(|| action.repository.map(SearchTarget::Repository))
}

/// Open next actions, oldest first as stored, cut to [`MAX_LIST`].
#[must_use]
pub fn action_rows(stored: &StoredOverview, time: Clock<'_>) -> Shown<ItemRow<NextActionId>> {
    let projects = project_names(stored);
    let rows = stored
        .open_actions
        .iter()
        .take(MAX_LIST)
        .map(|action| {
            let project = action
                .project
                .and_then(|id| projects.get(&id).copied())
                .map(str::to_owned);
            let detail: Vec<String> = project
                .into_iter()
                .chain(std::iter::once(format!(
                    "added {}",
                    time(action.created_at)
                )))
                .collect();
            ItemRow {
                id: action.id,
                title: action.title.as_str().to_owned(),
                detail: detail.join(" · "),
                target: action_target(action),
            }
        })
        .collect();
    let hidden = stored.open_actions.len().saturating_sub(MAX_LIST);
    Shown {
        rows,
        hidden: (hidden > 0).then_some(hidden),
    }
}

/// Journal entries still waiting for a follow-up. The store reads one more
/// than the page lists, which is how "there are others" is known.
#[must_use]
pub fn follow_up_rows(
    stored: &StoredOverview,
    time: Clock<'_>,
) -> Shown<ItemRow<devledger_domain::journal::JournalEntryId>> {
    let rows = stored
        .follow_ups
        .iter()
        .take(MAX_LIST)
        .map(|entry| ItemRow {
            id: entry.id,
            title: entry.title.as_str().to_owned(),
            detail: format!("changed {}", time(entry.updated_at)),
            target: Some(SearchTarget::JournalEntry(entry.id)),
        })
        .collect();
    Shown {
        rows,
        hidden: (stored.follow_ups.len() > MAX_LIST).then_some(1),
    }
}

#[must_use]
pub fn recent_note_rows(
    stored: &StoredOverview,
    time: Clock<'_>,
) -> Vec<ItemRow<devledger_domain::journal::JournalEntryId>> {
    stored
        .recent_entries
        .iter()
        .map(|entry| ItemRow {
            id: entry.id,
            title: entry.title.as_str().to_owned(),
            detail: format!("changed {}", time(entry.updated_at)),
            target: Some(SearchTarget::JournalEntry(entry.id)),
        })
        .collect()
}

#[must_use]
pub fn recent_decision_rows(
    stored: &StoredOverview,
    time: Clock<'_>,
) -> Vec<ItemRow<devledger_domain::decisions::DecisionId>> {
    let projects = project_names(stored);
    stored
        .recent_decisions
        .iter()
        .map(|recent| {
            let summary = &recent.summary;
            let detail: Vec<String> = projects
                .get(&summary.project)
                .map(|name| (*name).to_owned())
                .into_iter()
                .chain([
                    status_label(summary.status).to_owned(),
                    format!("changed {}", time(recent.updated_at)),
                ])
                .collect();
            ItemRow {
                id: summary.id,
                title: format!("ADR {} · {}", summary.number, summary.title.as_str()),
                detail: detail.join(" · "),
                target: Some(SearchTarget::Decision(summary.id)),
            }
        })
        .collect()
}

// ---- recent commits -------------------------------------------------------------------

/// A recent commit and the checkout to open it in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommitRow {
    pub checkout: LocalCheckoutId,
    pub subject: String,
    pub detail: String,
}

#[must_use]
pub fn commit_rows(
    stored: &StoredOverview,
    commits: &[RecentCommit],
    time: Clock<'_>,
) -> Vec<CommitRow> {
    let checkouts: HashMap<LocalCheckoutId, &LocalCheckout> =
        stored.checkouts.iter().map(|c| (c.id, c)).collect();
    let names = repository_names(stored);
    commits
        .iter()
        .map(|found| {
            let place = checkouts.get(&found.checkout).map_or_else(
                || "unknown checkout".to_owned(),
                |c| checkout_label(c, &names),
            );
            let commit = &found.commit;
            CommitRow {
                checkout: found.checkout,
                subject: commit.subject.clone(),
                detail: format!(
                    "{place} · {} · {} · {}",
                    commit.author_name,
                    commit.id.short(),
                    time(commit.committed_at)
                ),
            }
        })
        .collect()
}

/// What to say about commits that could not be shown, if anything.
#[must_use]
pub fn commits_note(result: &RecentCommits) -> Option<String> {
    let mut parts = Vec::new();
    if result.skipped > 0 {
        parts.push(format!(
            "{} left out to keep this page quick",
            count(
                u32::try_from(result.skipped).unwrap_or(u32::MAX),
                "checkout"
            )
        ));
    }
    if result.failed > 0 {
        parts.push(format!(
            "history of {} could not be read",
            count(u32::try_from(result.failed).unwrap_or(u32::MAX), "checkout")
        ));
    }
    (!parts.is_empty()).then(|| format!("Recent commits: {}.", parts.join("; ")))
}

/// Said under the next actions when the list was cut.
#[must_use]
pub fn actions_more(hidden: Option<usize>) -> Option<String> {
    hidden.map(|n| {
        format!(
            "{} not shown. Open a project to see all of its actions.",
            count(u32::try_from(n).unwrap_or(u32::MAX), "more open action")
        )
    })
}

/// Said under the follow-ups when the list was cut.
#[must_use]
pub fn follow_ups_more(hidden: Option<usize>) -> Option<String> {
    hidden.map(|_| {
        "There are more open follow-ups. Filter the Journal by follow-up to see them all."
            .to_owned()
    })
}

// ---- one project ------------------------------------------------------------

/// The line above a project's checkouts. A project with no checkout says so
/// instead of claiming that no repository is registered at all.
#[must_use]
pub fn project_local_summary(checkouts: usize, rows: &[AttentionRow]) -> String {
    if checkouts == 0 {
        return "None of this project's repositories has a local checkout.".to_owned();
    }
    attention_summary(checkouts, rows)
}

/// The caption over a project's checkouts. With no checkout nothing is read,
/// and the caption says so instead of "not read yet".
#[must_use]
pub fn project_live_label(
    checkouts: usize,
    statuses: &[CheckoutStatus],
    time: Clock<'_>,
) -> String {
    if checkouts == 0 {
        "Live · nothing to read".to_owned()
    } else {
        live_label(statuses, time)
    }
}

/// The caption over a project's recent commits.
#[must_use]
pub fn project_commits_label(checkouts: usize) -> &'static str {
    if checkouts == 0 {
        "Live · nothing to read"
    } else {
        "Live · read from this project's local checkouts"
    }
}

/// Where a project stands in one line: its open next actions and open
/// follow-ups. The follow-up list is read one past [`MAX_LIST`], so a full
/// list is reported as "more than" rather than as a count that is too small.
#[must_use]
pub fn project_summary(stored: &StoredOverview) -> String {
    let actions = u32::try_from(stored.open_actions.len()).unwrap_or(u32::MAX);
    let mut parts = Vec::new();
    if actions > 0 {
        parts.push(count(actions, "open next action"));
    }
    match stored.follow_ups.len() {
        0 => {}
        n if n > MAX_LIST => parts.push(format!("more than {MAX_LIST} open follow-ups")),
        n => parts.push(count(
            u32::try_from(n).unwrap_or(u32::MAX),
            "open follow-up",
        )),
    }
    if parts.is_empty() {
        "No open next actions or follow-ups.".to_owned()
    } else {
        parts.join(" · ")
    }
}

/// What a project's empty lists say.
#[must_use]
pub fn project_empty_text(section: ProjectSection) -> &'static str {
    match section {
        ProjectSection::FollowUps => "No open follow-ups for this project.",
        ProjectSection::Notes => "No journal entries for this project yet.",
        ProjectSection::Decisions => "No decisions recorded for this project yet.",
        ProjectSection::Commits => "No commits found in this project's local checkouts.",
    }
}

/// The lists a project's overview shows besides its checkouts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProjectSection {
    FollowUps,
    Notes,
    Decisions,
    Commits,
}

/// Said under a project's follow-ups when the list was cut.
#[must_use]
pub fn project_follow_ups_more(hidden: Option<usize>) -> Option<String> {
    hidden.map(|_| {
        "This project has more open follow-ups. Filter the Journal by follow-up to see them all."
            .to_owned()
    })
}

/// Nothing stored and nothing registered: there is nothing to summarise.
#[must_use]
pub fn is_blank(stored: &StoredOverview) -> bool {
    stored.projects.is_empty()
        && stored.checkouts.is_empty()
        && stored.open_actions.is_empty()
        && stored.recent_entries.is_empty()
        && stored.recent_decisions.is_empty()
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use devledger_application::overview::MAX_LIST;
    use devledger_application::ports::{DecisionSummary, EntrySummary, RecentDecision};
    use devledger_domain::decisions::{DecisionId, DecisionNumber, DecisionStatus, DecisionTitle};
    use devledger_domain::git::{
        CommitId, CommitSummary, InProgressOperation, RepositorySnapshot, UpstreamState,
        WorkingTreeStatus,
    };
    use devledger_domain::journal::{EntryTitle, FollowUp, JournalEntryId};
    use devledger_domain::next_actions::NextActionInput;
    use devledger_domain::projects::{Project, ProjectName, ProjectRepositoryLink};
    use devledger_domain::repositories::{Provider, Repository, RepositoryName};

    use super::*;

    fn at(ms: i64) -> Timestamp {
        Timestamp::from_unix_millis(ms)
    }

    fn time(value: Timestamp) -> String {
        format!("T{}", value.unix_millis())
    }

    fn stored() -> StoredOverview {
        StoredOverview {
            generated_at: at(1_000),
            projects: vec![],
            repositories: vec![],
            checkouts: vec![],
            links: vec![],
            open_actions: vec![],
            follow_ups: vec![],
            recent_entries: vec![],
            recent_decisions: vec![],
            sync: RemoteSyncState::never(Provider::GitHub),
        }
    }

    fn commit_id(n: usize) -> CommitId {
        CommitId::parse(&format!("{n:040x}")).unwrap()
    }

    fn snapshot() -> RepositorySnapshot {
        RepositorySnapshot {
            root: PathBuf::from("/r"),
            head: HeadState::Branch {
                name: "main".into(),
                commit: commit_id(1),
            },
            upstream: UpstreamState::Tracking {
                name: "origin/main".into(),
                ahead: 0,
                behind: 0,
            },
            working_tree: WorkingTreeStatus::default(),
            operation: None,
            remotes: vec![],
            is_shallow: false,
        }
    }

    fn reading(checkout: &LocalCheckout, snapshot: RepositorySnapshot) -> CheckoutStatus {
        CheckoutStatus {
            checkout_id: checkout.id,
            observed_at: at(50),
            observation: CheckoutObservation::Snapshot(Box::new(snapshot)),
        }
    }

    fn checkout(path: &str) -> LocalCheckout {
        LocalCheckout::new(path, at(1)).unwrap()
    }

    // ---- one project ----

    #[test]
    fn a_project_without_checkouts_says_so_rather_than_claiming_none_exist() {
        assert_eq!(
            project_local_summary(0, &[]),
            "None of this project's repositories has a local checkout."
        );
        assert_eq!(
            project_local_summary(2, &[]),
            "Nothing needs attention in 2 checkouts."
        );
    }

    #[test]
    fn the_project_summary_counts_actions_and_follow_ups_separately() {
        let mut s = stored();
        assert_eq!(project_summary(&s), "No open next actions or follow-ups.");

        let action = |title: &str| {
            devledger_domain::next_actions::NextAction::create(
                &NextActionInput {
                    title: title.to_owned(),
                    ..NextActionInput::default()
                },
                at(1),
            )
            .unwrap()
        };
        s.open_actions = vec![action("one")];
        assert_eq!(project_summary(&s), "1 open next action");

        s.follow_ups = vec![summary("a", 1)];
        assert_eq!(project_summary(&s), "1 open next action · 1 open follow-up");

        s.open_actions.clear();
        s.follow_ups = (0..3).map(|n| summary("x", n)).collect();
        assert_eq!(project_summary(&s), "3 open follow-ups");
    }

    #[test]
    fn a_full_follow_up_list_is_reported_as_more_than_the_page_shows() {
        let mut s = stored();
        s.follow_ups = (0..=i64::try_from(MAX_LIST).unwrap())
            .map(|n| summary("x", n))
            .collect();
        assert_eq!(
            project_summary(&s),
            format!("more than {MAX_LIST} open follow-ups")
        );
        // Exactly MAX_LIST is a count, not "more than".
        s.follow_ups.pop();
        assert_eq!(project_summary(&s), format!("{MAX_LIST} open follow-ups"));
    }

    #[test]
    fn each_project_list_has_its_own_empty_text() {
        let all = [
            ProjectSection::FollowUps,
            ProjectSection::Notes,
            ProjectSection::Decisions,
            ProjectSection::Commits,
        ];
        let texts: BTreeSet<&str> = all.into_iter().map(project_empty_text).collect();
        assert_eq!(texts.len(), all.len());
        assert!(texts.iter().all(|t| t.contains("project")));
        assert!(project_follow_ups_more(None).is_none());
        assert!(
            project_follow_ups_more(Some(1))
                .unwrap()
                .contains("This project")
        );
    }

    #[test]
    fn captions_do_not_claim_a_reading_when_a_project_has_no_checkouts() {
        let c = checkout("/c");
        let statuses = [reading(&c, snapshot())];
        assert_eq!(project_live_label(0, &[], &time), "Live · nothing to read");
        assert_eq!(project_commits_label(0), "Live · nothing to read");
        assert_eq!(project_live_label(1, &statuses, &time), "Live · read T50");
        assert!(project_commits_label(1).contains("checkouts"));
    }

    // ---- names ----

    #[test]
    fn a_checkout_goes_by_its_repository_then_its_given_name_then_its_folder() {
        let repository = Repository::new_local(RepositoryName::new("moon").unwrap(), "", at(1));
        let names = HashMap::from([(repository.id, "moon".to_owned())]);
        let mut c = checkout("/home/me/code/the-folder");

        assert_eq!(checkout_label(&c, &names), "the-folder");
        c.display_name = Some("Pretty".to_owned());
        assert_eq!(checkout_label(&c, &names), "Pretty");
        c.repository_id = Some(repository.id);
        assert_eq!(checkout_label(&c, &names), "moon");
        c.repository_id = None;
        c.display_name = Some(String::new());
        assert_eq!(checkout_label(&c, &names), "the-folder");
    }

    // ---- attention ----

    #[test]
    fn only_checkouts_with_a_reason_are_listed_most_urgent_then_by_name() {
        let (clean, ahead, dirty, broken) = (
            checkout("/clean"),
            checkout("/Zed"),
            checkout("/alpha"),
            checkout("/broken"),
        );
        let mut s = stored();
        s.checkouts = vec![clean.clone(), ahead.clone(), dirty.clone(), broken.clone()];
        let mut ahead_snapshot = snapshot();
        ahead_snapshot.upstream = UpstreamState::Tracking {
            name: "origin/main".into(),
            ahead: 2,
            behind: 0,
        };
        let mut dirty_snapshot = snapshot();
        dirty_snapshot.working_tree.unstaged = 1;
        let statuses = [
            reading(&clean, snapshot()),
            reading(&ahead, ahead_snapshot),
            reading(&dirty, dirty_snapshot),
            CheckoutStatus {
                checkout_id: broken.id,
                observed_at: at(50),
                observation: CheckoutObservation::PathMissing,
            },
        ];

        let rows = attention_rows(&s, &statuses);

        let titles: Vec<&str> = rows.iter().map(|r| r.title.as_str()).collect();
        // The unreadable one first; then equal urgency by name, ignoring case.
        assert_eq!(titles, ["broken", "alpha", "Zed"]);
        assert_eq!(rows[0].severity, Severity::Problem);
        assert!(
            rows[0]
                .problem
                .as_deref()
                .unwrap()
                .contains("Folder not found")
        );
        assert!(rows[1].problem.is_none());
    }

    #[test]
    fn a_row_names_the_branch_and_each_active_project_once() {
        let repository = Repository::new_local(RepositoryName::new("moon").unwrap(), "", at(1));
        let mut c = checkout("/m");
        c.repository_id = Some(repository.id);
        let (b, a) = (
            Project::new(ProjectName::new("Beta").unwrap(), "", at(1)),
            Project::new(ProjectName::new("Alpha").unwrap(), "", at(1)),
        );
        let mut s = stored();
        s.links = [&b, &a, &a]
            .into_iter()
            .map(|p| ProjectRepositoryLink {
                project_id: p.id,
                repository_id: repository.id,
                role: None,
                position: 0,
            })
            .collect();
        s.projects = vec![b, a];
        s.repositories = vec![repository];
        s.checkouts = vec![c.clone()];
        let mut dirty = snapshot();
        dirty.working_tree.untracked = 1;

        let rows = attention_rows(&s, &[reading(&c, dirty)]);

        assert_eq!(rows[0].title, "moon");
        assert_eq!(rows[0].context, "main · Alpha, Beta");
    }

    #[test]
    fn a_row_takes_its_urgency_from_its_most_urgent_reason_and_lists_that_first() {
        let c = checkout("/mixed");
        let mut s = stored();
        s.checkouts = vec![c.clone()];
        let mut mixed = snapshot();
        mixed.upstream = UpstreamState::Tracking {
            name: "origin/main".into(),
            ahead: 1,
            behind: 0,
        };
        mixed.working_tree.conflicted = 1;

        let rows = attention_rows(&s, &[reading(&c, mixed)]);

        assert_eq!(rows[0].severity, Severity::Problem);
        assert_eq!(rows[0].badges[0].severity, Severity::Problem);
        assert_eq!(rows[0].badges[1].severity, Severity::Attention);
        assert_eq!(rows[0].badges[1].text, "1 commit ahead");
    }

    #[test]
    fn a_reading_of_a_checkout_that_is_no_longer_registered_is_ignored() {
        let gone = checkout("/gone");
        let mut dirty = snapshot();
        dirty.working_tree.staged = 1;
        assert!(attention_rows(&stored(), &[reading(&gone, dirty)]).is_empty());
    }

    #[test]
    fn every_concern_has_its_own_wording() {
        let text = concern_text;
        assert_eq!(text(Concern::Unreadable), "Cannot be read");
        assert_eq!(text(Concern::Conflicts { files: 1 }), "1 file in conflict");
        assert_eq!(text(Concern::Conflicts { files: 3 }), "3 files in conflict");
        assert_eq!(
            text(Concern::OperationInProgress(InProgressOperation::Rebase)),
            InProgressOperation::Rebase.label()
        );
        assert_eq!(
            text(Concern::Diverged {
                ahead: 2,
                behind: 3
            }),
            "Diverged: 2 ahead, 3 behind"
        );
        assert_eq!(text(Concern::Behind(1)), "1 commit behind");
        assert_eq!(text(Concern::Ahead(4)), "4 commits ahead");
        assert_eq!(text(Concern::UpstreamGone), "Upstream no longer exists");
        assert_eq!(text(Concern::DetachedHead), "Detached HEAD");
        assert_eq!(
            text(Concern::NoUpstream { has_remote: true }),
            "No upstream branch"
        );
        assert_eq!(
            text(Concern::NoUpstream { has_remote: false }),
            "No remote configured"
        );
    }

    #[test]
    fn uncommitted_changes_keep_a_count_per_kind_and_omit_the_empty_ones() {
        let uncommitted = |staged, unstaged, untracked| {
            concern_text(Concern::Uncommitted {
                staged,
                unstaged,
                untracked,
            })
        };
        assert_eq!(
            uncommitted(1, 2, 3),
            "Uncommitted: 1 staged, 2 unstaged, 3 untracked"
        );
        assert_eq!(uncommitted(0, 0, 4), "Uncommitted: 4 untracked");
        assert_eq!(uncommitted(2, 0, 0), "Uncommitted: 2 staged");
    }

    fn row(severity: Severity) -> AttentionRow {
        AttentionRow {
            checkout: LocalCheckoutId::generate(),
            title: "r".into(),
            context: String::new(),
            severity,
            badges: vec![],
            problem: None,
        }
    }

    #[test]
    fn the_summary_says_how_many_are_listed_and_how_many_have_a_problem() {
        assert_eq!(
            attention_summary(0, &[]),
            "No local repositories are registered."
        );
        assert_eq!(
            attention_summary(1, &[]),
            "Nothing needs attention in 1 checkout."
        );
        assert_eq!(
            attention_summary(12, &[]),
            "Nothing needs attention in 12 checkouts."
        );
        assert_eq!(
            attention_summary(12, &[row(Severity::Attention), row(Severity::Notice)]),
            "2 of 12 checkouts listed."
        );
        assert_eq!(
            attention_summary(3, &[row(Severity::Problem)]),
            "1 of 3 checkouts listed, 1 with a problem."
        );
    }

    #[test]
    fn the_live_label_names_the_latest_reading() {
        let c = checkout("/a");
        let mut early = reading(&c, snapshot());
        early.observed_at = at(10);
        let mut late = reading(&c, snapshot());
        late.observed_at = at(90);
        assert_eq!(live_label(&[early, late], &time), "Live · read T90");
        assert_eq!(live_label(&[], &time), "Live · not read yet");
    }

    // ---- cached GitHub data ----

    fn synced(at_ms: i64) -> RemoteSyncState {
        let mut state = RemoteSyncState::never(Provider::GitHub);
        state.outcome = devledger_application::ports::SyncOutcome::Complete;
        state.last_attempt_at = Some(at(at_ms));
        state.last_success_at = Some(at(at_ms));
        state.last_complete_at = Some(at(at_ms));
        state
    }

    #[test]
    fn github_data_is_labelled_cached_and_is_stale_only_after_a_day() {
        let state = synced(1_000);
        let just_fresh = at(1_000 + STALE_AFTER_MS);
        let old = at(1_000 + STALE_AFTER_MS + 1);

        let fresh = github_line(&state, true, &time, just_fresh);
        let aged = github_line(&state, true, &time, old);

        assert!(fresh.text.starts_with("Cached · Last refreshed T1000"));
        assert!(!fresh.warn);
        assert!(aged.warn);
        assert!(aged.text.contains("more than a day old"));
    }

    #[test]
    fn data_that_was_never_fetched_is_not_called_stale() {
        let never = RemoteSyncState::never(Provider::GitHub);
        let line = github_line(&never, false, &time, at(10 * STALE_AFTER_MS));
        assert!(!line.warn);
        assert!(!line.text.contains("a day old"));
        assert!(line.text.contains("Sign in to GitHub"));
    }

    #[test]
    fn a_failed_refresh_stays_a_warning_even_when_the_data_is_recent() {
        let mut state = synced(1_000);
        state.outcome = devledger_application::ports::SyncOutcome::Failed;
        let line = github_line(&state, true, &time, at(2_000));
        assert!(line.warn);
        assert!(!line.text.contains("a day old"));
    }

    // ---- stored lists ----

    fn action(w: &str, f: impl FnOnce(&mut NextActionInput)) -> NextAction {
        let mut input = NextActionInput {
            title: w.to_owned(),
            ..NextActionInput::default()
        };
        f(&mut input);
        NextAction::create(&input, at(7)).unwrap()
    }

    #[test]
    fn an_action_leads_to_its_decision_then_its_note_then_its_project_then_its_repository() {
        let (decision, entry) = (DecisionId::generate(), JournalEntryId::generate());
        let project = Project::new(ProjectName::new("P").unwrap(), "", at(1));
        let repository = Repository::new_local(RepositoryName::new("r").unwrap(), "", at(1));
        let all = NextAction {
            decision: Some(decision),
            journal_entry: Some(entry),
            project: Some(project.id),
            repository: Some(repository.id),
            ..action("all", |_| {})
        };
        assert_eq!(action_target(&all), Some(SearchTarget::Decision(decision)));
        let no_decision = NextAction {
            decision: None,
            ..all.clone()
        };
        assert_eq!(
            action_target(&no_decision),
            Some(SearchTarget::JournalEntry(entry))
        );
        let no_note = NextAction {
            journal_entry: None,
            ..no_decision
        };
        assert_eq!(
            action_target(&no_note),
            Some(SearchTarget::Project(project.id))
        );
        let only_repository = NextAction {
            project: None,
            ..no_note
        };
        assert_eq!(
            action_target(&only_repository),
            Some(SearchTarget::Repository(repository.id))
        );
        let nothing = NextAction {
            repository: None,
            ..only_repository
        };
        assert_eq!(action_target(&nothing), None);
    }

    #[test]
    fn the_action_list_is_cut_and_says_how_many_are_left_out() {
        let project = Project::new(ProjectName::new("Apollo").unwrap(), "", at(1));
        let mut s = stored();
        s.open_actions = (0..MAX_LIST + 3)
            .map(|n| {
                action(&format!("Do {n}"), |input| {
                    input.project = (n == 0).then_some(project.id);
                })
            })
            .collect();
        s.projects = vec![project];

        let shown = action_rows(&s, &time);

        assert_eq!(shown.rows.len(), MAX_LIST);
        assert_eq!(shown.hidden, Some(3));
        assert_eq!(shown.rows[0].title, "Do 0", "the stored order is kept");
        assert_eq!(shown.rows[0].detail, "Apollo · added T7");
        assert_eq!(shown.rows[1].detail, "added T7");
        assert_eq!(
            actions_more(shown.hidden).unwrap(),
            "3 more open actions not shown. Open a project to see all of its actions."
        );
    }

    #[test]
    fn a_list_that_fits_has_nothing_hidden() {
        let mut s = stored();
        s.open_actions = vec![action("One", |_| {})];
        let shown = action_rows(&s, &time);
        assert_eq!((shown.rows.len(), shown.hidden), (1, None));
        assert_eq!(actions_more(None), None);
    }

    fn summary(title: &str, updated: i64) -> EntrySummary {
        EntrySummary {
            id: JournalEntryId::generate(),
            title: EntryTitle::new(title).unwrap(),
            follow_up: FollowUp::Open,
            updated_at: at(updated),
        }
    }

    #[test]
    fn follow_ups_say_there_are_more_only_when_the_extra_one_was_read() {
        let mut s = stored();
        s.follow_ups = (0..MAX_LIST)
            .map(|n| summary(&format!("n{n}"), 5))
            .collect();
        let exact = follow_up_rows(&s, &time);
        assert_eq!((exact.rows.len(), exact.hidden), (MAX_LIST, None));

        s.follow_ups.push(summary("one too many", 5));
        let cut = follow_up_rows(&s, &time);
        assert_eq!(cut.rows.len(), MAX_LIST);
        assert!(cut.hidden.is_some());
        assert!(
            follow_ups_more(cut.hidden)
                .unwrap()
                .contains("more open follow-ups")
        );
        assert_eq!(cut.rows[0].detail, "changed T5");
        assert_eq!(
            cut.rows[0].target,
            Some(SearchTarget::JournalEntry(cut.rows[0].id))
        );
    }

    #[test]
    fn a_recent_decision_shows_its_number_project_status_and_time() {
        let project = Project::new(ProjectName::new("Apollo").unwrap(), "", at(1));
        let id = DecisionId::generate();
        let mut s = stored();
        s.recent_decisions = vec![RecentDecision {
            summary: DecisionSummary {
                id,
                project: project.id,
                number: DecisionNumber::new(7).unwrap(),
                title: DecisionTitle::new("Use SQLite").unwrap(),
                status: DecisionStatus::Accepted,
            },
            updated_at: at(42),
        }];
        s.projects = vec![project];

        let rows = recent_decision_rows(&s, &time);

        assert_eq!(rows[0].title, "ADR 7 · Use SQLite");
        assert_eq!(rows[0].detail, "Apollo · Accepted · changed T42");
        assert_eq!(rows[0].target, Some(SearchTarget::Decision(id)));
    }

    #[test]
    fn recent_notes_open_their_entry() {
        let mut s = stored();
        s.recent_entries = vec![summary("Found it", 9)];
        let rows = recent_note_rows(&s, &time);
        assert_eq!(rows[0].title, "Found it");
        assert_eq!(rows[0].target, Some(SearchTarget::JournalEntry(rows[0].id)));
    }

    // ---- commits ----

    #[test]
    fn a_commit_row_says_where_it_was_found() {
        let repository = Repository::new_local(RepositoryName::new("moon").unwrap(), "", at(1));
        let mut c = checkout("/m");
        c.repository_id = Some(repository.id);
        let mut s = stored();
        s.repositories = vec![repository];
        s.checkouts = vec![c.clone()];
        let found = RecentCommit {
            checkout: c.id,
            commit: CommitSummary {
                id: commit_id(0x0abc_def1),
                parents: vec![],
                author_name: "Ada".into(),
                authored_at: at(5),
                committed_at: at(6),
                subject: "Fix it".into(),
            },
        };
        let orphan = RecentCommit {
            checkout: LocalCheckoutId::generate(),
            ..found.clone()
        };

        let rows = commit_rows(&s, &[found, orphan], &time);

        assert_eq!(rows[0].subject, "Fix it");
        assert_eq!(rows[0].detail, "moon · Ada · 0000000 · T6");
        assert!(rows[1].detail.starts_with("unknown checkout"));
    }

    #[test]
    fn the_commit_note_mentions_only_what_went_wrong() {
        let clean = RecentCommits::default();
        assert_eq!(commits_note(&clean), None);
        let skipped = RecentCommits {
            skipped: 5,
            ..RecentCommits::default()
        };
        assert_eq!(
            commits_note(&skipped).unwrap(),
            "Recent commits: 5 checkouts left out to keep this page quick."
        );
        let both = RecentCommits {
            skipped: 1,
            failed: 2,
            ..RecentCommits::default()
        };
        assert_eq!(
            commits_note(&both).unwrap(),
            "Recent commits: 1 checkout left out to keep this page quick; \
             history of 2 checkouts could not be read."
        );
    }

    // ---- blank ----

    #[test]
    fn an_application_with_nothing_in_it_is_blank_and_anything_makes_it_not() {
        assert!(is_blank(&stored()));
        let mut with_checkout = stored();
        with_checkout.checkouts = vec![checkout("/a")];
        assert!(!is_blank(&with_checkout));
        let mut with_note = stored();
        with_note.recent_entries = vec![summary("n", 1)];
        assert!(!is_blank(&with_note));
        let mut with_action = stored();
        with_action.open_actions = vec![action("a", |_| {})];
        assert!(!is_blank(&with_action));
    }
}
