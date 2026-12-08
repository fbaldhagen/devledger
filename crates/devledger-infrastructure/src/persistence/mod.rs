//! SQLite persistence for application-owned data.
//!
//! One connection guarded by a mutex serves all stores. SQLite serialises
//! writers anyway, and the workload is small; a read pool can be added behind
//! the same ports if profiling ever justifies it (see ADR 0004). All calls are
//! blocking: callers run them off the GTK main thread.

mod backup;
mod checkouts;
mod codec;
mod decisions;
mod discovery;
mod error;
mod export;
mod journal;
mod kanban;
mod links;
mod migrations;
mod next_actions;
mod preferences;
mod projects;
mod remote;
mod repositories;
mod search;

use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use devledger_application::ports::{StoreError, StoreResult};
use rusqlite::Connection;

pub use error::PersistenceError;
pub use migrations::SCHEMA_VERSION;

const BUSY_TIMEOUT_MS: u32 = 5_000;

/// SQLite-backed implementation of every persistence port.
///
/// Cloning is cheap and shares the underlying connection.
#[derive(Debug, Clone)]
pub struct SqliteStore {
    connection: Arc<Mutex<Connection>>,
}

impl SqliteStore {
    /// Opens (creating if necessary) the database at `path` and migrates it.
    pub fn open(path: &Path) -> Result<Self, PersistenceError> {
        if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            std::fs::create_dir_all(parent)?;
        }
        let connection = Connection::open(path)?;
        // WAL survives crashes better and lets readers coexist with a writer.
        connection.pragma_update(None, "journal_mode", "WAL")?;
        connection.pragma_update(None, "synchronous", "NORMAL")?;
        Self::initialise(connection)
    }

    /// Opens a private in-memory database (tests and tooling).
    pub fn open_in_memory() -> Result<Self, PersistenceError> {
        Self::initialise(Connection::open_in_memory()?)
    }

    fn initialise(mut connection: Connection) -> Result<Self, PersistenceError> {
        connection.pragma_update(None, "foreign_keys", true)?;
        connection.busy_timeout(std::time::Duration::from_millis(u64::from(BUSY_TIMEOUT_MS)))?;
        migrations::migrate(&mut connection)?;
        Ok(Self {
            connection: Arc::new(Mutex::new(connection)),
        })
    }

    /// Schema version currently applied to the database.
    pub fn schema_version(&self) -> Result<u32, PersistenceError> {
        Ok(self
            .lock()
            .pragma_query_value(None, "user_version", |row| row.get(0))?)
    }

    fn lock(&self) -> MutexGuard<'_, Connection> {
        // A panic while holding the lock rolls back any open transaction when
        // the guard unwinds, so the connection is still consistent.
        self.connection
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// Runs `work` with exclusive access to the connection.
    fn with_connection<T>(
        &self,
        work: impl FnOnce(&mut Connection) -> rusqlite::Result<T>,
    ) -> StoreResult<T> {
        work(&mut self.lock()).map_err(error::map_sqlite_error)
    }
}

/// Reports `NotFound` when a write affected no rows.
fn require_change(changed: usize, entity: &'static str) -> StoreResult<()> {
    if changed == 0 {
        Err(StoreError::NotFound { entity })
    } else {
        Ok(())
    }
}
