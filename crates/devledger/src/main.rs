//! Composition root: wires infrastructure, the Tokio runtime and the GTK UI.

use std::process::ExitCode;
use std::sync::Arc;

use devledger_application::AppServices;
use devledger_application::discovery::{DiscoveryConfig, DiscoveryService};
use devledger_application::history::HistoryService;
use devledger_application::ports::Clock;
use devledger_application::preferences::PreferencesService;
use devledger_application::projects::ProjectService;
use devledger_application::repositories::RepositoryService;
use devledger_application::status::StatusService;
use devledger_infrastructure::clock::SystemClock;
use devledger_infrastructure::discovery::FsScanner;
use devledger_infrastructure::git::{GitCli, GitCliConfig};
use devledger_infrastructure::logging;
use devledger_infrastructure::paths::AppDirs;
use devledger_infrastructure::persistence::SqliteStore;

/// Worker threads for Git, `SQLite` and HTTP work. Bounded on purpose; the GTK
/// main thread must never be starved by background activity.
const BACKGROUND_WORKER_THREADS: usize = 4;

/// Repositories whose live status is read at the same time.
const STATUS_CONCURRENCY: usize = 4;

fn main() -> ExitCode {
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
    let git = Arc::new(GitCli::new(GitCliConfig::default()));
    match runtime.block_on(git.verify()) {
        Ok(version) => tracing::info!(%version, "Git is available"),
        Err(error) => tracing::warn!(%error, "Git features will be unavailable"),
    }

    let clock: Arc<dyn Clock> = Arc::new(SystemClock);
    let scanner = Arc::new(FsScanner::default());
    let services = AppServices {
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
        status: StatusService::new(git.clone(), scanner, clock, STATUS_CONCURRENCY),
        history: HistoryService::new(git),
        preferences: PreferencesService::new(store),
    };

    devledger_ui::run(runtime.handle().clone(), services)
}
