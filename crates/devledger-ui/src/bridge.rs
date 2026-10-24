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

    /// Runs blocking `work` (SQLite, filesystem, Git) on Tokio's blocking pool,
    /// then calls `on_done` on the GTK main thread.
    pub fn run_blocking<T, F>(&self, work: F, on_done: impl FnOnce(T) + 'static)
    where
        T: Send + 'static,
        F: FnOnce() -> T + Send + 'static,
    {
        // Must go through the handle: the GTK thread has no Tokio context.
        let blocking = self.handle.spawn_blocking(work);
        self.run(blocking, move |joined| match joined {
            Ok(value) => on_done(value),
            Err(error) => tracing::error!(%error, "blocking task failed"),
        });
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;
    use std::sync::Mutex;
    use std::thread;
    use std::time::Duration;

    static MAIN_CONTEXT_TEST_LOCK: Mutex<()> = Mutex::new(());

    use gtk4::glib;

    use super::*;

    /// Runs the default GLib main loop until `quit` is called or 5 s pass.
    fn run_main_loop(setup: impl FnOnce(&glib::MainLoop)) {
        let context = glib::MainContext::default();
        let _owner = context
            .acquire()
            .expect("test thread can own the main context");
        let main_loop = glib::MainLoop::new(Some(&context), false);
        setup(&main_loop);
        glib::timeout_add_local_once(Duration::from_secs(5), {
            let main_loop = main_loop.clone();
            move || main_loop.quit()
        });
        main_loop.run();
    }

    fn runtime() -> tokio::runtime::Runtime {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()
            .unwrap()
    }

    #[test]
    fn blocking_work_runs_off_thread_and_result_returns_on_the_caller() {
        let _guard = MAIN_CONTEXT_TEST_LOCK.lock().unwrap();

        let runtime = runtime();
        let runner = BackgroundRunner::new(runtime.handle().clone());
        let caller = thread::current().id();
        let seen = Rc::new(RefCell::new(None));

        run_main_loop(|main_loop| {
            let seen = Rc::clone(&seen);
            let main_loop = main_loop.clone();
            runner.run_blocking(
                || (thread::current().id(), 21 * 2),
                move |(worker, answer)| {
                    *seen.borrow_mut() = Some((worker, thread::current().id(), answer));
                    main_loop.quit();
                },
            );
        });

        let (worker, delivered_on, answer) = seen.borrow().expect("callback was not invoked");
        assert_ne!(worker, caller, "work must not run on the calling thread");
        assert_eq!(
            delivered_on, caller,
            "result must be delivered on the calling thread"
        );
        assert_eq!(answer, 42);
    }

    #[test]
    fn async_work_delivers_its_result() {
        let _guard = MAIN_CONTEXT_TEST_LOCK.lock().unwrap();
        let runtime = runtime();
        let runner = BackgroundRunner::new(runtime.handle().clone());
        let seen = Rc::new(RefCell::new(None));

        run_main_loop(|main_loop| {
            let seen = Rc::clone(&seen);
            let main_loop = main_loop.clone();
            runner.run(async { "done" }, move |value| {
                *seen.borrow_mut() = Some(value);
                main_loop.quit();
            });
        });

        assert_eq!(*seen.borrow(), Some("done"));
    }

    #[test]
    fn a_panicking_task_does_not_invoke_the_callback() {
        let _guard = MAIN_CONTEXT_TEST_LOCK.lock().unwrap();
        let runtime = runtime();
        let runner = BackgroundRunner::new(runtime.handle().clone());
        let called = Rc::new(RefCell::new(false));

        run_main_loop(|main_loop| {
            let called = Rc::clone(&called);
            runner.run_blocking(
                || -> u8 { panic!("boom") },
                move |_| *called.borrow_mut() = true,
            );
            // Give the failed task time to be reported, then stop.
            let main_loop = main_loop.clone();
            glib::timeout_add_local_once(Duration::from_millis(300), move || main_loop.quit());
        });

        assert!(!*called.borrow());
    }
}
