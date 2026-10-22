//! Composition root: wires infrastructure, the Tokio runtime and the GTK UI.

use std::process::ExitCode;

use devledger_infrastructure::{logging, paths::AppDirs};

/// Worker threads for Git, SQLite and HTTP work. Bounded on purpose; the GTK
/// main thread must never be starved by background activity.
const BACKGROUND_WORKER_THREADS: usize = 4;

fn main() -> ExitCode {
    if let Err(error) = logging::init() {
        eprintln!("failed to initialise logging: {error}");
        return ExitCode::FAILURE;
    }

    tracing::info!(version = env!("CARGO_PKG_VERSION"), "starting DevLedger");

    match AppDirs::from_environment() {
        Ok(dirs) => tracing::debug!(data_dir = %dirs.data_dir().display(), "resolved directories"),
        Err(error) => {
            tracing::error!(%error, "cannot start without a home directory");
            return ExitCode::FAILURE;
        }
    }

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

    devledger_ui::run(runtime.handle().clone())
}
