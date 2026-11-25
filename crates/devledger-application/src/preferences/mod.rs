//! User preferences.

use std::fmt;
use std::sync::Arc;

use crate::error::ApplicationResult;
use crate::ports::PreferencesStore;

const SCAN_ON_LAUNCH_KEY: &str = "discovery.scan_on_launch";
const GITHUB_REFRESH_KEY: &str = "github.refresh_minutes";

/// The intervals offered for refreshing GitHub data in the background.
/// Zero means never: refreshing is then only ever manual.
pub const GITHUB_REFRESH_CHOICES: [u32; 5] = [0, 15, 30, 60, 240];

/// What the user has chosen. Defaults are the conservative ones: nothing
/// happens in the background unless the user asked for it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Preferences {
    /// Look for new repositories every time DevLedger starts.
    pub scan_on_launch: bool,
    /// Minutes between automatic GitHub refreshes; `0` (the default) means
    /// only when the person asks.
    pub github_refresh_minutes: u32,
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
        // Only offered values count; anything else falls back to "never".
        let github_refresh_minutes = self
            .store
            .get_preference(GITHUB_REFRESH_KEY)?
            .and_then(|text| text.parse::<u32>().ok())
            .filter(|minutes| GITHUB_REFRESH_CHOICES.contains(minutes))
            .unwrap_or(0);
        Ok(Preferences {
            scan_on_launch,
            github_refresh_minutes,
        })
    }

    /// Chooses how often GitHub data is refreshed in the background.
    pub fn set_github_refresh_minutes(&self, minutes: u32) -> ApplicationResult<()> {
        if !GITHUB_REFRESH_CHOICES.contains(&minutes) {
            return Err(crate::error::ApplicationError::Conflict {
                reason: "that refresh interval is not offered",
            });
        }
        Ok(self
            .store
            .set_preference(GITHUB_REFRESH_KEY, &minutes.to_string())?)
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
                scan_on_launch: false,
                github_refresh_minutes: 0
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
    fn the_refresh_interval_is_off_by_default_remembered_and_limited_to_the_offered_ones() {
        let store = Arc::new(InMemoryStore::default());
        let service = PreferencesService::new(store.clone());
        assert_eq!(service.load().unwrap().github_refresh_minutes, 0);

        service.set_github_refresh_minutes(30).unwrap();
        assert_eq!(service.load().unwrap().github_refresh_minutes, 30);

        // Not on the menu: refused, and the old choice stands.
        assert!(service.set_github_refresh_minutes(1).is_err());
        assert_eq!(service.load().unwrap().github_refresh_minutes, 30);

        // A stored value nobody offers (hand-edited) means "never".
        store.set_preference(GITHUB_REFRESH_KEY, "1").unwrap();
        assert_eq!(service.load().unwrap().github_refresh_minutes, 0);
        store.set_preference(GITHUB_REFRESH_KEY, "soon").unwrap();
        assert_eq!(service.load().unwrap().github_refresh_minutes, 0);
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
