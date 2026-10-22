use tracing_subscriber::EnvFilter;

/// Environment variable that overrides the log filter (e.g. `DEVLEDGER_LOG=debug`).
pub const LOG_ENV_VAR: &str = "DEVLEDGER_LOG";

const DEFAULT_FILTER: &str = "info";

/// Installs the global `tracing` subscriber.
///
/// Logs go to stderr. Callers must never log credentials, private notes or
/// full diffs; this is enforced by convention, not by the subscriber.
pub fn init() -> Result<(), tracing_subscriber::util::TryInitError> {
    use tracing_subscriber::layer::SubscriberExt as _;
    use tracing_subscriber::util::SubscriberInitExt as _;

    let filter =
        EnvFilter::try_from_env(LOG_ENV_VAR).unwrap_or_else(|_| EnvFilter::new(DEFAULT_FILTER));

    tracing_subscriber::registry()
        .with(filter)
        .with(tracing_subscriber::fmt::layer().with_writer(std::io::stderr))
        .try_init()
}
