//! In-memory fakes for application-layer tests.

use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicI64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use devledger_domain::common::Timestamp;
use devledger_domain::decisions::{Decision, DecisionId, DecisionNumber};
use devledger_domain::discovery::{DiscoveryExclusion, DiscoveryRoot};
use devledger_domain::git::{
    BranchComparison, CommitDetails, CommitId, CommitSummary, DiffSource, FileChange, FileDiff,
    GitRef, GitRemote, GitVersion, RepositorySnapshot, WorkingTreeChanges,
};
use devledger_domain::journal::{FollowUp, JournalEntry, JournalEntryId, Tag};
use devledger_domain::kanban::{Column, ColumnId, Task, TaskId};
use devledger_domain::next_actions::{NextAction, NextActionId};
use devledger_domain::projects::{Project, ProjectId, ProjectRepositoryLink};
use devledger_domain::repositories::{
    LocalCheckout, LocalCheckoutId, Provider, Repository, RepositoryId,
};

use crate::cancel::CancelToken;
use crate::ports::{
    ActionScope, ArchiveFilter, BoxFuture, CheckoutState, CheckoutStore, Clock, CredentialError,
    CredentialResult, CredentialStore, DecisionStore, DecisionSummary, DeviceCode, DevicePoll,
    DiscoverySettingsStore, EntrySummary, GitClient, GitError, GitFetch, GitHistory,
    GitHubAccountInfo, GitHubApi, GitHubAuthApi, GitHubError, GitHubResult, GitResult,
    JournalStore, KanbanStore, ListingPage, ListingUpdate, LogRequest, MAX_NOTES_PER_COMMIT,
    NextActionStore, ParentChoice, PreferencesStore, ProjectLinkStore, ProjectStore,
    RecentDecision, RemoteInventoryStore, RemoteSyncState, RepositoryListing, RepositoryScanner,
    RepositoryStore, ScanReport, ScanRequest, SecretToken, StorageKind, StoreError, StoreResult,
    TagCount,
};

/// A clock that advances by one millisecond on every read.
#[derive(Debug, Default)]
pub struct TickingClock(AtomicI64);

impl Clock for TickingClock {
    fn now(&self) -> Timestamp {
        Timestamp::from_unix_millis(self.0.fetch_add(1, Ordering::SeqCst) + 1)
    }
}

#[derive(Debug, Default)]
struct State {
    projects: HashMap<ProjectId, Project>,
    repositories: HashMap<RepositoryId, Repository>,
    checkouts: HashMap<LocalCheckoutId, LocalCheckout>,
    links: Vec<ProjectRepositoryLink>,
    roots: Vec<DiscoveryRoot>,
    exclusions: Vec<DiscoveryExclusion>,
    touched: Vec<LocalCheckoutId>,
    preferences: HashMap<String, String>,
    sync: Option<RemoteSyncState>,
    pages: Vec<ListingPage>,
    journal: HashMap<JournalEntryId, JournalEntry>,
    decisions: HashMap<DecisionId, Decision>,
    actions: HashMap<NextActionId, NextAction>,
    /// Every project's columns; a project's columns keep their relative order.
    columns: Vec<Column>,
    /// Every task; a column's tasks keep their relative order.
    tasks: Vec<Task>,
    /// The highest number each project has ever used.
    decision_counters: HashMap<ProjectId, u32>,
}

/// Implements every store port; mirrors the contract documented on the traits.
#[derive(Debug, Default)]
pub struct InMemoryStore(Mutex<State>);

impl InMemoryStore {
    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        self.0.lock().expect("test store poisoned")
    }
}

impl ProjectStore for InMemoryStore {
    fn insert_project(&self, project: &Project) -> StoreResult<()> {
        self.state().projects.insert(project.id, project.clone());
        Ok(())
    }

    fn update_project(&self, project: &Project) -> StoreResult<()> {
        let mut state = self.state();
        if let Some(primary) = project.primary_repository {
            let linked = state
                .links
                .iter()
                .any(|l| l.project_id == project.id && l.repository_id == primary);
            if !linked {
                return Err(StoreError::Conflict {
                    reason: "primary repository is not linked",
                });
            }
        }
        match state.projects.get_mut(&project.id) {
            Some(slot) => {
                *slot = project.clone();
                Ok(())
            }
            None => Err(StoreError::NotFound { entity: "project" }),
        }
    }

    fn get_project(&self, id: ProjectId) -> StoreResult<Option<Project>> {
        Ok(self.state().projects.get(&id).cloned())
    }

    fn list_projects(&self, filter: ArchiveFilter) -> StoreResult<Vec<Project>> {
        let mut projects: Vec<_> = self
            .state()
            .projects
            .values()
            .filter(|p| filter == ArchiveFilter::IncludeArchived || !p.is_archived())
            .cloned()
            .collect();
        projects.sort_by_key(|p| p.name.as_str().to_lowercase());
        Ok(projects)
    }
}

impl RepositoryStore for InMemoryStore {
    fn insert_repository(&self, repository: &Repository) -> StoreResult<()> {
        // Like the database: a new record is never pinned.
        self.state().repositories.insert(
            repository.id,
            Repository {
                pinned_at: None,
                ..repository.clone()
            },
        );
        Ok(())
    }

    fn set_repository_pinned(
        &self,
        id: RepositoryId,
        pinned_at: Option<Timestamp>,
    ) -> StoreResult<()> {
        match self.state().repositories.get_mut(&id) {
            Some(slot) => {
                slot.pinned_at = pinned_at;
                Ok(())
            }
            None => Err(StoreError::NotFound {
                entity: "repository",
            }),
        }
    }

    fn update_repository(&self, repository: &Repository) -> StoreResult<()> {
        match self.state().repositories.get_mut(&repository.id) {
            Some(slot) => {
                // Like the database: the pin is not part of an update.
                let pinned_at = slot.pinned_at;
                *slot = Repository {
                    pinned_at,
                    ..repository.clone()
                };
                Ok(())
            }
            None => Err(StoreError::NotFound {
                entity: "repository",
            }),
        }
    }

    fn get_repository(&self, id: RepositoryId) -> StoreResult<Option<Repository>> {
        Ok(self.state().repositories.get(&id).cloned())
    }

    fn list_repositories(&self) -> StoreResult<Vec<Repository>> {
        let mut repos: Vec<_> = self.state().repositories.values().cloned().collect();
        repos.sort_by_key(|r| r.name.as_str().to_lowercase());
        Ok(repos)
    }

    fn find_repository_by_remote(
        &self,
        provider: Provider,
        owner: &str,
        name: &str,
    ) -> StoreResult<Option<Repository>> {
        Ok(self
            .state()
            .repositories
            .values()
            .find(|r| {
                r.remote.as_ref().is_some_and(|remote| {
                    remote.provider == provider
                        && remote.owner.eq_ignore_ascii_case(owner)
                        && r.name.as_str().eq_ignore_ascii_case(name)
                })
            })
            .cloned())
    }

    fn delete_repository(&self, id: RepositoryId) -> StoreResult<()> {
        let mut state = self.state();
        if state.repositories.remove(&id).is_none() {
            return Err(StoreError::NotFound {
                entity: "repository",
            });
        }
        state.links.retain(|l| l.repository_id != id);
        for decision in state.decisions.values_mut() {
            if decision.repository == Some(id) {
                decision.repository = None;
            }
        }
        for action in state.actions.values_mut() {
            if action.repository == Some(id) {
                action.repository = None;
            }
        }
        for task in &mut state.tasks {
            if task.repository == Some(id) {
                task.repository = None;
            }
        }
        for project in state.projects.values_mut() {
            if project.primary_repository == Some(id) {
                project.primary_repository = None;
            }
        }
        for checkout in state.checkouts.values_mut() {
            if checkout.repository_id == Some(id) {
                checkout.repository_id = None;
            }
        }
        Ok(())
    }
}

impl CheckoutStore for InMemoryStore {
    fn insert_checkout(&self, checkout: &LocalCheckout) -> StoreResult<()> {
        let mut state = self.state();
        if state.checkouts.values().any(|c| c.path == checkout.path) {
            return Err(StoreError::Conflict {
                reason: "duplicate path",
            });
        }
        state.checkouts.insert(checkout.id, checkout.clone());
        Ok(())
    }

    fn update_checkout(&self, checkout: &LocalCheckout) -> StoreResult<()> {
        match self.state().checkouts.get_mut(&checkout.id) {
            Some(slot) => {
                *slot = checkout.clone();
                Ok(())
            }
            None => Err(StoreError::NotFound { entity: "checkout" }),
        }
    }

    fn get_checkout(&self, id: LocalCheckoutId) -> StoreResult<Option<LocalCheckout>> {
        Ok(self.state().checkouts.get(&id).cloned())
    }

    fn find_checkout_by_path(&self, path: &Path) -> StoreResult<Option<LocalCheckout>> {
        Ok(self
            .state()
            .checkouts
            .values()
            .find(|c| c.path == path)
            .cloned())
    }

    fn list_checkouts(&self) -> StoreResult<Vec<LocalCheckout>> {
        let mut all: Vec<_> = self.state().checkouts.values().cloned().collect();
        all.sort_by(|a, b| a.path.cmp(&b.path));
        Ok(all)
    }

    fn list_checkouts_for_repository(&self, id: RepositoryId) -> StoreResult<Vec<LocalCheckout>> {
        let mut all = self.list_checkouts()?;
        all.retain(|c| c.repository_id == Some(id));
        Ok(all)
    }

    fn delete_checkout(&self, id: LocalCheckoutId) -> StoreResult<()> {
        self.state()
            .checkouts
            .remove(&id)
            .map(|_| ())
            .ok_or(StoreError::NotFound { entity: "checkout" })
    }

    fn touch_checkouts(&self, ids: &[LocalCheckoutId], at: Timestamp) -> StoreResult<()> {
        let mut state = self.state();
        for id in ids {
            if let Some(checkout) = state.checkouts.get_mut(id) {
                checkout.last_discovered_at = at;
            }
        }
        state.touched.extend_from_slice(ids);
        Ok(())
    }

    fn register_checkout(
        &self,
        new_repository: Option<&Repository>,
        checkout: &LocalCheckout,
    ) -> StoreResult<()> {
        let mut state = self.state();
        if state.checkouts.values().any(|c| c.path == checkout.path) {
            return Err(StoreError::Conflict {
                reason: "duplicate path",
            });
        }
        if let Some(repository) = new_repository {
            state.repositories.insert(repository.id, repository.clone());
        }
        state.checkouts.insert(checkout.id, checkout.clone());
        Ok(())
    }
}

impl InMemoryStore {
    /// Ids passed to `touch_checkouts`, in call order.
    pub fn touched(&self) -> Vec<LocalCheckoutId> {
        self.state().touched.clone()
    }
}

impl DiscoverySettingsStore for InMemoryStore {
    fn list_roots(&self) -> StoreResult<Vec<DiscoveryRoot>> {
        let mut roots = self.state().roots.clone();
        roots.sort_by(|a, b| a.path.cmp(&b.path));
        Ok(roots)
    }

    fn add_root(&self, root: &DiscoveryRoot) -> StoreResult<()> {
        let mut state = self.state();
        if state.roots.iter().any(|r| r.path == root.path) {
            return Err(StoreError::Conflict {
                reason: "duplicate root",
            });
        }
        state.roots.push(root.clone());
        Ok(())
    }

    fn remove_root(&self, path: &Path) -> StoreResult<()> {
        let mut state = self.state();
        let before = state.roots.len();
        state.roots.retain(|r| r.path != path);
        if state.roots.len() == before {
            return Err(StoreError::NotFound {
                entity: "discovery root",
            });
        }
        Ok(())
    }

    fn list_exclusions(&self) -> StoreResult<Vec<DiscoveryExclusion>> {
        let mut all = self.state().exclusions.clone();
        all.sort_by(|a, b| a.path.cmp(&b.path));
        Ok(all)
    }

    fn add_exclusion(&self, exclusion: &DiscoveryExclusion) -> StoreResult<()> {
        let mut state = self.state();
        if state.exclusions.iter().any(|e| e.path == exclusion.path) {
            return Err(StoreError::Conflict {
                reason: "duplicate exclusion",
            });
        }
        state.exclusions.push(exclusion.clone());
        Ok(())
    }

    fn remove_exclusion(&self, path: &Path) -> StoreResult<()> {
        let mut state = self.state();
        let before = state.exclusions.len();
        state.exclusions.retain(|e| e.path != path);
        if state.exclusions.len() == before {
            return Err(StoreError::NotFound {
                entity: "exclusion",
            });
        }
        Ok(())
    }
}

impl PreferencesStore for InMemoryStore {
    fn get_preference(&self, key: &str) -> StoreResult<Option<String>> {
        Ok(self.state().preferences.get(key).cloned())
    }

    fn set_preference(&self, key: &str, value: &str) -> StoreResult<()> {
        self.state()
            .preferences
            .insert(key.to_owned(), value.to_owned());
        Ok(())
    }
}

/// Scanner returning a canned report and canned probe results.
#[derive(Debug, Default)]
pub struct FakeScanner {
    pub report: Mutex<ScanReport>,
    pub states: Mutex<HashMap<PathBuf, CheckoutState>>,
    pub scans: AtomicUsize,
}

impl FakeScanner {
    pub fn finding(paths: &[&str]) -> Self {
        let scanner = Self::default();
        scanner.report.lock().unwrap().repositories = paths.iter().map(PathBuf::from).collect();
        scanner
    }
}

impl RepositoryScanner for FakeScanner {
    fn scan(&self, _request: &ScanRequest, cancel: &CancelToken) -> ScanReport {
        self.scans.fetch_add(1, Ordering::SeqCst);
        let mut report = self.report.lock().unwrap().clone();
        report.cancelled |= cancel.is_cancelled();
        report
    }

    fn probe(&self, path: &Path) -> CheckoutState {
        self.states
            .lock()
            .unwrap()
            .get(path)
            .copied()
            .unwrap_or(CheckoutState::PathMissing)
    }
}

/// Git double: canned answers, call counting and concurrency tracking.
#[derive(Debug, Default)]
pub struct FakeGit {
    pub remotes: Mutex<HashMap<PathBuf, GitResult<Vec<GitRemote>>>>,
    pub roots: Mutex<HashMap<PathBuf, GitResult<PathBuf>>>,
    pub snapshots: Mutex<HashMap<PathBuf, GitResult<RepositorySnapshot>>>,
    pub remote_calls: AtomicUsize,
    pub inspect_calls: AtomicUsize,
    pub delay: Duration,
    pub in_flight: AtomicUsize,
    pub max_in_flight: AtomicUsize,
}

impl FakeGit {
    pub fn with_remote(self, path: &str, url: Option<&str>) -> Self {
        let remotes = url
            .map(|url| GitRemote {
                name: "origin".to_owned(),
                fetch_url: Some(url.to_owned()),
                push_url: None,
            })
            .into_iter()
            .collect();
        self.remotes
            .lock()
            .unwrap()
            .insert(PathBuf::from(path), Ok(remotes));
        self
    }

    pub fn failing(self, path: &str, error: GitError) -> Self {
        self.remotes
            .lock()
            .unwrap()
            .insert(PathBuf::from(path), Err(error));
        self
    }
}

impl GitClient for FakeGit {
    fn version(&self) -> BoxFuture<'_, GitResult<GitVersion>> {
        Box::pin(async { Ok(GitVersion::new(2, 43, 0)) })
    }

    fn locate_work_tree<'a>(&'a self, path: &'a Path) -> BoxFuture<'a, GitResult<PathBuf>> {
        Box::pin(async move {
            self.roots
                .lock()
                .unwrap()
                .get(path)
                .cloned()
                .unwrap_or(Err(GitError::NotARepository))
        })
    }

    fn remotes<'a>(&'a self, root: &'a Path) -> BoxFuture<'a, GitResult<Vec<GitRemote>>> {
        Box::pin(async move {
            self.remote_calls.fetch_add(1, Ordering::SeqCst);
            let now = self.in_flight.fetch_add(1, Ordering::SeqCst) + 1;
            self.max_in_flight.fetch_max(now, Ordering::SeqCst);
            if !self.delay.is_zero() {
                tokio::time::sleep(self.delay).await;
            }
            self.in_flight.fetch_sub(1, Ordering::SeqCst);
            self.remotes
                .lock()
                .unwrap()
                .get(root)
                .cloned()
                .unwrap_or(Ok(Vec::new()))
        })
    }

    fn inspect<'a>(&'a self, path: &'a Path) -> BoxFuture<'a, GitResult<RepositorySnapshot>> {
        Box::pin(async move {
            self.inspect_calls.fetch_add(1, Ordering::SeqCst);
            let now = self.in_flight.fetch_add(1, Ordering::SeqCst) + 1;
            self.max_in_flight.fetch_max(now, Ordering::SeqCst);
            if !self.delay.is_zero() {
                tokio::time::sleep(self.delay).await;
            }
            self.in_flight.fetch_sub(1, Ordering::SeqCst);
            self.snapshots
                .lock()
                .unwrap()
                .get(path)
                .cloned()
                .unwrap_or(Err(GitError::InvalidOutput))
        })
    }
}

impl ProjectLinkStore for InMemoryStore {
    fn insert_link(&self, link: &ProjectRepositoryLink) -> StoreResult<()> {
        let mut state = self.state();
        let duplicate = state
            .links
            .iter()
            .any(|l| l.project_id == link.project_id && l.repository_id == link.repository_id);
        if duplicate {
            return Err(StoreError::Conflict {
                reason: "duplicate link",
            });
        }
        state.links.push(link.clone());
        Ok(())
    }

    fn delete_link(&self, project: ProjectId, repository: RepositoryId) -> StoreResult<()> {
        let mut state = self.state();
        let before = state.links.len();
        state
            .links
            .retain(|l| !(l.project_id == project && l.repository_id == repository));
        if state.links.len() == before {
            return Err(StoreError::NotFound { entity: "link" });
        }
        if let Some(p) = state.projects.get_mut(&project) {
            if p.primary_repository == Some(repository) {
                p.primary_repository = None;
            }
        }
        Ok(())
    }

    fn list_links_for_project(
        &self,
        project: ProjectId,
    ) -> StoreResult<Vec<ProjectRepositoryLink>> {
        let mut links: Vec<_> = self
            .state()
            .links
            .iter()
            .filter(|l| l.project_id == project)
            .cloned()
            .collect();
        links.sort_by_key(|l| l.position);
        Ok(links)
    }

    fn list_links_for_repository(
        &self,
        repository: RepositoryId,
    ) -> StoreResult<Vec<ProjectRepositoryLink>> {
        Ok(self
            .state()
            .links
            .iter()
            .filter(|l| l.repository_id == repository)
            .cloned()
            .collect())
    }
}

/// History double: serves slices of a canned commit list.
#[derive(Debug, Default)]
pub struct FakeHistory {
    commits: Vec<CommitSummary>,
    failure: Option<GitError>,
    pub calls: AtomicUsize,
    last: Mutex<Option<LogRequest>>,
}

impl FakeHistory {
    pub fn with_commits(commits: Vec<CommitSummary>) -> Self {
        Self {
            commits,
            ..Self::default()
        }
    }

    pub fn failing(error: GitError) -> Self {
        Self {
            failure: Some(error),
            ..Self::default()
        }
    }

    pub fn last_request(&self) -> Option<LogRequest> {
        self.last.lock().unwrap().clone()
    }

    fn outcome<T>(&self, value: T) -> GitResult<T> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        self.failure.clone().map_or(Ok(value), Err)
    }
}

impl GitHistory for FakeHistory {
    fn refs<'a>(&'a self, _repo: &'a Path) -> BoxFuture<'a, GitResult<Vec<GitRef>>> {
        Box::pin(async move { self.outcome(Vec::new()) })
    }

    fn log<'a>(
        &'a self,
        _repo: &'a Path,
        request: &'a LogRequest,
    ) -> BoxFuture<'a, GitResult<Vec<CommitSummary>>> {
        Box::pin(async move {
            *self.last.lock().unwrap() = Some(request.clone());
            let page = self
                .commits
                .iter()
                .skip(request.skip)
                .take(request.limit)
                .cloned()
                .collect();
            self.outcome(page)
        })
    }

    fn commit_details<'a>(
        &'a self,
        _repo: &'a Path,
        _id: &'a CommitId,
        _parent: ParentChoice,
    ) -> BoxFuture<'a, GitResult<CommitDetails>> {
        Box::pin(async move { Err(GitError::InvalidOutput) })
    }

    fn file_diff<'a>(
        &'a self,
        _repo: &'a Path,
        _source: &'a DiffSource,
        _file: &'a FileChange,
    ) -> BoxFuture<'a, GitResult<FileDiff>> {
        Box::pin(async move { self.outcome(FileDiff::default()) })
    }

    fn working_tree<'a>(&'a self, _repo: &'a Path) -> BoxFuture<'a, GitResult<WorkingTreeChanges>> {
        Box::pin(async move { self.outcome(WorkingTreeChanges::default()) })
    }

    fn compare<'a>(
        &'a self,
        _repo: &'a Path,
        _left: &'a str,
        _right: &'a str,
    ) -> BoxFuture<'a, GitResult<BranchComparison>> {
        Box::pin(async move {
            self.outcome(BranchComparison {
                left_only: 0,
                right_only: 0,
            })
        })
    }
}

/// Credential store double with switchable failure.
#[derive(Debug)]
pub struct FakeCredentials {
    kind: StorageKind,
    secrets: Mutex<HashMap<String, SecretToken>>,
    pub fail_saving: std::sync::atomic::AtomicBool,
}

impl FakeCredentials {
    pub fn new(kind: StorageKind) -> Self {
        Self {
            kind,
            secrets: Mutex::default(),
            fail_saving: std::sync::atomic::AtomicBool::new(false),
        }
    }

    pub fn stored(&self, account: &str) -> Option<SecretToken> {
        self.secrets.lock().unwrap().get(account).cloned()
    }
}

impl CredentialStore for FakeCredentials {
    fn kind(&self) -> StorageKind {
        self.kind
    }

    fn save(&self, account: &str, token: &SecretToken) -> CredentialResult<()> {
        if self.fail_saving.load(Ordering::SeqCst) {
            return Err(CredentialError::Unavailable);
        }
        self.secrets
            .lock()
            .unwrap()
            .insert(account.to_owned(), token.clone());
        Ok(())
    }

    fn load(&self, account: &str) -> CredentialResult<Option<SecretToken>> {
        Ok(self.secrets.lock().unwrap().get(account).cloned())
    }

    fn delete(&self, account: &str) -> CredentialResult<()> {
        self.secrets.lock().unwrap().remove(account);
        Ok(())
    }
}

/// GitHub auth double: scripted device-code polls and known tokens.
#[derive(Debug)]
pub struct FakeGitHub {
    pub available: bool,
    pub device: Mutex<GitHubResult<DeviceCode>>,
    pub polls: Mutex<VecDeque<GitHubResult<DevicePoll>>>,
    pub poll_times: Mutex<Vec<tokio::time::Instant>>,
    pub accounts: Mutex<HashMap<String, GitHubResult<GitHubAccountInfo>>>,
}

impl FakeGitHub {
    pub fn new() -> Self {
        let device = DeviceCode {
            device_code: SecretToken::new("device-secret").unwrap(),
            user_code: "ABCD-1234".to_owned(),
            verification_uri: "https://github.com/login/device".to_owned(),
            expires_in: Duration::from_secs(900),
            interval: Duration::from_secs(5),
        };
        Self {
            available: true,
            device: Mutex::new(Ok(device)),
            polls: Mutex::default(),
            poll_times: Mutex::default(),
            accounts: Mutex::default(),
        }
    }

    pub fn knows_token(self, token: &str, login: &str) -> Self {
        self.accounts.lock().unwrap().insert(
            token.to_owned(),
            Ok(GitHubAccountInfo {
                login: login.to_owned(),
                id: 7,
            }),
        );
        self
    }

    pub fn script(self, polls: Vec<GitHubResult<DevicePoll>>) -> Self {
        *self.polls.lock().unwrap() = polls.into();
        self
    }
}

impl GitHubAuthApi for FakeGitHub {
    fn device_flow_available(&self) -> bool {
        self.available
    }

    fn request_device_code(&self) -> BoxFuture<'_, GitHubResult<DeviceCode>> {
        Box::pin(async move { self.device.lock().unwrap().clone() })
    }

    fn poll_device_code<'a>(
        &'a self,
        _code: &'a DeviceCode,
    ) -> BoxFuture<'a, GitHubResult<DevicePoll>> {
        Box::pin(async move {
            self.poll_times
                .lock()
                .unwrap()
                .push(tokio::time::Instant::now());
            self.polls
                .lock()
                .unwrap()
                .pop_front()
                .unwrap_or(Ok(DevicePoll::Pending))
        })
    }

    fn account<'a>(
        &'a self,
        token: &'a SecretToken,
    ) -> BoxFuture<'a, GitHubResult<GitHubAccountInfo>> {
        Box::pin(async move {
            self.accounts
                .lock()
                .unwrap()
                .get(token.expose())
                .cloned()
                .unwrap_or(Err(GitHubError::Unauthorized))
        })
    }
}

/// A clock the test moves by hand.
#[derive(Debug, Default)]
pub struct ManualClock(AtomicI64);

impl ManualClock {
    pub fn at(millis: i64) -> Self {
        Self(AtomicI64::new(millis))
    }

    pub fn set(&self, millis: i64) {
        self.0.store(millis, Ordering::SeqCst);
    }
}

impl Clock for ManualClock {
    fn now(&self) -> Timestamp {
        Timestamp::from_unix_millis(self.0.load(Ordering::SeqCst))
    }
}

impl RemoteInventoryStore for InMemoryStore {
    fn load_sync_state(&self, provider: Provider) -> StoreResult<RemoteSyncState> {
        Ok(self
            .state()
            .sync
            .clone()
            .unwrap_or_else(|| RemoteSyncState::never(provider)))
    }

    fn load_listing_pages(
        &self,
        _provider: Provider,
        account_id: u64,
    ) -> StoreResult<Vec<ListingPage>> {
        let state = self.state();
        let belongs = state.sync.as_ref().and_then(|sync| sync.account_id) == Some(account_id);
        Ok(if belongs {
            state.pages.clone()
        } else {
            Vec::new()
        })
    }

    fn apply_listing(&self, update: &ListingUpdate) -> StoreResult<()> {
        let mut state = self.state();
        // Validate everything first: all or nothing, like a transaction.
        let taken = |state: &State, id: &str, except: Option<RepositoryId>| {
            state.repositories.values().any(|repository| {
                Some(repository.id) != except
                    && repository
                        .remote
                        .as_ref()
                        .and_then(|remote| remote.remote_id.as_deref())
                        == Some(id)
            })
        };
        for repository in &update.insert {
            let id = repository
                .remote
                .as_ref()
                .and_then(|remote| remote.remote_id.as_deref());
            if id.is_some_and(|id| taken(&state, id, None)) {
                return Err(StoreError::Conflict {
                    reason: "a repository with this remote id already exists",
                });
            }
        }
        for repository in &update.update {
            if !state.repositories.contains_key(&repository.id) {
                return Err(StoreError::NotFound {
                    entity: "repository",
                });
            }
        }
        for repository in &update.insert {
            state.repositories.insert(
                repository.id,
                Repository {
                    pinned_at: None,
                    ..repository.clone()
                },
            );
        }
        for repository in &update.update {
            // The pin is not part of an update (see `update_repository`).
            let pinned_at = state.repositories[&repository.id].pinned_at;
            state.repositories.insert(
                repository.id,
                Repository {
                    pinned_at,
                    ..repository.clone()
                },
            );
        }
        state.pages = update.pages.clone();
        state.sync = Some(update.state.clone());
        Ok(())
    }

    fn save_sync_state(&self, new_state: &RemoteSyncState) -> StoreResult<()> {
        self.state().sync = Some(new_state.clone());
        Ok(())
    }

    fn clear_listing_cache(&self, _provider: Provider) -> StoreResult<()> {
        let mut state = self.state();
        state.pages.clear();
        if let Some(sync) = state.sync.as_mut() {
            sync.account_id = None;
        }
        Ok(())
    }
}

/// A `GitHubApi` double that returns scripted listings and can be held
/// mid-call.
#[derive(Debug, Default)]
pub struct FakeGitHubApi {
    pub listings: Mutex<VecDeque<GitHubResult<RepositoryListing>>>,
    /// How many pages each call was offered from the cache.
    pub offered: Mutex<Vec<usize>>,
    /// When set, a call waits here until the test releases it.
    pub gate: Option<Arc<tokio::sync::Notify>>,
    /// Signalled when a call has started (so a test can act "during" it).
    pub started: Arc<tokio::sync::Notify>,
}

impl FakeGitHubApi {
    pub fn returning(listings: Vec<GitHubResult<RepositoryListing>>) -> Self {
        Self {
            listings: Mutex::new(listings.into()),
            ..Self::default()
        }
    }

    pub fn calls(&self) -> usize {
        self.offered.lock().unwrap().len()
    }
}

impl GitHubApi for FakeGitHubApi {
    fn list_repositories<'a>(
        &'a self,
        _token: &'a SecretToken,
        previous: &'a [ListingPage],
    ) -> BoxFuture<'a, GitHubResult<RepositoryListing>> {
        Box::pin(async move {
            self.offered.lock().unwrap().push(previous.len());
            self.started.notify_one();
            if let Some(gate) = &self.gate {
                gate.notified().await;
            }
            self.listings
                .lock()
                .unwrap()
                .pop_front()
                .unwrap_or(Err(GitHubError::Network))
        })
    }
}

/// A `GitFetch` double that records calls and can be held mid-fetch.
#[derive(Debug, Default)]
pub struct FakeFetch {
    /// `(path, remote, token offered)` for every call.
    pub calls: Mutex<Vec<(PathBuf, String, Option<String>)>>,
    pub result: Mutex<Option<GitResult<()>>>,
    pub gate: Option<Arc<tokio::sync::Notify>>,
    pub started: Arc<tokio::sync::Notify>,
}

impl GitFetch for FakeFetch {
    fn fetch<'a>(
        &'a self,
        root: &'a Path,
        remote: &'a str,
        token: Option<&'a SecretToken>,
    ) -> BoxFuture<'a, GitResult<()>> {
        Box::pin(async move {
            self.calls.lock().unwrap().push((
                root.to_owned(),
                remote.to_owned(),
                token.map(|t| t.expose().to_owned()),
            ));
            self.started.notify_one();
            if let Some(gate) = &self.gate {
                gate.notified().await;
            }
            self.result.lock().unwrap().clone().unwrap_or(Ok(()))
        })
    }
}

impl InMemoryStore {
    /// The repositories linked to `project`.
    fn repositories_of(&self, project: ProjectId) -> Vec<RepositoryId> {
        self.state()
            .links
            .iter()
            .filter(|link| link.project_id == project)
            .map(|link| link.repository_id)
            .collect()
    }

    /// Summaries of the entries `keep` accepts, newest change first, at most
    /// `limit` (the order the SQLite adapter promises).
    fn summaries(&self, limit: usize, keep: impl Fn(&JournalEntry) -> bool) -> Vec<EntrySummary> {
        let mut found: Vec<EntrySummary> = self
            .state()
            .journal
            .values()
            .filter(|entry| keep(entry))
            .map(|entry| EntrySummary {
                id: entry.id,
                title: entry.title.clone(),
                follow_up: entry.follow_up,
                updated_at: entry.updated_at,
            })
            .collect();
        found.sort_by(|a, b| {
            b.updated_at
                .cmp(&a.updated_at)
                .then_with(|| b.id.to_string().cmp(&a.id.to_string()))
        });
        found.truncate(limit);
        found
    }

    /// Whether the entry's project and repository exist (the database would
    /// refuse it otherwise).
    fn journal_links_exist(state: &State, entry: &JournalEntry) -> bool {
        entry
            .project
            .is_none_or(|id| state.projects.contains_key(&id))
            && entry
                .repository
                .is_none_or(|id| state.repositories.contains_key(&id))
    }
}

impl JournalStore for InMemoryStore {
    fn insert_entry(&self, entry: &JournalEntry) -> StoreResult<()> {
        let mut state = self.state();
        if !Self::journal_links_exist(&state, entry) {
            return Err(StoreError::Conflict {
                reason: "the project or repository does not exist",
            });
        }
        state.journal.insert(entry.id, entry.clone());
        Ok(())
    }

    fn update_entry(&self, entry: &JournalEntry) -> StoreResult<()> {
        let mut state = self.state();
        if !state.journal.contains_key(&entry.id) {
            return Err(StoreError::NotFound {
                entity: "journal entry",
            });
        }
        if !Self::journal_links_exist(&state, entry) {
            return Err(StoreError::Conflict {
                reason: "the project or repository does not exist",
            });
        }
        state.journal.insert(entry.id, entry.clone());
        Ok(())
    }

    fn delete_entry(&self, id: JournalEntryId) -> StoreResult<()> {
        let mut state = self.state();
        state.journal.remove(&id).ok_or(StoreError::NotFound {
            entity: "journal entry",
        })?;
        for decision in state.decisions.values_mut() {
            decision.related_entries.retain(|e| *e != id);
        }
        for action in state.actions.values_mut() {
            if action.journal_entry == Some(id) {
                action.journal_entry = None;
            }
        }
        for task in &mut state.tasks {
            if task.journal_entry == Some(id) {
                task.journal_entry = None;
            }
        }
        Ok(())
    }

    fn get_entry(&self, id: JournalEntryId) -> StoreResult<Option<JournalEntry>> {
        Ok(self.state().journal.get(&id).cloned())
    }

    fn list_entries(&self) -> StoreResult<Vec<JournalEntry>> {
        let mut entries: Vec<JournalEntry> = self.state().journal.values().cloned().collect();
        entries.sort_by(|a, b| {
            b.updated_at
                .cmp(&a.updated_at)
                .then_with(|| b.id.to_string().cmp(&a.id.to_string()))
        });
        Ok(entries)
    }

    fn list_entries_for_commit(
        &self,
        commit: &str,
        repository: Option<RepositoryId>,
    ) -> StoreResult<Vec<EntrySummary>> {
        let commit = commit.to_ascii_lowercase();
        let mut found: Vec<EntrySummary> = self
            .state()
            .journal
            .values()
            .filter(|entry| {
                entry
                    .commit
                    .as_ref()
                    .is_some_and(|stored| commit.starts_with(stored.as_str()))
                    && entry
                        .repository
                        .is_none_or(|named| Some(named) == repository)
            })
            .map(|entry| EntrySummary {
                id: entry.id,
                title: entry.title.clone(),
                follow_up: entry.follow_up,
                updated_at: entry.updated_at,
            })
            .collect();
        found.sort_by(|a, b| {
            b.updated_at
                .cmp(&a.updated_at)
                .then_with(|| b.id.to_string().cmp(&a.id.to_string()))
        });
        found.truncate(MAX_NOTES_PER_COMMIT);
        Ok(found)
    }

    fn list_recent_entries(&self, limit: usize) -> StoreResult<Vec<EntrySummary>> {
        Ok(self.summaries(limit, |_| true))
    }

    fn list_open_follow_ups(&self, limit: usize) -> StoreResult<Vec<EntrySummary>> {
        Ok(self.summaries(limit, |entry| entry.follow_up == FollowUp::Open))
    }

    fn list_recent_entries_in_project(
        &self,
        project: ProjectId,
        limit: usize,
    ) -> StoreResult<Vec<EntrySummary>> {
        let linked = self.repositories_of(project);
        Ok(self.summaries(limit, |entry| belongs_to(entry, project, &linked)))
    }

    fn list_open_follow_ups_in_project(
        &self,
        project: ProjectId,
        limit: usize,
    ) -> StoreResult<Vec<EntrySummary>> {
        let linked = self.repositories_of(project);
        Ok(self.summaries(limit, |entry| {
            entry.follow_up == FollowUp::Open && belongs_to(entry, project, &linked)
        }))
    }

    fn list_tags(&self) -> StoreResult<Vec<TagCount>> {
        let mut counts: HashMap<Tag, u32> = HashMap::new();
        for tag in self.state().journal.values().flat_map(|e| e.tags.iter()) {
            *counts.entry(tag.clone()).or_default() += 1;
        }
        let mut counted: Vec<TagCount> = counts
            .into_iter()
            .map(|(tag, entries)| TagCount { tag, entries })
            .collect();
        counted.sort_by(|a, b| {
            b.entries
                .cmp(&a.entries)
                .then_with(|| a.tag.as_str().cmp(b.tag.as_str()))
        });
        Ok(counted)
    }
}

impl InMemoryStore {
    /// Whether everything the decision refers to exists (the database would
    /// refuse it otherwise).
    fn decision_links_exist(state: &State, decision: &Decision) -> bool {
        state.projects.contains_key(&decision.project)
            && decision
                .repository
                .is_none_or(|id| state.repositories.contains_key(&id))
            && decision
                .superseded_by
                .is_none_or(|id| state.decisions.contains_key(&id))
            && decision
                .related_entries
                .iter()
                .all(|id| state.journal.contains_key(id))
    }
}

impl DecisionStore for InMemoryStore {
    fn next_decision_number(&self, project: ProjectId) -> StoreResult<DecisionNumber> {
        let used = self
            .state()
            .decision_counters
            .get(&project)
            .copied()
            .unwrap_or(0);
        DecisionNumber::new(used + 1).ok_or(StoreError::Conflict {
            reason: "the project has no decision numbers left",
        })
    }

    fn insert_decision(&self, decision: &Decision) -> StoreResult<()> {
        let mut state = self.state();
        let used = state
            .decision_counters
            .get(&decision.project)
            .copied()
            .unwrap_or(0);
        if decision.number.get() != used + 1 {
            return Err(StoreError::Conflict {
                reason: "the decision number is no longer the next one",
            });
        }
        if !Self::decision_links_exist(&state, decision) {
            return Err(StoreError::Conflict {
                reason: "something the decision refers to does not exist",
            });
        }
        state
            .decision_counters
            .insert(decision.project, decision.number.get());
        state.decisions.insert(decision.id, decision.clone());
        Ok(())
    }

    fn update_decision(&self, decision: &Decision) -> StoreResult<()> {
        let mut state = self.state();
        let Some(stored) = state.decisions.get(&decision.id) else {
            return Err(StoreError::NotFound { entity: "decision" });
        };
        // Number and project are never written.
        let (number, project) = (stored.number, stored.project);
        if !Self::decision_links_exist(&state, decision) {
            return Err(StoreError::Conflict {
                reason: "something the decision refers to does not exist",
            });
        }
        let mut written = decision.clone();
        written.number = number;
        written.project = project;
        state.decisions.insert(decision.id, written);
        Ok(())
    }

    fn delete_decision(&self, id: DecisionId) -> StoreResult<()> {
        let mut state = self.state();
        state
            .decisions
            .remove(&id)
            .ok_or(StoreError::NotFound { entity: "decision" })?;
        for decision in state.decisions.values_mut() {
            if decision.superseded_by == Some(id) {
                decision.superseded_by = None;
            }
        }
        for action in state.actions.values_mut() {
            if action.decision == Some(id) {
                action.decision = None;
            }
        }
        for task in &mut state.tasks {
            if task.decision == Some(id) {
                task.decision = None;
            }
        }
        Ok(())
    }

    fn get_decision(&self, id: DecisionId) -> StoreResult<Option<Decision>> {
        Ok(self.state().decisions.get(&id).cloned())
    }

    fn list_decisions(&self) -> StoreResult<Vec<Decision>> {
        let mut decisions: Vec<Decision> = self.state().decisions.values().cloned().collect();
        decisions.sort_by(|a, b| {
            b.updated_at
                .cmp(&a.updated_at)
                .then_with(|| b.id.to_string().cmp(&a.id.to_string()))
        });
        Ok(decisions)
    }

    fn list_decisions_linking(&self, entry: JournalEntryId) -> StoreResult<Vec<DecisionSummary>> {
        let mut found: Vec<(Timestamp, DecisionSummary)> = self
            .state()
            .decisions
            .values()
            .filter(|decision| decision.related_entries.contains(&entry))
            .map(|decision| {
                (
                    decision.updated_at,
                    DecisionSummary {
                        id: decision.id,
                        project: decision.project,
                        number: decision.number,
                        title: decision.title.clone(),
                        status: decision.status,
                    },
                )
            })
            .collect();
        found.sort_by(|(a_time, a), (b_time, b)| {
            b_time
                .cmp(a_time)
                .then_with(|| b.id.to_string().cmp(&a.id.to_string()))
        });
        Ok(found.into_iter().map(|(_, summary)| summary).collect())
    }

    fn list_recent_decisions_in_project(
        &self,
        project: ProjectId,
        limit: usize,
    ) -> StoreResult<Vec<RecentDecision>> {
        let mut found = self.list_recent_decisions(usize::MAX)?;
        found.retain(|recent| recent.summary.project == project);
        found.truncate(limit);
        Ok(found)
    }

    fn list_recent_decisions(&self, limit: usize) -> StoreResult<Vec<RecentDecision>> {
        let mut found: Vec<RecentDecision> = self
            .state()
            .decisions
            .values()
            .map(|decision| RecentDecision {
                summary: DecisionSummary {
                    id: decision.id,
                    project: decision.project,
                    number: decision.number,
                    title: decision.title.clone(),
                    status: decision.status,
                },
                updated_at: decision.updated_at,
            })
            .collect();
        found.sort_by(|a, b| {
            b.updated_at
                .cmp(&a.updated_at)
                .then_with(|| b.summary.id.to_string().cmp(&a.summary.id.to_string()))
        });
        found.truncate(limit);
        Ok(found)
    }
}

impl InMemoryStore {
    /// Whether everything the action refers to exists (the database would
    /// refuse it otherwise).
    fn action_links_exist(state: &State, action: &NextAction) -> bool {
        action
            .project
            .is_none_or(|id| state.projects.contains_key(&id))
            && action
                .repository
                .is_none_or(|id| state.repositories.contains_key(&id))
            && action
                .journal_entry
                .is_none_or(|id| state.journal.contains_key(&id))
            && action
                .decision
                .is_none_or(|id| state.decisions.contains_key(&id))
            && action
                .task
                .is_none_or(|id| state.tasks.iter().any(|t| t.id == id))
    }
}

impl NextActionStore for InMemoryStore {
    fn insert_action(&self, action: &NextAction) -> StoreResult<()> {
        let mut state = self.state();
        if !Self::action_links_exist(&state, action) {
            return Err(StoreError::Conflict {
                reason: "something the next action refers to does not exist",
            });
        }
        state.actions.insert(action.id, action.clone());
        Ok(())
    }

    fn update_action(&self, action: &NextAction) -> StoreResult<()> {
        let mut state = self.state();
        if !state.actions.contains_key(&action.id) {
            return Err(StoreError::NotFound {
                entity: "next action",
            });
        }
        if !Self::action_links_exist(&state, action) {
            return Err(StoreError::Conflict {
                reason: "something the next action refers to does not exist",
            });
        }
        state.actions.insert(action.id, action.clone());
        Ok(())
    }

    fn delete_action(&self, id: NextActionId) -> StoreResult<()> {
        self.state()
            .actions
            .remove(&id)
            .map(|_| ())
            .ok_or(StoreError::NotFound {
                entity: "next action",
            })
    }

    fn get_action(&self, id: NextActionId) -> StoreResult<Option<NextAction>> {
        Ok(self.state().actions.get(&id).cloned())
    }

    fn list_actions(&self, scope: ActionScope) -> StoreResult<Vec<NextAction>> {
        let mut actions: Vec<NextAction> = self
            .state()
            .actions
            .values()
            .filter(|a| match scope {
                ActionScope::All => true,
                ActionScope::Project(id) => a.project == Some(id),
                ActionScope::Repository(id) => a.repository == Some(id),
                ActionScope::JournalEntry(id) => a.journal_entry == Some(id),
                ActionScope::Decision(id) => a.decision == Some(id),
                ActionScope::Task(id) => a.task == Some(id),
            })
            .cloned()
            .collect();
        actions.sort_by(|a, b| {
            // Open first (oldest first); then done, newest completion first.
            a.completed_at
                .is_some()
                .cmp(&b.completed_at.is_some())
                .then_with(|| match (a.completed_at, b.completed_at) {
                    (Some(x), Some(y)) => y.cmp(&x),
                    _ => a.created_at.cmp(&b.created_at),
                })
                .then_with(|| a.id.to_string().cmp(&b.id.to_string()))
        });
        Ok(actions)
    }

    fn decision_project(&self, decision: DecisionId) -> StoreResult<Option<ProjectId>> {
        Ok(self.state().decisions.get(&decision).map(|d| d.project))
    }

    fn task_project(&self, task: TaskId) -> StoreResult<Option<ProjectId>> {
        let state = self.state();
        Ok(state
            .tasks
            .iter()
            .find(|t| t.id == task)
            .and_then(|t| state.columns.iter().find(|c| c.id == t.column))
            .map(|c| c.project))
    }
}

/// Whether an entry belongs to `project`: it names the project, or names a
/// repository that is linked to it (the rule the SQLite adapter applies).
fn belongs_to(entry: &JournalEntry, project: ProjectId, linked: &[RepositoryId]) -> bool {
    entry.project == Some(project)
        || entry
            .repository
            .is_some_and(|repository| linked.contains(&repository))
}

impl InMemoryStore {
    fn task_links_exist(state: &State, task: &Task) -> bool {
        task.repository
            .is_none_or(|id| state.repositories.contains_key(&id))
            && task
                .journal_entry
                .is_none_or(|id| state.journal.contains_key(&id))
            && task
                .decision
                .is_none_or(|id| state.decisions.contains_key(&id))
    }

    /// The tasks of a column, in order, as ids.
    fn column_task_ids(state: &State, column: ColumnId) -> Vec<TaskId> {
        state
            .tasks
            .iter()
            .filter(|t| t.column == column)
            .map(|t| t.id)
            .collect()
    }
}

impl KanbanStore for InMemoryStore {
    fn seed_columns(&self, project: ProjectId, columns: &[Column]) -> StoreResult<bool> {
        let mut state = self.state();
        if !state.projects.contains_key(&project) {
            return Err(StoreError::Conflict {
                reason: "the project does not exist",
            });
        }
        if state.columns.iter().any(|c| c.project == project) {
            return Ok(false);
        }
        state.columns.extend(columns.iter().cloned());
        Ok(true)
    }

    fn list_columns(&self, project: ProjectId) -> StoreResult<Vec<Column>> {
        Ok(self
            .state()
            .columns
            .iter()
            .filter(|c| c.project == project)
            .cloned()
            .collect())
    }

    fn get_column(&self, id: ColumnId) -> StoreResult<Option<Column>> {
        Ok(self.state().columns.iter().find(|c| c.id == id).cloned())
    }

    fn insert_column(&self, column: &Column) -> StoreResult<()> {
        let mut state = self.state();
        if !state.projects.contains_key(&column.project) {
            return Err(StoreError::Conflict {
                reason: "the project does not exist",
            });
        }
        let taken = state
            .columns
            .iter()
            .any(|c| c.project == column.project && c.name == column.name);
        if taken {
            return Err(StoreError::Conflict {
                reason: "a column with that name exists",
            });
        }
        state.columns.push(column.clone());
        Ok(())
    }

    fn update_column(&self, column: &Column) -> StoreResult<()> {
        let mut state = self.state();
        let taken = state
            .columns
            .iter()
            .any(|c| c.id != column.id && c.project == column.project && c.name == column.name);
        let Some(slot) = state.columns.iter().position(|c| c.id == column.id) else {
            return Err(StoreError::NotFound { entity: "column" });
        };
        if taken {
            return Err(StoreError::Conflict {
                reason: "a column with that name exists",
            });
        }
        let stored = &mut state.columns[slot];
        stored.name = column.name.clone();
        stored.color = column.color;
        stored.updated_at = column.updated_at;
        Ok(())
    }

    fn move_column(&self, id: ColumnId, index: usize) -> StoreResult<()> {
        let mut state = self.state();
        let Some(project) = state.columns.iter().find(|c| c.id == id).map(|c| c.project) else {
            return Err(StoreError::NotFound { entity: "column" });
        };
        let slots: Vec<usize> = (0..state.columns.len())
            .filter(|&i| state.columns[i].project == project)
            .collect();
        let mut order: Vec<ColumnId> = slots.iter().map(|&i| state.columns[i].id).collect();
        crate::kanban::place(&mut order, id, index);
        let before = state.columns.clone();
        for (slot, id) in slots.into_iter().zip(order) {
            if let Some(column) = before.iter().find(|c| c.id == id) {
                state.columns[slot] = column.clone();
            }
        }
        Ok(())
    }

    fn delete_column(&self, id: ColumnId) -> StoreResult<()> {
        let mut state = self.state();
        if state.tasks.iter().any(|t| t.column == id) {
            return Err(StoreError::Conflict {
                reason: "the column still holds tasks",
            });
        }
        let before = state.columns.len();
        state.columns.retain(|c| c.id != id);
        if state.columns.len() == before {
            return Err(StoreError::NotFound { entity: "column" });
        }
        Ok(())
    }

    fn list_tasks(&self, project: ProjectId) -> StoreResult<Vec<Task>> {
        let state = self.state();
        Ok(state
            .columns
            .iter()
            .filter(|c| c.project == project)
            .flat_map(|c| state.tasks.iter().filter(move |t| t.column == c.id))
            .cloned()
            .collect())
    }

    fn get_task(&self, id: TaskId) -> StoreResult<Option<Task>> {
        Ok(self.state().tasks.iter().find(|t| t.id == id).cloned())
    }

    fn insert_task(&self, task: &Task) -> StoreResult<()> {
        let mut state = self.state();
        let column_exists = state.columns.iter().any(|c| c.id == task.column);
        if !column_exists || !Self::task_links_exist(&state, task) {
            return Err(StoreError::Conflict {
                reason: "something the task refers to does not exist",
            });
        }
        state.tasks.push(task.clone());
        Ok(())
    }

    fn update_task(&self, task: &Task) -> StoreResult<()> {
        let mut state = self.state();
        let Some(slot) = state.tasks.iter().position(|t| t.id == task.id) else {
            return Err(StoreError::NotFound { entity: "task" });
        };
        if !Self::task_links_exist(&state, task) {
            return Err(StoreError::Conflict {
                reason: "something the task refers to does not exist",
            });
        }
        let column = state.tasks[slot].column;
        state.tasks[slot] = Task {
            column,
            ..task.clone()
        };
        Ok(())
    }

    fn move_task(&self, id: TaskId, column: ColumnId, index: usize) -> StoreResult<()> {
        let mut state = self.state();
        let Some(slot) = state.tasks.iter().position(|t| t.id == id) else {
            return Err(StoreError::NotFound { entity: "task" });
        };
        if !state.columns.iter().any(|c| c.id == column) {
            return Err(StoreError::Conflict {
                reason: "the column does not exist",
            });
        }
        let mut task = state.tasks.remove(slot);
        task.column = column;
        state.tasks.push(task);
        let mut order = Self::column_task_ids(&state, column);
        crate::kanban::place(&mut order, id, index);
        let mut moved: Vec<Task> = Vec::new();
        for id in order {
            if let Some(slot) = state.tasks.iter().position(|t| t.id == id) {
                moved.push(state.tasks.remove(slot));
            }
        }
        state.tasks.extend(moved);
        Ok(())
    }

    fn delete_task(&self, id: TaskId) -> StoreResult<()> {
        let mut state = self.state();
        let before = state.tasks.len();
        state.tasks.retain(|t| t.id != id);
        if state.tasks.len() == before {
            return Err(StoreError::NotFound { entity: "task" });
        }
        // Like the database: an action only loses its link to the task.
        for action in state.actions.values_mut() {
            if action.task == Some(id) {
                action.task = None;
            }
        }
        Ok(())
    }

    fn decision_project(&self, decision: DecisionId) -> StoreResult<Option<ProjectId>> {
        Ok(self.state().decisions.get(&decision).map(|d| d.project))
    }
}
