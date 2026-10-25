use std::path::Path;

use devledger_application::ports::{DiscoverySettingsStore, StoreResult};
use devledger_domain::common::Timestamp;
use devledger_domain::discovery::{DiscoveryExclusion, DiscoveryRoot};
use rusqlite::params;

use super::codec::{path_bytes, read_path, read_timestamp};
use super::{SqliteStore, require_change};

impl DiscoverySettingsStore for SqliteStore {
    fn list_roots(&self) -> StoreResult<Vec<DiscoveryRoot>> {
        self.list_paths("discovery_roots", |path, added_at| DiscoveryRoot {
            path,
            added_at,
        })
    }

    fn add_root(&self, root: &DiscoveryRoot) -> StoreResult<()> {
        self.add_path("discovery_roots", &root.path, root.added_at)
    }

    fn remove_root(&self, path: &Path) -> StoreResult<()> {
        self.remove_path("discovery_roots", path, "discovery root")
    }

    fn list_exclusions(&self) -> StoreResult<Vec<DiscoveryExclusion>> {
        self.list_paths("discovery_exclusions", |path, added_at| {
            DiscoveryExclusion { path, added_at }
        })
    }

    fn add_exclusion(&self, exclusion: &DiscoveryExclusion) -> StoreResult<()> {
        self.add_path("discovery_exclusions", &exclusion.path, exclusion.added_at)
    }

    fn remove_exclusion(&self, path: &Path) -> StoreResult<()> {
        self.remove_path("discovery_exclusions", path, "exclusion")
    }
}

// The two settings tables have the same shape. `table` is always one of the
// fixed literals above, never user input.
impl SqliteStore {
    fn list_paths<T>(
        &self,
        table: &'static str,
        build: fn(std::path::PathBuf, Timestamp) -> T,
    ) -> StoreResult<Vec<T>> {
        self.with_connection(|conn| {
            let mut statement =
                conn.prepare_cached(&format!("SELECT path, added_at FROM {table} ORDER BY path"))?;
            let rows = statement.query_map([], |row| {
                Ok(build(read_path(row, 0)?, read_timestamp(row, 1)?))
            })?;
            rows.collect()
        })
    }

    fn add_path(&self, table: &'static str, path: &Path, added_at: Timestamp) -> StoreResult<()> {
        self.with_connection(|conn| {
            conn.execute(
                &format!("INSERT INTO {table} (path, added_at) VALUES (?1, ?2)"),
                params![path_bytes(path), added_at.unix_millis()],
            )
            .map(|_| ())
        })
    }

    fn remove_path(
        &self,
        table: &'static str,
        path: &Path,
        entity: &'static str,
    ) -> StoreResult<()> {
        let changed = self.with_connection(|conn| {
            conn.execute(
                &format!("DELETE FROM {table} WHERE path = ?1"),
                [path_bytes(path)],
            )
        })?;
        require_change(changed, entity)
    }
}
