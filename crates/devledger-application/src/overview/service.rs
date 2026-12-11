use std::collections::HashSet;
use std::fmt;
use std::path::PathBuf;
use std::sync::Arc;

use devledger_domain::common::Timestamp;
use devledger_domain::git::{CommitSummary, HeadState};
use devledger_domain::next_actions::NextAction;
use devledger_domain::projects::{Project, ProjectId, ProjectRepositoryLink};
use devledger_domain::repositories::{LocalCheckout, LocalCheckoutId, Provider, Repository};
use tokio::sync::Semaphore;
use tokio::task::JoinSet;

use super::settings::{RecentCommitSettings, choose_sources};
use crate::error::{ApplicationError, ApplicationResult};
use crate::history::HistoryService;
use crate::ports::{
    ActionScope, ArchiveFilter, CheckoutStore, Clock, DecisionStore, EntrySummary,
    HistorySelection, JournalStore, NextActionStore, ProjectLinkStore, ProjectStore,
    RecentDecision, RemoteInventoryStore, RemoteSyncState, RepositoryStore,
};
use crate::status::{CheckoutObservation, CheckoutStatus};

/// Open follow-ups the Overview lists. One more is read, so the page can say
/// that there are others without counting the whole journal.
pub const MAX_LIST: usize = 8;
/// Recent notes and decisions the Overview lists.
pub const RECENT_LIST: usize = 5;
/// Checkouts asked for recent commits. Each costs a Git process, so the
/// number is bounded however many checkouts are registered.
pub const MAX_COMMIT_SOURCES: usize = 40;
/// Git processes running at once for recent commits.
const COMMIT_CONCURRENCY: usize = 4;

/// Everything the Overview shows that is read from DevLedger's own storage.
/// None of it needs Git or the network, so it is available at once and
/// offline.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredOverview {
    pub generated_at: Timestamp,
    /// Active and archived projects (archived ones only name old items).
    pub projects: Vec<Project>,
    pub repositories: Vec<Repository>,
    pub checkouts: Vec<LocalCheckout>,
    /// Links of *active* projects only.
    pub links: Vec<ProjectRepositoryLink>,
    /// Every open next action, oldest first.
    pub open_actions: Vec<NextAction>,
    /// At most [`MAX_LIST`] + 1, newest change first.
    pub follow_ups: Vec<EntrySummary>,
    pub recent_entries: Vec<EntrySummary>,
    pub recent_decisions: Vec<RecentDecision>,
    /// What the last GitHub refresh left behind: cached, never live.
    pub sync: RemoteSyncState,
}

/// A commit and where it was found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecentCommit {
    pub checkout: LocalCheckoutId,
    pub commit: CommitSummary,
}

/// What reading recent history across checkouts produced.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct RecentCommits {
    /// Newest first, at most the total in the settings.
    pub commits: Vec<RecentCommit>,
    /// Checkouts whose history was read successfully.
    pub read: usize,
    /// Checkouts left out because of [`MAX_COMMIT_SOURCES`].
    pub skipped: usize,
    /// Readable checkouts the person's own choice leaves out.
    pub excluded: usize,
    /// Checkouts whose history could not be read.
    pub failed: usize,
}

/// Gathers what the Overview shows.
#[derive(Clone)]
pub struct OverviewService {
    projects: Arc<dyn ProjectStore>,
    links: Arc<dyn ProjectLinkStore>,
    repositories: Arc<dyn RepositoryStore>,
    checkouts: Arc<dyn CheckoutStore>,
    journal: Arc<dyn JournalStore>,
    decisions: Arc<dyn DecisionStore>,
    actions: Arc<dyn NextActionStore>,
    remote: Arc<dyn RemoteInventoryStore>,
    history: HistoryService,
    clock: Arc<dyn Clock>,
}

impl fmt::Debug for OverviewService {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("OverviewService").finish_non_exhaustive()
    }
}

impl OverviewService {
    #[must_use]
    #[allow(clippy::too_many_arguments)] // one store per kind of thing it summarises
    pub fn new(
        projects: Arc<dyn ProjectStore>,
        links: Arc<dyn ProjectLinkStore>,
        repositories: Arc<dyn RepositoryStore>,
        checkouts: Arc<dyn CheckoutStore>,
        journal: Arc<dyn JournalStore>,
        decisions: Arc<dyn DecisionStore>,
        actions: Arc<dyn NextActionStore>,
        remote: Arc<dyn RemoteInventoryStore>,
        history: HistoryService,
        clock: Arc<dyn Clock>,
    ) -> Self {
        Self {
            projects,
            links,
            repositories,
            checkouts,
            journal,
            decisions,
            actions,
            remote,
            history,
            clock,
        }
    }

    /// Reads the stored part of the Overview. Synchronous SQLite work: run it
    /// off the GTK thread.
    pub fn stored(&self) -> ApplicationResult<StoredOverview> {
        let projects = self
            .projects
            .list_projects(ArchiveFilter::IncludeArchived)?;
        let mut links = Vec::new();
        for project in projects.iter().filter(|p| p.archived_at.is_none()) {
            links.extend(self.links.list_links_for_project(project.id)?);
        }
        let open_actions = self
            .actions
            .list_actions(ActionScope::All)?
            .into_iter()
            .filter(|action| action.completed_at.is_none())
            .collect();
        Ok(StoredOverview {
            generated_at: self.clock.now(),
            projects,
            repositories: self.repositories.list_repositories()?,
            checkouts: self.checkouts.list_checkouts()?,
            links,
            open_actions,
            follow_ups: self.journal.list_open_follow_ups(MAX_LIST + 1)?,
            recent_entries: self.journal.list_recent_entries(RECENT_LIST)?,
            recent_decisions: self.decisions.list_recent_decisions(RECENT_LIST)?,
            sync: self.remote.load_sync_state(Provider::GitHub)?,
        })
    }

    /// The stored part of one project's Overview, in the same shape as
    /// [`stored`](Self::stored) so the same rules and wording apply.
    ///
    /// Only what belongs to the project is read: its own link rows, the
    /// repositories and checkouts behind them, its open actions, the notes
    /// that name it or one of its repositories, and its decisions. Archived
    /// projects have an Overview too. Fails with `NotFound` if the project
    /// does not exist. Synchronous SQLite work: run it off the GTK thread.
    pub fn stored_for_project(&self, project: ProjectId) -> ApplicationResult<StoredOverview> {
        let project = self
            .projects
            .get_project(project)?
            .ok_or(ApplicationError::NotFound { entity: "project" })?;
        let links = self.links.list_links_for_project(project.id)?;
        let linked: HashSet<_> = links.iter().map(|link| link.repository_id).collect();
        let repositories = self
            .repositories
            .list_repositories()?
            .into_iter()
            .filter(|repository| linked.contains(&repository.id))
            .collect();
        let checkouts = self
            .checkouts
            .list_checkouts()?
            .into_iter()
            .filter(|checkout| {
                checkout
                    .repository_id
                    .is_some_and(|id| linked.contains(&id))
            })
            .collect();
        let open_actions = self
            .actions
            .list_actions(ActionScope::Project(project.id))?
            .into_iter()
            .filter(|action| action.completed_at.is_none())
            .collect();
        Ok(StoredOverview {
            generated_at: self.clock.now(),
            follow_ups: self
                .journal
                .list_open_follow_ups_in_project(project.id, MAX_LIST + 1)?,
            recent_entries: self
                .journal
                .list_recent_entries_in_project(project.id, RECENT_LIST)?,
            recent_decisions: self
                .decisions
                .list_recent_decisions_in_project(project.id, RECENT_LIST)?,
            projects: vec![project],
            repositories,
            checkouts,
            links,
            open_actions,
            sync: self.remote.load_sync_state(Provider::GitHub)?,
        })
    }

    /// The newest commits across the checkouts `statuses` read successfully.
    ///
    /// Only the checkouts the settings include are asked. Those of
    /// repositories that belong to an active project come first, then the
    /// rest, up to [`MAX_COMMIT_SOURCES`]. A checkout whose history cannot be
    /// read is counted, never fatal. Dropping the future cancels the Git
    /// processes it started.
    pub async fn recent_commits(
        &self,
        stored: &StoredOverview,
        statuses: &[CheckoutStatus],
        settings: &RecentCommitSettings,
    ) -> RecentCommits {
        let chosen = choose_sources(commit_sources(stored, statuses), settings.sources());
        let skipped = chosen.included.len().saturating_sub(MAX_COMMIT_SOURCES);
        let (per_checkout, total) = (settings.per_checkout(), settings.total());
        let permits = Arc::new(Semaphore::new(COMMIT_CONCURRENCY));
        let mut tasks = JoinSet::new();
        for (checkout, path) in chosen.included.into_iter().take(MAX_COMMIT_SOURCES) {
            let (history, permits) = (self.history.clone(), Arc::clone(&permits));
            tasks.spawn(async move {
                let _permit = permits.acquire_owned().await.ok()?;
                let page = history
                    .page(
                        &path,
                        HistorySelection::AllRefs { include_head: true },
                        0,
                        per_checkout,
                    )
                    .await;
                Some((checkout, page))
            });
        }

        let mut result = RecentCommits {
            skipped,
            excluded: chosen.excluded,
            ..RecentCommits::default()
        };
        while let Some(joined) = tasks.join_next().await {
            match joined {
                Ok(Some((checkout, Ok(page)))) => {
                    result.read += 1;
                    result.commits.extend(
                        page.commits
                            .into_iter()
                            .map(|commit| RecentCommit { checkout, commit }),
                    );
                }
                Ok(Some((_, Err(error)))) => {
                    tracing::debug!(%error, "recent commits unavailable for a checkout");
                    result.failed += 1;
                }
                Ok(None) => result.failed += 1,
                Err(error) => {
                    tracing::error!(%error, "recent commits task failed");
                    result.failed += 1;
                }
            }
        }
        result.commits.sort_by(|a, b| {
            b.commit
                .committed_at
                .cmp(&a.commit.committed_at)
                .then_with(|| a.commit.id.to_string().cmp(&b.commit.id.to_string()))
        });
        result.commits.truncate(total);
        result
    }
}

/// The checkouts worth asking for history, in the order to ask: only those
/// read successfully and holding at least one commit; those whose repository
/// belongs to an active project first.
pub(super) fn commit_sources(
    stored: &StoredOverview,
    statuses: &[CheckoutStatus],
) -> Vec<(LocalCheckoutId, PathBuf)> {
    let in_project: HashSet<_> = stored.links.iter().map(|link| link.repository_id).collect();
    let readable: HashSet<LocalCheckoutId> = statuses
        .iter()
        .filter(|status| match &status.observation {
            CheckoutObservation::Snapshot(snapshot) => {
                !matches!(snapshot.head, HeadState::Unborn { .. })
            }
            _ => false,
        })
        .map(|status| status.checkout_id)
        .collect();
    let wanted = |checkout: &&LocalCheckout| readable.contains(&checkout.id);
    let belongs = |checkout: &&LocalCheckout| {
        checkout
            .repository_id
            .is_some_and(|id| in_project.contains(&id))
    };
    let first = stored.checkouts.iter().filter(wanted).filter(belongs);
    let rest = stored
        .checkouts
        .iter()
        .filter(wanted)
        .filter(|checkout| !belongs(checkout));
    first
        .chain(rest)
        .map(|checkout| (checkout.id, checkout.path.clone()))
        .collect()
}
