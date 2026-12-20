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
use devledger_application::ports::{RemoteSyncState, SearchTarget, SyncOutcome};
use devledger_application::status::{CheckoutObservation, CheckoutStatus};
use devledger_domain::common::Timestamp;
use devledger_domain::git::HeadState;
use devledger_domain::next_actions::{NextAction, NextActionId};
use devledger_domain::repositories::{LocalCheckout, LocalCheckoutId, RepositoryId};

use crate::decisions::status_label;
use crate::inventory::sync_line;
use crate::status_text::problem_message;
use crate::text::count;

/// How old the last complete GitHub refresh may be, when no automatic refresh
/// interval is set, before the data is called out of date.
pub const FRESH_WITHOUT_INTERVAL_MS: i64 = 60 * 60 * 1000;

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

pub(crate) fn repository_names(stored: &StoredOverview) -> HashMap<RepositoryId, String> {
    stored
        .repositories
        .iter()
        .map(|repository| (repository.id, repository.name.to_string()))
        .collect()
}

pub(crate) fn project_names(
    stored: &StoredOverview,
) -> HashMap<devledger_domain::projects::ProjectId, &str> {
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
            let in_projects = projects_of(stored, &projects, checkout);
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

/// The names of the active projects a checkout's repository belongs to.
pub(crate) fn projects_of<'a>(
    stored: &StoredOverview,
    projects: &HashMap<devledger_domain::projects::ProjectId, &'a str>,
    checkout: &LocalCheckout,
) -> BTreeSet<&'a str> {
    stored
        .links
        .iter()
        .filter(|link| Some(link.repository_id) == checkout.repository_id)
        .filter_map(|link| projects.get(&link.project_id).copied())
        .collect()
}

pub(crate) fn branch_text(observation: &CheckoutObservation) -> Option<String> {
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

/// How old the last complete refresh may be and still count as fresh: twice
/// the automatic interval, or an hour when there is no interval (`0`).
#[must_use]
pub fn fresh_limit_ms(interval_minutes: u32) -> i64 {
    if interval_minutes == 0 {
        FRESH_WITHOUT_INTERVAL_MS
    } else {
        i64::from(interval_minutes).saturating_mul(2 * 60 * 1000)
    }
}

/// How much the cached GitHub data can be trusted right now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GithubTone {
    /// The last refresh was complete and recent enough.
    Fresh,
    /// Never refreshed, incomplete, or old.
    Attention,
    /// The last attempt failed, GitHub asked to wait, or the person is signed out.
    Problem,
}

/// What the GitHub card says: the data is always provider data cached
/// locally, and the tone says whether it is current enough to rely on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GithubLine {
    pub text: String,
    /// The chip in the card header; always starts with `Cached`.
    pub chip: String,
    pub tone: GithubTone,
}

#[must_use]
pub fn github_line(
    state: &RemoteSyncState,
    signed_in: bool,
    interval_minutes: u32,
    time: Clock<'_>,
    now: Timestamp,
) -> GithubLine {
    let line = sync_line(state, signed_in, time, now);
    let limit = fresh_limit_ms(interval_minutes);
    let old = state
        .last_complete_at
        .is_none_or(|at| now.unix_millis().saturating_sub(at.unix_millis()) > limit);
    let waiting = state.wait_remaining(now).is_some();
    let attempted = state.last_attempt_at.is_some();
    let tone = if state.outcome == SyncOutcome::Failed || waiting || (!signed_in && attempted) {
        GithubTone::Problem
    } else if old || matches!(state.outcome, SyncOutcome::Partial | SyncOutcome::Truncated) {
        GithubTone::Attention
    } else {
        GithubTone::Fresh
    };
    let mut text = line.text;
    if old && state.last_complete_at.is_some() {
        let _ = write!(
            text,
            " Older than {}: refresh to bring it up to date.",
            limit_text(limit)
        );
    }
    let chip = match tone {
        GithubTone::Fresh => "Cached · fresh",
        GithubTone::Attention if old && state.last_complete_at.is_some() => "Cached · old",
        GithubTone::Attention
            if state.last_complete_at.is_none() && state.last_success_at.is_none() =>
        {
            "Cached · not refreshed"
        }
        GithubTone::Attention => "Cached · incomplete",
        GithubTone::Problem => "Cached · problem",
    };
    GithubLine {
        text,
        chip: chip.to_owned(),
        tone,
    }
}

fn limit_text(limit_ms: i64) -> String {
    let minutes = u32::try_from(limit_ms / 60_000).unwrap_or(u32::MAX);
    if minutes >= 120 && minutes % 60 == 0 {
        count(minutes / 60, "hour")
    } else {
        count(minutes, "minute")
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
    /// The repository (or checkout) it was found in: shown as a chip.
    pub place: String,
    /// Author, short hash and time, preceded by the projects the repository
    /// belongs to when the page asked for them.
    pub detail: String,
}

/// The rows for `commits`. `with_projects` adds the names of the active
/// projects each repository belongs to; a project's own page leaves them
/// out, since they would all say the same.
#[must_use]
pub fn commit_rows(
    stored: &StoredOverview,
    commits: &[RecentCommit],
    time: Clock<'_>,
    with_projects: bool,
) -> Vec<CommitRow> {
    let checkouts: HashMap<LocalCheckoutId, &LocalCheckout> =
        stored.checkouts.iter().map(|c| (c.id, c)).collect();
    let names = repository_names(stored);
    let projects = project_names(stored);
    commits
        .iter()
        .map(|found| {
            let checkout = checkouts.get(&found.checkout);
            let place = checkout.map_or_else(
                || "unknown checkout".to_owned(),
                |c| checkout_label(c, &names),
            );
            let in_projects = checkout
                .filter(|_| with_projects)
                .map(|c| projects_of(stored, &projects, c))
                .unwrap_or_default();
            let commit = &found.commit;
            let mut parts = Vec::new();
            if !in_projects.is_empty() {
                parts.push(in_projects.into_iter().collect::<Vec<_>>().join(", "));
            }
            parts.push(commit.author_name.clone());
            parts.push(commit.id.short().to_owned());
            parts.push(time(commit.committed_at));
            CommitRow {
                checkout: found.checkout,
                subject: commit.subject.clone(),
                place,
                detail: parts.join(" · "),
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
    if result.excluded > 0 {
        parts.push(format!(
            "{} not shown by your choice",
            count(
                u32::try_from(result.excluded).unwrap_or(u32::MAX),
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

/// The caption over a project's recent commits, with the numbers the
/// Overview's "Show…" menu chose (the project page has no menu of its own).
#[must_use]
pub fn project_commits_caption(
    checkouts: usize,
    settings: &devledger_application::overview::RecentCommitSettings,
) -> String {
    let label = project_commits_label(checkouts);
    if checkouts == 0 {
        return label.to_owned();
    }
    format!(
        "{label} · newest {}, up to {} from each repository",
        count(
            u32::try_from(settings.total()).unwrap_or(u32::MAX),
            "commit"
        ),
        settings.per_checkout()
    )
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

// ---- the summary strip -------------------------------------------------------

/// How a summary tile is coloured: what the number means, not how big it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    /// Nothing to do.
    Good,
    /// Unfinished work.
    Warn,
    /// Something is wrong.
    Bad,
    /// A count of things waiting, neither good nor bad.
    Info,
    /// Not known yet.
    Pending,
}

impl Tone {
    /// The style class that colours the tile.
    #[must_use]
    pub const fn class(self) -> &'static str {
        match self {
            Self::Good => "tone-good",
            Self::Warn => "tone-warn",
            Self::Bad => "tone-bad",
            Self::Info => "tone-info",
            Self::Pending => "tone-pending",
        }
    }
}

/// One number at the top of the Overview.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tile {
    pub label: &'static str,
    pub value: String,
    pub note: String,
    pub tone: Tone,
}

/// The three tiles above the page: checkouts needing attention (from the live
/// reading, `None` while it is still running), open next actions and open
/// follow-ups (both from DevLedger's own data, so always known).
#[must_use]
pub fn summary_tiles(stored: &StoredOverview, attention: Option<&[AttentionRow]>) -> Vec<Tile> {
    let checkouts = u32::try_from(stored.checkouts.len()).unwrap_or(u32::MAX);
    let first = match attention {
        None | Some([]) if checkouts == 0 => Tile {
            label: "Needs attention",
            value: "0".to_owned(),
            note: "No local repositories".to_owned(),
            tone: Tone::Pending,
        },
        None => Tile {
            label: "Needs attention",
            value: "…".to_owned(),
            note: format!("Reading {}", count(checkouts, "checkout")),
            tone: Tone::Pending,
        },
        Some([]) => Tile {
            label: "Needs attention",
            value: "0".to_owned(),
            note: format!("All {} clear", count(checkouts, "checkout")),
            tone: Tone::Good,
        },
        Some(rows) => {
            let worst = rows.iter().map(|row| row.severity).max();
            Tile {
                label: "Needs attention",
                value: rows.len().to_string(),
                note: format!("of {}", count(checkouts, "checkout")),
                tone: match worst {
                    Some(Severity::Problem) => Tone::Bad,
                    Some(Severity::Attention) => Tone::Warn,
                    _ => Tone::Info,
                },
            }
        }
    };

    let actions = stored.open_actions.len();
    let second = Tile {
        label: "Open next actions",
        value: actions.to_string(),
        note: if actions == 0 {
            "Nothing waiting".to_owned()
        } else {
            "waiting to be done".to_owned()
        },
        tone: if actions == 0 { Tone::Good } else { Tone::Info },
    };

    // The store reads one more than the page lists, so a full list is "8+".
    let follow_ups = stored.follow_ups.len();
    let more = follow_ups > MAX_LIST;
    let third = Tile {
        label: "Journal follow-ups",
        value: if more {
            format!("{MAX_LIST}+")
        } else {
            follow_ups.to_string()
        },
        note: if follow_ups == 0 {
            "Nothing waiting".to_owned()
        } else {
            "notes to come back to".to_owned()
        },
        tone: if follow_ups == 0 {
            Tone::Good
        } else {
            Tone::Info
        },
    };
    vec![first, second, third]
}

/// The line under the page title.
#[must_use]
pub fn page_subtitle(stored: &StoredOverview) -> String {
    let projects = stored
        .projects
        .iter()
        .filter(|project| !project.is_archived())
        .count();
    let projects = u32::try_from(projects).unwrap_or(u32::MAX);
    let checkouts = u32::try_from(stored.checkouts.len()).unwrap_or(u32::MAX);
    let repositories = if checkouts == 1 {
        "1 local repository".to_owned()
    } else {
        format!("{checkouts} local repositories")
    };
    format!("{} · {repositories}", count(projects, "project"))
}

/// A caption such as `Live · read 12/09/26 15:25` split into the short label
/// for a chip (`Live`) and the rest (`read 12/09/26 15:25`).
#[must_use]
pub fn split_caption(caption: &str) -> (&str, Option<&str>) {
    match caption.split_once(" · ") {
        Some((chip, rest)) => (chip, Some(rest)),
        None => (caption, None),
    }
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
        let settings = devledger_application::overview::RecentCommitSettings::default();
        assert_eq!(
            project_commits_caption(0, &settings),
            "Live · nothing to read"
        );
        assert_eq!(
            project_commits_caption(2, &settings),
            "Live · read from this project's local checkouts · newest 12 commits, \
             up to 3 from each repository"
        );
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

    const MIN: i64 = 60_000;

    fn line(state: &RemoteSyncState, signed_in: bool, interval: u32, now: i64) -> GithubLine {
        github_line(state, signed_in, interval, &time, at(now))
    }

    #[test]
    fn the_limit_is_twice_the_interval_or_an_hour_without_one() {
        assert_eq!(fresh_limit_ms(0), 60 * MIN);
        assert_eq!(fresh_limit_ms(15), 30 * MIN);
        assert_eq!(fresh_limit_ms(60), 120 * MIN);
    }

    #[test]
    fn a_complete_recent_refresh_is_fresh_and_exactly_at_the_limit_still_is() {
        let state = synced(1_000);
        let fresh = line(&state, true, 0, 1_000 + 60 * MIN);
        assert_eq!(fresh.tone, GithubTone::Fresh);
        assert_eq!(fresh.chip, "Cached · fresh");
        assert!(fresh.text.starts_with("Last refreshed T1000"));
        let old = line(&state, true, 0, 1_000 + 60 * MIN + 1);
        assert_eq!(old.tone, GithubTone::Attention);
        assert_eq!(old.chip, "Cached · old");
        assert!(old.text.contains("Older than 60 minutes"));
    }

    #[test]
    fn the_interval_moves_the_limit() {
        let state = synced(0);
        assert_eq!(line(&state, true, 30, 59 * MIN).tone, GithubTone::Fresh);
        assert_eq!(line(&state, true, 30, 61 * MIN).tone, GithubTone::Attention);
        assert!(
            line(&state, true, 60, 121 * MIN)
                .text
                .contains("Older than 2 hours")
        );
    }

    #[test]
    fn data_that_was_never_fetched_needs_attention_but_is_not_a_problem() {
        let never = RemoteSyncState::never(Provider::GitHub);
        let signed_out = line(&never, false, 0, 10_000 * MIN);
        assert_eq!(signed_out.tone, GithubTone::Attention);
        assert_eq!(signed_out.chip, "Cached · not refreshed");
        assert!(signed_out.text.contains("Sign in to GitHub"));
        assert!(!signed_out.text.contains("Older than"));
        assert_eq!(line(&never, true, 0, 0).tone, GithubTone::Attention);
    }

    #[test]
    fn a_failed_refresh_is_a_problem_even_when_the_data_is_recent() {
        let mut state = synced(1_000);
        state.outcome = SyncOutcome::Failed;
        let result = line(&state, true, 0, 2_000);
        assert_eq!(result.tone, GithubTone::Problem);
        assert_eq!(result.chip, "Cached · problem");
    }

    #[test]
    fn a_rate_limit_wait_is_a_problem_until_it_passes() {
        let mut state = synced(0);
        state.retry_not_before = Some(at(10 * MIN));
        assert_eq!(line(&state, true, 0, 5 * MIN).tone, GithubTone::Problem);
        assert_eq!(line(&state, true, 0, 10 * MIN).tone, GithubTone::Fresh);
    }

    #[test]
    fn being_signed_out_after_a_refresh_is_a_problem() {
        let state = synced(1_000);
        let result = line(&state, false, 0, 2_000);
        assert_eq!(result.tone, GithubTone::Problem);
        assert!(result.text.contains("Signed out"));
    }

    #[test]
    fn an_incomplete_refresh_needs_attention_however_recent() {
        let mut state = synced(1_000);
        state.outcome = SyncOutcome::Partial;
        assert_eq!(line(&state, true, 0, 2_000).tone, GithubTone::Attention);
        state.outcome = SyncOutcome::Truncated;
        let result = line(&state, true, 0, 2_000);
        assert_eq!(result.tone, GithubTone::Attention);
        assert_eq!(result.chip, "Cached · incomplete");
    }

    #[test]
    fn age_counts_from_the_last_complete_refresh_not_the_last_partial_one() {
        let mut state = synced(0);
        state.outcome = SyncOutcome::Partial;
        state.last_success_at = Some(at(100 * MIN));
        let result = line(&state, true, 0, 101 * MIN);
        assert_eq!(result.chip, "Cached · old");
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

        let rows = commit_rows(&s, &[found, orphan], &time, true);

        assert_eq!(rows[0].subject, "Fix it");
        assert_eq!(rows[0].place, "moon");
        assert_eq!(rows[0].detail, "Ada · 0000000 · T6");
        assert_eq!(rows[1].place, "unknown checkout");
    }

    fn found_in(checkout: &LocalCheckout) -> RecentCommit {
        RecentCommit {
            checkout: checkout.id,
            commit: CommitSummary {
                id: commit_id(0x0abc_def1),
                parents: vec![],
                author_name: "Ada".into(),
                authored_at: at(5),
                committed_at: at(6),
                subject: "Fix it".into(),
            },
        }
    }

    #[test]
    fn a_commit_row_names_the_projects_of_its_repository_only_when_asked() {
        let repository = Repository::new_local(RepositoryName::new("moon").unwrap(), "", at(1));
        let mut c = checkout("/m");
        c.repository_id = Some(repository.id);
        let (zeta, alpha) = (
            Project::new(ProjectName::new("Zeta").unwrap(), "", at(1)),
            Project::new(ProjectName::new("Alpha").unwrap(), "", at(1)),
        );
        let mut s = stored();
        let link = |project: &Project, position| ProjectRepositoryLink {
            project_id: project.id,
            repository_id: repository.id,
            role: None,
            position,
        };
        s.links = vec![link(&zeta, 0), link(&alpha, 1)];
        s.projects = vec![zeta, alpha];
        s.repositories = vec![repository];
        s.checkouts = vec![c.clone()];

        let global = commit_rows(&s, &[found_in(&c)], &time, true);
        assert_eq!(global[0].detail, "Alpha, Zeta · Ada · 0000000 · T6");
        let in_a_project = commit_rows(&s, &[found_in(&c)], &time, false);
        assert_eq!(in_a_project[0].detail, "Ada · 0000000 · T6");
        assert_eq!(in_a_project[0].place, "moon", "the chip stays either way");
    }

    #[test]
    fn a_repository_in_no_project_adds_nothing_to_its_commit_row() {
        let c = checkout("/lonely");
        let mut s = stored();
        s.checkouts = vec![c.clone()];
        let rows = commit_rows(&s, &[found_in(&c)], &time, true);
        assert_eq!(rows[0].detail, "Ada · 0000000 · T6");
        assert_eq!(rows[0].place, "lonely");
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

    #[test]
    fn the_commit_note_says_what_the_persons_own_choice_left_out() {
        let chosen = RecentCommits {
            excluded: 1,
            ..RecentCommits::default()
        };
        assert_eq!(
            commits_note(&chosen).unwrap(),
            "Recent commits: 1 checkout not shown by your choice."
        );
        let all = RecentCommits {
            excluded: 4,
            skipped: 2,
            failed: 1,
            ..RecentCommits::default()
        };
        assert_eq!(
            commits_note(&all).unwrap(),
            "Recent commits: 2 checkouts left out to keep this page quick; \
             4 checkouts not shown by your choice; \
             history of 1 checkout could not be read."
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

    // ---- the summary strip ----

    fn attention_row(severity: Severity) -> AttentionRow {
        AttentionRow {
            checkout: checkout("/x").id,
            title: "x".to_owned(),
            context: String::new(),
            severity,
            badges: vec![],
            problem: None,
        }
    }

    #[test]
    fn the_attention_tile_is_coloured_by_the_worst_thing_it_counts() {
        let mut s = stored();
        s.checkouts = vec![checkout("/a"), checkout("/b"), checkout("/c")];
        let tone = |rows: &[AttentionRow]| summary_tiles(&s, Some(rows))[0].tone;
        assert_eq!(tone(&[]), Tone::Good);
        assert_eq!(tone(&[attention_row(Severity::Notice)]), Tone::Info);
        assert_eq!(
            tone(&[
                attention_row(Severity::Notice),
                attention_row(Severity::Attention)
            ]),
            Tone::Warn
        );
        // The worst one wins wherever it is in the list.
        assert_eq!(
            tone(&[
                attention_row(Severity::Problem),
                attention_row(Severity::Notice)
            ]),
            Tone::Bad
        );
        assert_eq!(
            tone(&[
                attention_row(Severity::Notice),
                attention_row(Severity::Problem)
            ]),
            Tone::Bad
        );
        let tile = &summary_tiles(&s, Some(&[attention_row(Severity::Attention)]))[0];
        assert_eq!(
            (tile.value.as_str(), tile.note.as_str()),
            ("1", "of 3 checkouts")
        );
    }

    #[test]
    fn the_attention_tile_is_unknown_while_reading_and_never_claims_all_clear_without_checkouts() {
        let mut s = stored();
        s.checkouts = vec![checkout("/a")];
        let reading = &summary_tiles(&s, None)[0];
        assert_eq!((reading.value.as_str(), reading.tone), ("…", Tone::Pending));
        assert_eq!(reading.note, "Reading 1 checkout");
        let clear = &summary_tiles(&s, Some(&[]))[0];
        assert_eq!(
            (clear.tone, clear.note.as_str()),
            (Tone::Good, "All 1 checkout clear")
        );

        s.checkouts.clear();
        for attention in [None, Some(&[][..])] {
            let none = &summary_tiles(&s, attention)[0];
            assert_eq!(none.tone, Tone::Pending);
            assert_eq!(none.note, "No local repositories");
        }
    }

    #[test]
    fn the_stored_tiles_count_exactly_and_cap_follow_ups_where_the_store_does() {
        let mut s = stored();
        let tiles = summary_tiles(&s, Some(&[]));
        assert_eq!(tiles[1].value, "0");
        assert_eq!(tiles[1].tone, Tone::Good);
        assert_eq!(tiles[2].value, "0");
        assert_eq!(tiles[2].tone, Tone::Good);

        s.open_actions = (0..11).map(|n| action(&format!("a{n}"), |_| {})).collect();
        s.follow_ups = (0..MAX_LIST)
            .map(|n| summary("f", i64::try_from(n).unwrap()))
            .collect();
        let tiles = summary_tiles(&s, Some(&[]));
        assert_eq!((tiles[1].value.as_str(), tiles[1].tone), ("11", Tone::Info));
        assert_eq!(tiles[2].value, MAX_LIST.to_string());

        s.follow_ups.push(summary("one more", 99));
        assert_eq!(
            summary_tiles(&s, Some(&[]))[2].value,
            format!("{MAX_LIST}+")
        );
    }

    #[test]
    fn every_tone_has_its_own_style_class() {
        let classes: std::collections::BTreeSet<_> =
            [Tone::Good, Tone::Warn, Tone::Bad, Tone::Info, Tone::Pending]
                .into_iter()
                .map(Tone::class)
                .collect();
        assert_eq!(classes.len(), 5);
    }

    #[test]
    fn the_page_subtitle_counts_active_projects_and_checkouts() {
        let mut s = stored();
        assert_eq!(page_subtitle(&s), "0 projects · 0 local repositories");
        s.checkouts = vec![checkout("/a")];
        assert_eq!(page_subtitle(&s), "0 projects · 1 local repository");
    }

    #[test]
    fn a_caption_splits_into_a_chip_and_the_rest() {
        assert_eq!(split_caption("Stored here"), ("Stored here", None));
        assert_eq!(
            split_caption("Live · read 12/09/26 15:25"),
            ("Live", Some("read 12/09/26 15:25"))
        );
        assert_eq!(
            split_caption("Stored here · entries naming this project · or more"),
            ("Stored here", Some("entries naming this project · or more"))
        );
    }
}
