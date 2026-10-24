use devledger_application::AppServices;

use crate::bridge::BackgroundRunner;
use crate::components::Banner;

/// Everything a view needs to talk to the rest of the application.
#[derive(Debug, Clone)]
pub struct UiContext {
    runner: BackgroundRunner,
    services: AppServices,
    banner: Banner,
}

impl UiContext {
    #[must_use]
    pub fn new(runner: BackgroundRunner, services: AppServices, banner: Banner) -> Self {
        Self {
            runner,
            services,
            banner,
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
}
