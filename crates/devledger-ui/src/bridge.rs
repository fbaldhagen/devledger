//! Bridge between the GTK main thread and background work.
//!
//! Expensive work (Git, SQLite, HTTP, scans) runs on the shared Tokio runtime.
//! Results are delivered back on the GTK main context, so widget code never
//! blocks and never touches GTK from another thread.

use std::future::Future;

use tokio::runtime::Handle;
use tokio::sync::oneshot;

/// Lets the owner of background work cancel it.
///
/// Aborting drops the task's future, which is how child processes (Git) are
/// killed. Blocking work that has already started cannot be interrupted; use
/// a `CancelToken` for that. Dropping the handle does *not* cancel.
#[derive(Debug, Clone)]
pub struct TaskHandle {
    abort: tokio::task::AbortHandle,
}

impl TaskHandle {
    /// Cancels the work. Its completion callback will not run.
    pub fn abort(&self) {
        self.abort.abort();
    }
}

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
    pub fn run<T, F>(&self, work: F, on_done: impl FnOnce(T) + 'static) -> TaskHandle
    where
        T: Send + 'static,
        F: Future<Output = T> + Send + 'static,
    {
        let (tx, rx) = oneshot::channel();
        let task = self.handle.spawn(work);
        let abort = task.abort_handle();

        self.handle.spawn(async move {
            match task.await {
                Ok(value) => {
                    // The receiver is gone only if the UI was torn down.
                    let _ = tx.send(value);
                }
                Err(error) if error.is_cancelled() => tracing::debug!("background task cancelled"),
                Err(error) => tracing::error!(%error, "background task failed"),
            }
        });

        gtk4::glib::spawn_future_local(async move {
            if let Ok(value) = rx.await {
                on_done(value);
            }
        });
        TaskHandle { abort }
    }

    /// Runs blocking `work` (SQLite, filesystem, Git) on Tokio's blocking pool,
    /// then calls `on_done` on the GTK main thread.
    pub fn run_blocking<T, F>(&self, work: F, on_done: impl FnOnce(T) + 'static) -> TaskHandle
    where
        T: Send + 'static,
        F: FnOnce() -> T + Send + 'static,
    {
        // Must go through the handle: the GTK thread has no Tokio context.
        let blocking = self.handle.spawn_blocking(work);
        self.run(blocking, move |joined| match joined {
            Ok(value) => on_done(value),
            Err(error) => tracing::error!(%error, "blocking task failed"),
        })
    }
}
