//! User preferences.

use std::fmt;
use std::sync::Arc;

use crate::error::ApplicationResult;
use crate::ports::PreferencesStore;

const SCAN_ON_LAUNCH_KEY: &str = "discovery.scan_on_launch";

/// What the user has chosen. Defaults are the conservative ones: nothing
/// happens in the background unless the user asked for it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Preferences {
    /// Look for new repositories every time DevLedger starts.
    pub scan_on_launch: bool,
}

#[derive(Clone)]
pub struct PreferencesService {
    store: Arc<dyn PreferencesStore>,
}

impl fmt::Debug for PreferencesService {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PreferencesService").finish_non_exhaustive()
    }
}

impl PreferencesService {
    #[must_use]
    pub fn new(store: Arc<dyn PreferencesStore>) -> Self {
        Self { store }
    }

    pub fn load(&self) -> ApplicationResult<Preferences> {
        let scan_on_launch =
            self.store.get_preference(SCAN_ON_LAUNCH_KEY)?.as_deref() == Some("true");
        Ok(Preferences { scan_on_launch })
    }

    pub fn set_scan_on_launch(&self, enabled: bool) -> ApplicationResult<()> {
        Ok(self
            .store
            .set_preference(SCAN_ON_LAUNCH_KEY, if enabled { "true" } else { "false" })?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::InMemoryStore;

    #[test]
    fn nothing_runs_in_the_background_by_default() {
        let service = PreferencesService::new(Arc::new(InMemoryStore::default()));
        assert_eq!(
            service.load().unwrap(),
            Preferences {
                scan_on_launch: false
            }
        );
    }

    #[test]
    fn the_choice_is_remembered_and_can_be_reversed() {
        let service = PreferencesService::new(Arc::new(InMemoryStore::default()));
        service.set_scan_on_launch(true).unwrap();
        assert!(service.load().unwrap().scan_on_launch);
        service.set_scan_on_launch(false).unwrap();
        assert!(!service.load().unwrap().scan_on_launch);
    }

    #[test]
    fn unrecognised_stored_values_fall_back_to_the_default() {
        let store = Arc::new(InMemoryStore::default());
        store.set_preference(SCAN_ON_LAUNCH_KEY, "maybe").unwrap();
        assert!(
            !PreferencesService::new(store)
                .load()
                .unwrap()
                .scan_on_launch
        );
    }
}
