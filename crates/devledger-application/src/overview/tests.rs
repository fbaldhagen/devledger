use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::Ordering;

use devledger_domain::common::Timestamp;
use devledger_domain::git::{
    CommitId, CommitSummary, GitRemote, HeadState, InProgressOperation, RepositorySnapshot,
    UpstreamState, WorkingTreeStatus,
};
use devledger_domain::journal::{EntryInput, FollowUp, JournalEntry};
use devledger_domain::next_actions::{ActionStatus, NextActionInput};
use devledger_domain::projects::{Project, ProjectName, ProjectRepositoryLink};
use devledger_domain::repositories::{LocalCheckout, LocalCheckoutId, Repository, RepositoryName};

use super::service::commit_sources;
use super::*;
use crate::history::HistoryService;
use crate::next_actions::NextActionService;
use crate::ports::{
    CheckoutStore, GitError, JournalStore, ProjectLinkStore, ProjectStore, RepositoryStore,
};
use crate::status::{CheckoutObservation, CheckoutStatus};
use crate::testing::{FakeHistory, InMemoryStore, ManualClock};

fn at(ms: i64) -> Timestamp {
    Timestamp::from_unix_millis(ms)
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
        remotes: vec![GitRemote {
            name: "origin".into(),
            fetch_url: Some("https://github.com/o/r.git".into()),
            push_url: None,
        }],
        is_shallow: false,
    }
}

fn observe(snapshot: RepositorySnapshot) -> CheckoutObservation {
    CheckoutObservation::Snapshot(Box::new(snapshot))
}

fn tracking(ahead: u32, behind: u32) -> UpstreamState {
    UpstreamState::Tracking {
        name: "origin/main".into(),
        ahead,
        behind,
    }
}

// ---- attention: pure rules ----------------------------------------------

#[test]
fn anything_that_is_not_a_reading_is_a_problem() {
    for observation in [
        CheckoutObservation::PathMissing,
        CheckoutObservation::NotARepository,
        CheckoutObservation::Inaccessible,
        CheckoutObservation::GitFailed(GitError::Failed { code: Some(128) }),
    ] {
        let found = concerns(&observation);
        assert_eq!(found, vec![Concern::Unreadable]);
        assert_eq!(found[0].severity(), Severity::Problem);
    }
}

#[test]
fn a_clean_branch_in_step_with_its_upstream_has_nothing_to_report() {
    assert!(concerns(&observe(snapshot())).is_empty());
}

#[test]
fn each_relationship_to_the_upstream_has_its_own_concern() {
    let case = |upstream: UpstreamState| {
        let mut s = snapshot();
        s.upstream = upstream;
        concerns(&observe(s))
    };
    assert_eq!(case(tracking(2, 0)), vec![Concern::Ahead(2)]);
    assert_eq!(case(tracking(0, 3)), vec![Concern::Behind(3)]);
    assert_eq!(
        case(tracking(2, 3)),
        vec![Concern::Diverged {
            ahead: 2,
            behind: 3
        }]
    );
    assert_eq!(
        case(UpstreamState::Gone {
            name: "origin/main".into()
        }),
        vec![Concern::UpstreamGone]
    );
}

#[test]
fn uncommitted_changes_and_unpushed_commits_are_reported_separately() {
    let mut s = snapshot();
    s.upstream = tracking(1, 0);
    s.working_tree = WorkingTreeStatus {
        staged: 1,
        unstaged: 2,
        untracked: 3,
        conflicted: 0,
    };
    let found = concerns(&observe(s));
    assert_eq!(found.len(), 2);
    assert!(found.contains(&Concern::Ahead(1)));
    // Each kind keeps its own count; nothing is summed into one number.
    assert!(found.contains(&Concern::Uncommitted {
        staged: 1,
        unstaged: 2,
        untracked: 3
    }));
}

#[test]
fn a_dirty_tree_alone_is_not_reported_as_ahead_or_diverged() {
    let mut s = snapshot();
    s.working_tree.untracked = 1;
    assert_eq!(
        concerns(&observe(s)),
        vec![Concern::Uncommitted {
            staged: 0,
            unstaged: 0,
            untracked: 1
        }]
    );
}

#[test]
fn conflicts_and_unfinished_operations_are_problems() {
    let mut s = snapshot();
    s.working_tree.conflicted = 2;
    s.operation = Some(InProgressOperation::Rebase);
    let found = concerns(&observe(s));
    assert_eq!(
        found,
        vec![
            Concern::Conflicts { files: 2 },
            Concern::OperationInProgress(InProgressOperation::Rebase),
        ]
    );
    assert!(found.iter().all(|c| c.severity() == Severity::Problem));
}

#[test]
fn a_detached_head_is_reported_as_such_and_not_as_a_missing_upstream() {
    let mut s = snapshot();
    s.head = HeadState::Detached {
        commit: commit_id(1),
    };
    s.upstream = UpstreamState::NotConfigured;
    let found = concerns(&observe(s));
    assert_eq!(found, vec![Concern::DetachedHead]);
    assert_eq!(found[0].severity(), Severity::Attention);
}

#[test]
fn no_upstream_is_only_a_notice_and_says_whether_a_remote_exists() {
    let mut with_remote = snapshot();
    with_remote.upstream = UpstreamState::NotConfigured;
    let mut local_only = with_remote.clone();
    local_only.remotes.clear();

    let found = concerns(&observe(with_remote));
    assert_eq!(found, vec![Concern::NoUpstream { has_remote: true }]);
    assert_eq!(found[0].severity(), Severity::Notice);
    assert_eq!(
        concerns(&observe(local_only)),
        vec![Concern::NoUpstream { has_remote: false }]
    );
}

#[test]
fn a_repository_with_no_commits_is_not_asked_for_an_upstream() {
    let mut s = snapshot();
    s.head = HeadState::Unborn {
        branch: "main".into(),
    };
    s.upstream = UpstreamState::NotConfigured;
    assert!(concerns(&observe(s)).is_empty());
}

#[test]
fn concerns_come_most_urgent_first() {
    let mut s = snapshot();
    s.upstream = tracking(1, 0);
    s.working_tree.conflicted = 1;
    s.working_tree.unstaged = 1;
    let found = concerns(&observe(s));
    let severities: Vec<Severity> = found.iter().map(|c| c.severity()).collect();
    assert_eq!(
        severities,
        vec![Severity::Problem, Severity::Attention, Severity::Attention]
    );
    // Equal urgency keeps the order the rules look at things in.
    assert!(matches!(found[1], Concern::Uncommitted { .. }));
    assert_eq!(found[2], Concern::Ahead(1));
}

#[test]
fn severities_are_ordered_from_notice_to_problem() {
    assert!(Severity::Notice < Severity::Attention);
    assert!(Severity::Attention < Severity::Problem);
}

// ---- the service ---------------------------------------------------------

struct World {
    service: OverviewService,
    store: Arc<InMemoryStore>,
    actions: NextActionService,
}

fn world_with(history: &Arc<FakeHistory>) -> World {
    let store = Arc::new(InMemoryStore::default());
    let clock = Arc::new(ManualClock::at(5_000));
    World {
        service: OverviewService::new(
            store.clone(),
            store.clone(),
            store.clone(),
            store.clone(),
            store.clone(),
            store.clone(),
            store.clone(),
            store.clone(),
            HistoryService::new(history.clone()),
            clock.clone(),
        ),
        actions: NextActionService::new(store.clone(), clock),
        store,
    }
}

fn world() -> World {
    world_with(&Arc::new(FakeHistory::default()))
}

fn project(w: &World, name: &str) -> Project {
    let project = Project::new(ProjectName::new(name).unwrap(), "", at(1));
    w.store.insert_project(&project).unwrap();
    project
}

fn repository(w: &World, name: &str) -> Repository {
    let repository = Repository::new_local(RepositoryName::new(name).unwrap(), "", at(1));
    w.store.insert_repository(&repository).unwrap();
    repository
}

fn checkout(w: &World, path: &str, repository: Option<&Repository>) -> LocalCheckout {
    let mut checkout = LocalCheckout::new(path, at(1)).unwrap();
    checkout.repository_id = repository.map(|r| r.id);
    w.store.insert_checkout(&checkout).unwrap();
    checkout
}

fn link(w: &World, project: &Project, repository: &Repository) {
    w.store
        .insert_link(&ProjectRepositoryLink {
            project_id: project.id,
            repository_id: repository.id,
            role: None,
            position: 0,
        })
        .unwrap();
}

fn note(w: &World, title: &str, follow_up: FollowUp, changed: i64) {
    let entry = JournalEntry::create(
        &EntryInput {
            title: title.to_owned(),
            follow_up,
            ..EntryInput::default()
        },
        at(changed),
    )
    .unwrap();
    w.store.insert_entry(&entry).unwrap();
}

fn status(checkout: &LocalCheckout, observation: CheckoutObservation) -> CheckoutStatus {
    CheckoutStatus {
        checkout_id: checkout.id,
        observed_at: at(9),
        observation,
    }
}

#[test]
fn an_empty_application_has_an_empty_overview() {
    let w = world();
    let stored = w.service.stored().unwrap();
    assert_eq!(stored.generated_at, at(5_000));
    assert!(stored.projects.is_empty() && stored.checkouts.is_empty());
    assert!(stored.open_actions.is_empty() && stored.follow_ups.is_empty());
    assert!(stored.recent_entries.is_empty() && stored.recent_decisions.is_empty());
    assert!(stored.sync.last_attempt_at.is_none());
}

#[test]
fn only_open_next_actions_are_listed() {
    let w = world();
    let open = w
        .actions
        .create(&NextActionInput {
            title: "Still to do".to_owned(),
            ..NextActionInput::default()
        })
        .unwrap();
    w.actions
        .create(&NextActionInput {
            title: "Finished".to_owned(),
            status: ActionStatus::Done,
            ..NextActionInput::default()
        })
        .unwrap();

    let listed = w.service.stored().unwrap().open_actions;

    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].id, open.id);
}

#[test]
fn follow_ups_are_open_ones_only_and_read_one_past_the_list() {
    let w = world();
    note(&w, "Settled", FollowUp::Done, 100);
    note(&w, "No follow-up", FollowUp::None, 101);
    for n in 0..=i64::try_from(MAX_LIST).unwrap() + 2 {
        note(&w, &format!("Open {n}"), FollowUp::Open, 200 + n);
    }

    let listed = w.service.stored().unwrap().follow_ups;

    // One more than the page shows, so the page can say there are others.
    assert_eq!(listed.len(), MAX_LIST + 1);
    assert!(listed.iter().all(|e| e.follow_up == FollowUp::Open));
    assert!(
        listed
            .windows(2)
            .all(|w| w[0].updated_at >= w[1].updated_at)
    );
}

#[test]
fn recent_notes_are_the_newest_few_whatever_their_follow_up() {
    let w = world();
    for n in 0..8 {
        note(&w, &format!("Note {n}"), FollowUp::None, 10 + n);
    }

    let recent = w.service.stored().unwrap().recent_entries;

    assert_eq!(recent.len(), RECENT_LIST);
    assert_eq!(recent[0].title.as_str(), "Note 7");
}

#[test]
fn links_of_archived_projects_are_not_considered() {
    let w = world();
    let active = project(&w, "Active");
    let mut old = project(&w, "Old");
    let (a, b) = (repository(&w, "a"), repository(&w, "b"));
    link(&w, &active, &a);
    link(&w, &old, &b);
    old.archive(at(2));
    w.store.update_project(&old).unwrap();

    let stored = w.service.stored().unwrap();

    assert_eq!(
        stored.projects.len(),
        2,
        "archived projects still name items"
    );
    assert_eq!(stored.links.len(), 1);
    assert_eq!(stored.links[0].repository_id, a.id);
}

// ---- which checkouts are asked for history --------------------------------

#[test]
fn only_readable_checkouts_with_commits_are_asked_for_history() {
    let w = world();
    let ok = checkout(&w, "/ok", None);
    let gone = checkout(&w, "/gone", None);
    let fresh = checkout(&w, "/fresh", None);
    let mut unborn = snapshot();
    unborn.head = HeadState::Unborn {
        branch: "main".into(),
    };
    let stored = w.service.stored().unwrap();
    let statuses = [
        status(&ok, observe(snapshot())),
        status(&gone, CheckoutObservation::PathMissing),
        status(&fresh, observe(unborn)),
    ];

    let sources = commit_sources(&stored, &statuses);

    assert_eq!(sources, vec![(ok.id, ok.path.clone())]);
}

#[test]
fn checkouts_of_project_repositories_come_first() {
    let w = world();
    let (mine, other) = (repository(&w, "mine"), repository(&w, "other"));
    let p = project(&w, "P");
    link(&w, &p, &mine);
    // Registered first, so it would lead if projects did not matter.
    let loose = checkout(&w, "/a-loose", None);
    let unlinked = checkout(&w, "/b-unlinked", Some(&other));
    let linked = checkout(&w, "/c-linked", Some(&mine));
    let stored = w.service.stored().unwrap();
    let statuses: Vec<_> = [&loose, &unlinked, &linked]
        .into_iter()
        .map(|c| status(c, observe(snapshot())))
        .collect();

    let sources = commit_sources(&stored, &statuses);

    assert_eq!(sources[0].0, linked.id);
    assert_eq!(sources.len(), 3);
}

// ---- recent commits ---------------------------------------------------------

fn commit(n: usize, committed: i64) -> CommitSummary {
    CommitSummary {
        id: commit_id(n),
        parents: vec![],
        author_name: "a".into(),
        authored_at: at(committed),
        committed_at: at(committed),
        subject: format!("commit {n}"),
    }
}

fn register(w: &World, count: usize) -> Vec<CheckoutStatus> {
    (0..count)
        .map(|n| {
            let c = checkout(w, &format!("/repo-{n:03}"), None);
            status(&c, observe(snapshot()))
        })
        .collect()
}

#[tokio::test]
async fn recent_commits_are_newest_first_and_bounded() {
    let history = Arc::new(FakeHistory::with_commits(vec![
        commit(1, 300),
        commit(2, 200),
        commit(3, 100),
    ]));
    let w = world_with(&history);
    let statuses = register(&w, 6);
    let stored = w.service.stored().unwrap();

    let result = w
        .service
        .recent_commits(&stored, &statuses, &RecentCommitSettings::default())
        .await;

    assert_eq!(result.read, 6);
    assert_eq!(result.commits.len(), DEFAULT_RECENT_COMMITS);
    let times: Vec<_> = result
        .commits
        .iter()
        .map(|c| c.commit.committed_at)
        .collect();
    assert!(times.windows(2).all(|pair| pair[0] >= pair[1]));
    assert_eq!(times[0], at(300));
    let asked = history.last_request().unwrap();
    assert_eq!(
        asked.limit,
        DEFAULT_COMMITS_PER_CHECKOUT + 1,
        "one extra learns about more pages"
    );
}

#[tokio::test]
async fn history_is_asked_of_a_bounded_number_of_checkouts() {
    let history = Arc::new(FakeHistory::with_commits(vec![commit(1, 1)]));
    let w = world_with(&history);
    let statuses = register(&w, MAX_COMMIT_SOURCES + 5);
    let stored = w.service.stored().unwrap();

    let result = w
        .service
        .recent_commits(&stored, &statuses, &RecentCommitSettings::default())
        .await;

    assert_eq!(history.calls.load(Ordering::SeqCst), MAX_COMMIT_SOURCES);
    assert_eq!(result.read, MAX_COMMIT_SOURCES);
    assert_eq!(result.skipped, 5);
}

#[tokio::test]
async fn a_checkout_whose_history_cannot_be_read_is_counted_not_fatal() {
    let history = Arc::new(FakeHistory::failing(GitError::Failed { code: Some(128) }));
    let w = world_with(&history);
    let statuses = register(&w, 3);
    let stored = w.service.stored().unwrap();

    let result = w
        .service
        .recent_commits(&stored, &statuses, &RecentCommitSettings::default())
        .await;

    assert!(result.commits.is_empty());
    assert_eq!((result.read, result.failed), (0, 3));
}

#[tokio::test]
async fn unreadable_checkouts_cost_no_git_process() {
    let history = Arc::new(FakeHistory::with_commits(vec![commit(1, 1)]));
    let w = world_with(&history);
    let gone = checkout(&w, "/gone", None);
    let stored = w.service.stored().unwrap();

    let result = w
        .service
        .recent_commits(
            &stored,
            &[status(&gone, CheckoutObservation::PathMissing)],
            &RecentCommitSettings::default(),
        )
        .await;

    assert_eq!(history.calls.load(Ordering::SeqCst), 0);
    assert_eq!(result, RecentCommits::default());
}

#[tokio::test]
async fn commits_with_the_same_time_come_in_a_fixed_order() {
    // The history lists id 2 before id 1; the page must not depend on that.
    let history = Arc::new(FakeHistory::with_commits(vec![
        commit(2, 100),
        commit(1, 100),
    ]));
    let w = world_with(&history);
    let statuses = register(&w, 1);
    let stored = w.service.stored().unwrap();

    let result = w
        .service
        .recent_commits(&stored, &statuses, &RecentCommitSettings::default())
        .await;

    let ids: Vec<_> = result.commits.iter().map(|c| c.commit.id.clone()).collect();
    assert_eq!(ids, vec![commit_id(1), commit_id(2)]);
}

fn settings(per_checkout: usize, total: usize, sources: CommitSources) -> RecentCommitSettings {
    RecentCommitSettings::new(per_checkout, total, sources).unwrap()
}

fn many_commits(count: i64) -> Vec<CommitSummary> {
    (1..=count)
        .rev()
        .map(|n| commit(usize::try_from(n).unwrap(), n * 10))
        .collect()
}

#[tokio::test]
async fn the_settings_decide_how_many_commits_are_read_from_each_checkout() {
    let history = Arc::new(FakeHistory::with_commits(many_commits(12)));
    let w = world_with(&history);
    let statuses = register(&w, 2);
    let stored = w.service.stored().unwrap();

    for per_checkout in [1, 5, 10] {
        let result = w
            .service
            .recent_commits(
                &stored,
                &statuses,
                &settings(per_checkout, 30, CommitSources::All),
            )
            .await;
        assert_eq!(
            history.last_request().unwrap().limit,
            per_checkout + 1,
            "one extra learns about more pages"
        );
        assert_eq!(result.commits.len(), 2 * per_checkout);
    }
}

#[tokio::test]
async fn the_total_in_the_settings_cuts_the_list_newest_first() {
    let history = Arc::new(FakeHistory::with_commits(many_commits(12)));
    let w = world_with(&history);
    let statuses = register(&w, 4);
    let stored = w.service.stored().unwrap();

    let result = w
        .service
        .recent_commits(&stored, &statuses, &settings(10, 5, CommitSources::All))
        .await;

    assert_eq!(result.commits.len(), 5);
    assert_eq!(result.read, 4, "every checkout was still read");
    let newest = result.commits[0].commit.committed_at;
    assert_eq!(newest, at(120));
}

fn registered(w: &World, count: usize) -> (Vec<LocalCheckout>, Vec<CheckoutStatus>) {
    let checkouts: Vec<_> = (0..count)
        .map(|n| checkout(w, &format!("/repo-{n:03}"), None))
        .collect();
    let statuses = checkouts
        .iter()
        .map(|c| status(c, observe(snapshot())))
        .collect();
    (checkouts, statuses)
}

#[tokio::test]
async fn only_the_chosen_checkouts_are_asked_and_the_rest_are_counted() {
    let history = Arc::new(FakeHistory::with_commits(vec![commit(1, 1)]));
    let w = world_with(&history);
    let (checkouts, statuses) = registered(&w, 5);
    let stored = w.service.stored().unwrap();
    let chosen = CommitSources::Chosen([checkouts[1].id, checkouts[3].id].into_iter().collect());

    let result = w
        .service
        .recent_commits(&stored, &statuses, &settings(3, 12, chosen))
        .await;

    assert_eq!(history.calls.load(Ordering::SeqCst), 2);
    assert_eq!((result.read, result.excluded, result.skipped), (2, 3, 0));
}

#[tokio::test]
async fn choosing_no_checkout_reads_no_history_at_all() {
    let history = Arc::new(FakeHistory::with_commits(vec![commit(1, 1)]));
    let w = world_with(&history);
    let (_checkouts, statuses) = registered(&w, 3);
    let stored = w.service.stored().unwrap();

    let result = w
        .service
        .recent_commits(
            &stored,
            &statuses,
            &settings(3, 12, CommitSources::Chosen(HashSet::new())),
        )
        .await;

    assert_eq!(history.calls.load(Ordering::SeqCst), 0);
    assert!(result.commits.is_empty());
    assert_eq!((result.read, result.excluded), (0, 3));
}

#[tokio::test]
async fn a_checkout_that_is_not_readable_is_never_counted_as_left_out_by_choice() {
    let history = Arc::new(FakeHistory::with_commits(vec![commit(1, 1)]));
    let w = world_with(&history);
    let (mut checkouts, mut statuses) = registered(&w, 2);
    let gone = checkout(&w, "/gone", None);
    statuses.push(status(&gone, CheckoutObservation::PathMissing));
    checkouts.push(gone);
    let stored = w.service.stored().unwrap();

    let result = w
        .service
        .recent_commits(
            &stored,
            &statuses,
            &settings(3, 12, CommitSources::Chosen(HashSet::new())),
        )
        .await;

    assert_eq!(result.excluded, 2, "only the two readable ones");
}

#[tokio::test]
async fn a_choice_naming_a_checkout_that_no_longer_exists_is_harmless() {
    let history = Arc::new(FakeHistory::with_commits(vec![commit(1, 1)]));
    let w = world_with(&history);
    let (checkouts, statuses) = registered(&w, 2);
    let stored = w.service.stored().unwrap();
    let chosen = CommitSources::Chosen(
        [checkouts[0].id, LocalCheckoutId::generate()]
            .into_iter()
            .collect(),
    );

    let result = w
        .service
        .recent_commits(&stored, &statuses, &settings(3, 12, chosen))
        .await;

    assert_eq!((result.read, result.excluded), (1, 1));
}

#[tokio::test]
async fn the_cap_on_checkouts_applies_after_the_choice() {
    let history = Arc::new(FakeHistory::with_commits(vec![commit(1, 1)]));
    let w = world_with(&history);
    let (checkouts, statuses) = registered(&w, MAX_COMMIT_SOURCES + 5);
    let stored = w.service.stored().unwrap();
    // Everything but the last three.
    let chosen = CommitSources::Chosen(
        checkouts[..MAX_COMMIT_SOURCES + 2]
            .iter()
            .map(|c| c.id)
            .collect(),
    );

    let result = w
        .service
        .recent_commits(&stored, &statuses, &settings(3, 12, chosen))
        .await;

    assert_eq!(history.calls.load(Ordering::SeqCst), MAX_COMMIT_SOURCES);
    assert_eq!((result.skipped, result.excluded), (2, 3));
}

// ---- one project's stored overview ----------------------------------------

fn note_in(
    w: &World,
    title: &str,
    follow_up: FollowUp,
    changed: i64,
    project: Option<&Project>,
    repository: Option<&Repository>,
) {
    let entry = JournalEntry::create(
        &EntryInput {
            title: title.to_owned(),
            follow_up,
            project: project.map(|p| p.id),
            repository: repository.map(|r| r.id),
            ..EntryInput::default()
        },
        at(changed),
    )
    .unwrap();
    w.store.insert_entry(&entry).unwrap();
}

fn decision_in(w: &World, project: &Project, title: &str, number: u32, changed: i64) {
    use crate::ports::DecisionStore;
    use devledger_domain::decisions::{Decision, DecisionInput, DecisionNumber};
    let decision = Decision::create(
        &DecisionInput {
            title: title.to_owned(),
            project: Some(project.id),
            ..DecisionInput::default()
        },
        DecisionNumber::new(number).unwrap(),
        at(changed),
    )
    .unwrap();
    w.store.insert_decision(&decision).unwrap();
}

fn titles(entries: &[crate::ports::EntrySummary]) -> Vec<&str> {
    entries.iter().map(|e| e.title.as_str()).collect()
}

#[test]
fn a_missing_project_has_no_overview() {
    let w = world();
    let ghost = Project::new(ProjectName::new("Ghost").unwrap(), "", at(1));
    assert!(matches!(
        w.service.stored_for_project(ghost.id),
        Err(crate::error::ApplicationError::NotFound { entity: "project" })
    ));
}

#[test]
fn a_project_overview_holds_only_its_own_repositories_and_checkouts() {
    let w = world();
    let (mine, other) = (project(&w, "Mine"), project(&w, "Other"));
    let (in_mine, in_other, alone) = (
        repository(&w, "in-mine"),
        repository(&w, "in-other"),
        repository(&w, "alone"),
    );
    link(&w, &mine, &in_mine);
    link(&w, &other, &in_other);
    let kept = checkout(&w, "/a", Some(&in_mine));
    checkout(&w, "/b", Some(&in_other));
    checkout(&w, "/c", Some(&alone));
    checkout(&w, "/d", None);

    let stored = w.service.stored_for_project(mine.id).unwrap();

    assert_eq!(stored.projects, vec![mine.clone()]);
    assert_eq!(stored.repositories, vec![in_mine.clone()]);
    assert_eq!(
        stored.checkouts.iter().map(|c| c.id).collect::<Vec<_>>(),
        vec![kept.id]
    );
    assert_eq!(stored.links.len(), 1);
    assert_eq!(stored.links[0].project_id, mine.id);
}

#[test]
fn two_checkouts_of_one_linked_repository_both_belong_to_the_project() {
    let w = world();
    let p = project(&w, "P");
    let r = repository(&w, "r");
    link(&w, &p, &r);
    checkout(&w, "/one", Some(&r));
    checkout(&w, "/two", Some(&r));
    assert_eq!(
        w.service.stored_for_project(p.id).unwrap().checkouts.len(),
        2
    );
}

#[test]
fn an_archived_project_still_has_an_overview() {
    let w = world();
    let mut p = project(&w, "Old");
    p.archived_at = Some(at(2));
    w.store.update_project(&p).unwrap();
    let r = repository(&w, "r");
    link(&w, &p, &r);
    checkout(&w, "/x", Some(&r));
    let stored = w.service.stored_for_project(p.id).unwrap();
    assert_eq!(stored.checkouts.len(), 1);
    assert_eq!(stored.links.len(), 1);
}

#[test]
fn a_projects_open_actions_are_its_own_and_open_only() {
    let w = world();
    let (mine, other) = (project(&w, "Mine"), project(&w, "Other"));
    let make = |title: &str, project: &Project, status| {
        w.actions
            .create(&NextActionInput {
                title: title.to_owned(),
                project: Some(project.id),
                status,
                ..NextActionInput::default()
            })
            .unwrap()
    };
    let open = make("Mine, open", &mine, ActionStatus::Open);
    make("Mine, done", &mine, ActionStatus::Done);
    make("Theirs", &other, ActionStatus::Open);
    w.actions
        .create(&NextActionInput {
            title: "Belongs to nobody".to_owned(),
            ..NextActionInput::default()
        })
        .unwrap();

    let listed = w.service.stored_for_project(mine.id).unwrap().open_actions;

    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].id, open.id);
}

#[test]
fn notes_belong_to_a_project_by_naming_it_or_one_of_its_repositories() {
    let w = world();
    let (mine, other) = (project(&w, "Mine"), project(&w, "Other"));
    let (linked, foreign, loose) = (
        repository(&w, "linked"),
        repository(&w, "foreign"),
        repository(&w, "loose"),
    );
    link(&w, &mine, &linked);
    link(&w, &other, &foreign);
    note_in(&w, "names project", FollowUp::None, 10, Some(&mine), None);
    note_in(
        &w,
        "names linked repo",
        FollowUp::None,
        11,
        None,
        Some(&linked),
    );
    note_in(&w, "other project", FollowUp::None, 12, Some(&other), None);
    note_in(&w, "foreign repo", FollowUp::None, 13, None, Some(&foreign));
    note_in(&w, "unlinked repo", FollowUp::None, 14, None, Some(&loose));
    note_in(&w, "nothing", FollowUp::None, 15, None, None);

    let stored = w.service.stored_for_project(mine.id).unwrap();

    // Newest change first.
    assert_eq!(
        titles(&stored.recent_entries),
        ["names linked repo", "names project"]
    );
}

#[test]
fn a_note_naming_this_project_and_a_foreign_repository_still_belongs_here() {
    let w = world();
    let (mine, other) = (project(&w, "Mine"), project(&w, "Other"));
    let foreign = repository(&w, "foreign");
    link(&w, &other, &foreign);
    note_in(&w, "both", FollowUp::None, 10, Some(&mine), Some(&foreign));
    let stored = w.service.stored_for_project(mine.id).unwrap();
    assert_eq!(titles(&stored.recent_entries), ["both"]);
}

#[test]
fn a_projects_follow_ups_are_its_open_ones_read_one_past_the_list() {
    let w = world();
    let (mine, other) = (project(&w, "Mine"), project(&w, "Other"));
    let linked = repository(&w, "linked");
    link(&w, &mine, &linked);
    note_in(&w, "settled", FollowUp::Done, 5, Some(&mine), None);
    note_in(&w, "plain", FollowUp::None, 6, Some(&mine), None);
    note_in(&w, "theirs", FollowUp::Open, 7, Some(&other), None);
    note_in(&w, "via repo", FollowUp::Open, 8, None, Some(&linked));
    for n in 0..=i64::try_from(MAX_LIST).unwrap() {
        note_in(
            &w,
            &format!("open {n}"),
            FollowUp::Open,
            100 + n,
            Some(&mine),
            None,
        );
    }

    let listed = w.service.stored_for_project(mine.id).unwrap().follow_ups;

    assert_eq!(listed.len(), MAX_LIST + 1);
    assert!(listed.iter().all(|e| e.follow_up == FollowUp::Open));
    assert!(titles(&listed).iter().all(|t| *t != "theirs"));
    // Newest first, so the cut falls on the oldest.
    assert_eq!(listed[0].title.as_str(), format!("open {MAX_LIST}"));
}

#[test]
fn a_projects_decisions_are_its_own_newest_first_and_bounded() {
    let w = world();
    let (mine, other) = (project(&w, "Mine"), project(&w, "Other"));
    for n in 1..=7_u32 {
        decision_in(&w, &mine, &format!("mine {n}"), n, 10 + i64::from(n));
    }
    decision_in(&w, &other, "theirs", 1, 500);

    let listed = w
        .service
        .stored_for_project(mine.id)
        .unwrap()
        .recent_decisions;

    assert_eq!(listed.len(), RECENT_LIST);
    assert!(listed.iter().all(|d| d.summary.project == mine.id));
    assert_eq!(listed[0].summary.title.as_str(), "mine 7");
}

#[test]
fn the_global_overview_is_unchanged_by_project_scoping() {
    let w = world();
    let (mine, other) = (project(&w, "Mine"), project(&w, "Other"));
    note_in(&w, "a", FollowUp::Open, 10, Some(&mine), None);
    note_in(&w, "b", FollowUp::Open, 11, Some(&other), None);
    assert_eq!(w.service.stored().unwrap().follow_ups.len(), 2);
}

#[test]
fn recent_commits_of_a_project_come_only_from_its_checkouts() {
    let w = world();
    let (mine, other) = (project(&w, "Mine"), project(&w, "Other"));
    let (r1, r2) = (repository(&w, "r1"), repository(&w, "r2"));
    link(&w, &mine, &r1);
    link(&w, &other, &r2);
    let (c1, c2) = (
        checkout(&w, "/one", Some(&r1)),
        checkout(&w, "/two", Some(&r2)),
    );
    let stored = w.service.stored_for_project(mine.id).unwrap();
    let statuses = vec![
        status(&c1, observe(snapshot())),
        status(&c2, observe(snapshot())),
    ];
    // A reading of a checkout outside the project is never asked for history.
    let sources = commit_sources(&stored, &statuses);
    assert_eq!(sources.len(), 1);
    assert_eq!(sources[0].0, c1.id);
}
