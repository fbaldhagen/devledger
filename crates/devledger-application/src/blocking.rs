use crate::error::{ApplicationError, ApplicationResult};

/// Runs blocking work (SQLite, keyring) on Tokio's blocking pool.
pub(crate) async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> T + Send + 'static,
) -> ApplicationResult<T> {
    tokio::task::spawn_blocking(work)
        .await
        .map_err(|error| ApplicationError::Unavailable {
            resource: "background task",
            source: Box::new(error),
        })
}
