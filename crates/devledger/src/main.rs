//! Composition root: wires infrastructure, the Tokio runtime and the GTK UI.

use std::process::ExitCode;
use std::sync::Arc;

use devledger_application::AppServices;
use devledger_application::decisions::DecisionService;
use devledger_application::discovery::{DiscoveryConfig, DiscoveryService};
use devledger_application::export::ExportService;
use devledger_application::fetch::FetchService;
use devledger_application::github::GitHubAccountService;
use devledger_application::history::HistoryService;
use devledger_application::journal::JournalService;
use devledger_application::kanban::KanbanService;
use devledger_application::next_actions::NextActionService;
use devledger_application::overview::OverviewService;
use devledger_application::ports::{Clock, CredentialStore, GitHubApi, GitHubAuthApi};
use devledger_application::preferences::PreferencesService;
use devledger_application::projects::ProjectService;
use devledger_application::remote::RemoteInventoryService;
use devledger_application::repositories::RepositoryService;
use devledger_application::search::SearchService;
use devledger_application::status::StatusService;
use devledger_infrastructure::clock::SystemClock;
use devledger_infrastructure::credentials;
use devledger_infrastructure::discovery::FsScanner;
use devledger_infrastructure::export::FilesystemExporter;
use devledger_infrastructure::git::{GitCli, GitCliConfig};
use devledger_infrastructure::github::{
    GitHubAuthClient, GitHubEndpoints, GitHubRestClient, UnavailableGitHub,
};
use devledger_infrastructure::logging;
use devledger_infrastructure::paths::AppDirs;
use devledger_infrastructure::persistence::SqliteStore;

/// Worker threads for Git, `SQLite` and HTTP work. Bounded on purpose; the GTK
/// main thread must never be starved by background activity.
const BACKGROUND_WORKER_THREADS: usize = 4;

/// Repositories whose live status is read at the same time.
const STATUS_CONCURRENCY: usize = 4;

/// Service name under which secrets are filed in the system keyring.
const KEYRING_SERVICE: &str = "devledger";

/// Public identifier of the GitHub App DevLedger signs in through. It is not
/// a secret. Set `DEVLEDGER_GITHUB_CLIENT_ID` at run time, or at build time to
/// bake it into a release build. Without one, signing in with an access
/// token still works.
fn github_client_id() -> Option<String> {
    std::env::var("DEVLEDGER_GITHUB_CLIENT_ID")
        .ok()
        .or_else(|| option_env!("DEVLEDGER_GITHUB_CLIENT_ID").map(str::to_owned))
        .filter(|id| !id.trim().is_empty())
}

/// GitHub's addresses. `DEVLEDGER_GITHUB_WEB_URL` and `DEVLEDGER_GITHUB_API_URL`
/// override them (for GitHub Enterprise or testing); they must use https, or
/// http on localhost.
fn github_endpoints() -> GitHubEndpoints {
    match (
        std::env::var("DEVLEDGER_GITHUB_WEB_URL"),
        std::env::var("DEVLEDGER_GITHUB_API_URL"),
    ) {
        (Ok(web), Ok(api)) => GitHubEndpoints::custom(&web, &api).unwrap_or_else(|error| {
            tracing::error!(%error, "ignoring invalid GitHub address overrides");
            GitHubEndpoints::production()
        }),
        _ => GitHubEndpoints::production(),
    }
}

/// The two GitHub clients (sign-in and repository listing). Both are the
/// "unavailable" stand-in if either cannot be set up, so GitHub features turn
/// off together rather than half-working.
fn github_clients(endpoints: &GitHubEndpoints) -> (Arc<dyn GitHubAuthApi>, Arc<dyn GitHubApi>) {
    let scope = std::env::var("DEVLEDGER_GITHUB_SCOPE").ok();
    let auth = GitHubAuthClient::new(endpoints.clone(), github_client_id(), scope);
    let rest = GitHubRestClient::new(endpoints.clone());
    match (auth, rest) {
        (Ok(auth), Ok(rest)) => (Arc::new(auth), Arc::new(rest)),
        (Err(error), _) | (_, Err(error)) => {
            tracing::error!(%error, "could not set up the GitHub client; GitHub features are off");
            (Arc::new(UnavailableGitHub), Arc::new(UnavailableGitHub))
        }
    }
}

/// Wires every use-case service to the adapters that implement its ports.
fn build_services(
    store: &Arc<SqliteStore>,
    git: &Arc<GitCli>,
    secrets: Arc<dyn CredentialStore>,
    endpoints: &GitHubEndpoints,
) -> AppServices {
    let clock: Arc<dyn Clock> = Arc::new(SystemClock);
    let scanner = Arc::new(FsScanner::default());
    let (github_auth, github_rest) = github_clients(endpoints);
    let github = GitHubAccountService::new(github_auth, secrets, store.clone());
    let history = HistoryService::new(git.clone());
    AppServices {
        projects: ProjectService::new(store.clone(), store.clone(), store.clone(), clock.clone()),
        repositories: RepositoryService::new(store.clone(), store.clone(), clock.clone()),
        discovery: DiscoveryService::new(
            store.clone(),
            scanner.clone(),
            git.clone(),
            store.clone(),
            store.clone(),
            clock.clone(),
            DiscoveryConfig::default(),
        ),
        status: StatusService::new(git.clone(), scanner, clock.clone(), STATUS_CONCURRENCY),
        fetch: FetchService::new(git.clone(), git.clone(), github.clone(), clock.clone()),
        journal: JournalService::new(store.clone(), clock.clone()),
        decisions: DecisionService::new(store.clone(), clock.clone()),
        next_actions: NextActionService::new(store.clone(), clock.clone()),
        kanban: KanbanService::new(store.clone(), clock.clone()),
        search: SearchService::new(store.clone()),
        export: ExportService::new(
            store.clone(),
            Arc::new(FilesystemExporter::new()),
            store.clone(),
            clock.clone(),
            env!("CARGO_PKG_VERSION"),
        ),
        overview: OverviewService::new(
            store.clone(),
            store.clone(),
            store.clone(),
            store.clone(),
            store.clone(),
            store.clone(),
            store.clone(),
            store.clone(),
            history.clone(),
            clock.clone(),
        ),
        history,
        preferences: PreferencesService::new(store.clone()),
        remote: RemoteInventoryService::new(
            github.clone(),
            github_rest,
            store.clone(),
            store.clone(),
            clock,
        ),
        github,
    }
}

fn main() -> ExitCode {
    // Git runs this same program to ask for a credential during a fetch
    // (see ADR 0012). That must happen before anything else, and silently.
    if let Some(code) = devledger_infrastructure::git::askpass::run_if_requested() {
        return code;
    }

    if let Err(error) = logging::init() {
        eprintln!("failed to initialise logging: {error}");
        return ExitCode::FAILURE;
    }

    tracing::info!(version = env!("CARGO_PKG_VERSION"), "starting DevLedger");

    let dirs = match AppDirs::from_environment() {
        Ok(dirs) => dirs,
        Err(error) => {
            tracing::error!(%error, "cannot start without a home directory");
            return ExitCode::FAILURE;
        }
    };

    let store = match SqliteStore::open(&dirs.database_path()) {
        Ok(store) => Arc::new(store),
        Err(error) => {
            // The wrapper error is generic; the underlying cause is in `source`.
            tracing::error!(%error, source = ?std::error::Error::source(&error), "cannot open the database");
            return ExitCode::FAILURE;
        }
    };
    tracing::debug!(path = %dirs.database_path().display(), "database ready");

    let runtime = match tokio::runtime::Builder::new_multi_thread()
        .worker_threads(BACKGROUND_WORKER_THREADS)
        .thread_name("devledger-bg")
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(error) => {
            tracing::error!(%error, "failed to start the background runtime");
            return ExitCode::FAILURE;
        }
    };

    // Git is optional: without it the app still works from local data.
    let endpoints = github_endpoints();
    let git = Arc::new(GitCli::new(GitCliConfig {
        // A fetch offers the GitHub token to this origin and no other.
        github_origin: Some(endpoints.web().to_owned()),
        ..GitCliConfig::default()
    }));
    match runtime.block_on(git.verify()) {
        Ok(version) => tracing::info!(%version, "Git is available"),
        Err(error) => tracing::warn!(%error, "Git features will be unavailable"),
    }

    // Probing the keyring talks to D-Bus, so do it off the main thread.
    let secrets = runtime
        .block_on(async {
            tokio::task::spawn_blocking(|| credentials::best_available(KEYRING_SERVICE)).await
        })
        .unwrap_or_else(|error| {
            tracing::error!(%error, "keyring probe failed; keeping secrets in memory only");
            Arc::new(credentials::SessionStore::default())
        });

    let services = build_services(&store, &git, secrets, &endpoints);

    devledger_ui::run(runtime.handle().clone(), services)
}
