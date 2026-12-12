use std::cell::RefCell;
use std::future::Future;
use std::rc::Rc;

use devledger_application::AppServices;
use devledger_application::ports::SearchTarget;

use crate::bridge::{BackgroundRunner, TaskHandle};
use crate::components::Banner;

/// Everything a view needs to talk to the rest of the application.
#[derive(Debug, Clone)]
pub struct UiContext {
    runner: BackgroundRunner,
    services: AppServices,
    banner: Banner,
    navigate: NavigateSlot,
}

/// How a link to another item is followed. The window fills it in once its
/// views exist; until then (and in tests) following a link does nothing.
#[derive(Clone, Default)]
struct NavigateSlot(Rc<RefCell<Option<Navigate>>>);

type Navigate = Rc<dyn Fn(SearchTarget)>;

impl std::fmt::Debug for NavigateSlot {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("NavigateSlot").finish_non_exhaustive()
    }
}

impl UiContext {
    #[must_use]
    pub fn new(runner: BackgroundRunner, services: AppServices, banner: Banner) -> Self {
        Self {
            runner,
            services,
            banner,
            navigate: NavigateSlot::default(),
        }
    }

    /// Sets how links to projects, repositories, notes and decisions are
    /// followed (the same jump a search result makes).
    pub fn set_navigate(&self, navigate: Navigate) {
        *self.navigate.0.borrow_mut() = Some(navigate);
    }

    /// Follows a link. Does nothing until [`Self::set_navigate`] has been called.
    pub fn navigate(&self, target: SearchTarget) {
        // Clone out first: the jump may call back into code that sets it.
        let navigate = self.navigate.0.borrow().clone();
        if let Some(navigate) = navigate {
            navigate(target);
        }
    }

    /// Window-level banner for reporting errors that have no better place.
    #[must_use]
    pub fn banner(&self) -> &Banner {
        &self.banner
    }

    /// Runs `work` against the application services on a worker thread and
    /// delivers its result to `on_done` on the GTK main thread.
    pub fn call<T>(
        &self,
        work: impl FnOnce(&AppServices) -> T + Send + 'static,
        on_done: impl FnOnce(T) + 'static,
    ) where
        T: Send + 'static,
    {
        let services = self.services.clone();
        self.runner.run_blocking(move || work(&services), on_done);
    }

    /// Runs an `async` use case on the Tokio runtime and delivers its result
    /// to `on_done` on the GTK main thread. Aborting the returned handle drops
    /// the future, which cancels any Git processes it started.
    pub fn run<T, Fut>(
        &self,
        work: impl FnOnce(AppServices) -> Fut + Send + 'static,
        on_done: impl FnOnce(T) + 'static,
    ) -> TaskHandle
    where
        T: Send + 'static,
        Fut: Future<Output = T> + Send + 'static,
    {
        let services = self.services.clone();
        self.runner
            .run(async move { work(services).await }, on_done)
    }
}
