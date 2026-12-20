use rusqlite::Connection;

use super::PersistenceError;

struct Migration {
    version: u32,
    sql: &'static str,
}

/// Ordered, append-only list of schema migrations. Never edit a released
/// migration; add a new one instead.
const MIGRATIONS: &[Migration] = &[
    Migration {
        version: 1,
        sql: include_str!("migrations/0001_initial.sql"),
    },
    Migration {
        version: 2,
        sql: include_str!("migrations/0002_discovery.sql"),
    },
    Migration {
        version: 3,
        sql: include_str!("migrations/0003_preferences.sql"),
    },
    Migration {
        version: 4,
        sql: include_str!("migrations/0004_remote_inventory.sql"),
    },
    Migration {
        version: 5,
        sql: include_str!("migrations/0005_journal.sql"),
    },
    Migration {
        version: 6,
        sql: include_str!("migrations/0006_decisions.sql"),
    },
    Migration {
        version: 7,
        sql: include_str!("migrations/0007_next_actions.sql"),
    },
    Migration {
        version: 8,
        sql: include_str!("migrations/0008_search.sql"),
    },
    Migration {
        version: 9,
        sql: include_str!("migrations/0009_kanban.sql"),
    },
    Migration {
        version: 10,
        sql: include_str!("migrations/0010_action_task_link.sql"),
    },
    Migration {
        version: 11,
        sql: include_str!("migrations/0011_repository_pins.sql"),
    },
    Migration {
        version: 12,
        sql: include_str!("migrations/0012_column_colors.sql"),
    },
];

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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_are_contiguous_from_one() {
        for (index, migration) in MIGRATIONS.iter().enumerate() {
            assert_eq!(
                migration.version as usize,
                index + 1,
                "migrations must not skip or reorder"
            );
        }
        assert_eq!(SCHEMA_VERSION as usize, MIGRATIONS.len());
    }

    #[test]
    fn every_migration_file_is_registered() {
        let directory =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/persistence/migrations");
        let files = std::fs::read_dir(directory)
            .unwrap()
            .filter(|entry| {
                entry
                    .as_ref()
                    .unwrap()
                    .path()
                    .extension()
                    .is_some_and(|ext| ext == "sql")
            })
            .count();
        assert_eq!(
            files,
            MIGRATIONS.len(),
            "a .sql file exists that is not in MIGRATIONS"
        );
    }
}
