use devledger_application::ports::{PreferencesStore, StoreResult};
use rusqlite::{OptionalExtension as _, params};

use super::SqliteStore;

impl PreferencesStore for SqliteStore {
    fn get_preference(&self, key: &str) -> StoreResult<Option<String>> {
        self.with_connection(|conn| {
            conn.query_row(
                "SELECT value FROM app_settings WHERE key = ?1",
                [key],
                |row| row.get(0),
            )
            .optional()
        })
    }

    fn set_preference(&self, key: &str, value: &str) -> StoreResult<()> {
        self.with_connection(|conn| {
            conn.execute(
                "INSERT INTO app_settings (key, value) VALUES (?1, ?2) \
                 ON CONFLICT (key) DO UPDATE SET value = excluded.value",
                params![key, value],
            )
            .map(|_| ())
        })
    }
}
