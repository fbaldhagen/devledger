//! Composition root: wires infrastructure, the Tokio runtime and the GTK UI.

use std::process::ExitCode;
use std::sync::Arc;

use devledger_application::AppServices;
use devledger_application::ports::Clock;
use devledger_application::projects::ProjectService;
use devledger_application::repositories::RepositoryService;
use devledger_infrastructure::clock::SystemClock;
use devledger_infrastructure::logging;
use devledger_infrastructure::paths::AppDirs;
use devledger_infrastructure::persistence::SqliteStore;

/// Worker threads for Git, `SQLite` and HTTP work. Bounded on purpose; the GTK
/// main thread must never be starved by background activity.
const BACKGROUND_WORKER_THREADS: usize = 4;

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

    let clock: Arc<dyn Clock> = Arc::new(SystemClock);
    let services = AppServices {
        projects: ProjectService::new(store.clone(), store.clone(), store.clone(), clock.clone()),
        repositories: RepositoryService::new(store.clone(), store, clock),
    };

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

    devledger_ui::run(runtime.handle().clone(), services)
}
