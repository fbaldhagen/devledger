//! Bridge between the GTK main thread and background work.
//!
//! Expensive work (Git, SQLite, HTTP, scans) runs on the shared Tokio runtime.
//! Results are delivered back on the GTK main context, so widget code never
//! blocks and never touches GTK from another thread.

use std::future::Future;

use tokio::runtime::Handle;
use tokio::sync::oneshot;

/// Spawns background work and delivers results to the GTK main thread.
#[derive(Debug, Clone)]
pub struct BackgroundRunner {
    handle: Handle,
}

impl BackgroundRunner {
    #[must_use]
    pub fn new(handle: Handle) -> Self {
        Self { handle }
    }

    /// Runs `work` on the Tokio runtime, then calls `on_done` on the GTK main thread.
    ///
    /// `on_done` is skipped if the background task is aborted or panics; the
    /// panic is reported through `tracing` instead of crashing the UI.
    pub fn run<T, F>(&self, work: F, on_done: impl FnOnce(T) + 'static)
    where
        T: Send + 'static,
        F: Future<Output = T> + Send + 'static,
    {
        let (tx, rx) = oneshot::channel();
        let task = self.handle.spawn(work);

        self.handle.spawn(async move {
            match task.await {
                Ok(value) => {
                    // The receiver is gone only if the UI was torn down.
                    let _ = tx.send(value);
                }
                Err(error) => tracing::error!(%error, "background task failed"),
            }
        });

        gtk4::glib::spawn_future_local(async move {
            if let Ok(value) = rx.await {
                on_done(value);
            }
        });
    }
}
