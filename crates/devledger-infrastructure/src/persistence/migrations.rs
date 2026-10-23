use rusqlite::Connection;

use super::PersistenceError;

struct Migration {
    version: u32,
    sql: &'static str,
}

/// Ordered, append-only list of schema migrations. Never edit a released
/// migration; add a new one instead.
const MIGRATIONS: &[Migration] = &[Migration {
    version: 1,
    sql: include_str!("migrations/0001_initial.sql"),
}];

/// Schema version produced by the newest migration.
pub const SCHEMA_VERSION: u32 = MIGRATIONS[MIGRATIONS.len() - 1].version;

/// Brings the database up to [`SCHEMA_VERSION`], one transaction per migration.
///
/// The applied version is tracked in `PRAGMA user_version`. A database created
/// by a newer DevLedger is refused rather than risked.
pub(crate) fn migrate(connection: &mut Connection) -> Result<(), PersistenceError> {
    let current: u32 = connection.pragma_query_value(None, "user_version", |row| row.get(0))?;
    if current > SCHEMA_VERSION {
        return Err(PersistenceError::UnsupportedSchemaVersion {
            found: current,
            supported: SCHEMA_VERSION,
        });
    }

    for migration in MIGRATIONS.iter().filter(|m| m.version > current) {
        tracing::info!(version = migration.version, "applying database migration");
        let tx = connection.transaction()?;
        tx.execute_batch(migration.sql)?;
        tx.pragma_update(None, "user_version", migration.version)?;
        tx.commit()?;
    }
    Ok(())
}
