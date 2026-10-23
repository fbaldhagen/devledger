use devledger_application::ports::StoreError;
use rusqlite::ffi;

/// Failures while opening or migrating the database.
#[derive(Debug, thiserror::Error)]
pub enum PersistenceError {
    #[error("database error")]
    Sqlite(#[from] rusqlite::Error),

    #[error("could not prepare the database directory")]
    Io(#[from] std::io::Error),

    #[error(
        "database schema version {found} is newer than this version of DevLedger supports ({supported})"
    )]
    UnsupportedSchemaVersion { found: u32, supported: u32 },
}

/// Maps driver errors onto the application-facing [`StoreError`].
pub(crate) fn map_sqlite_error(error: rusqlite::Error) -> StoreError {
    if let rusqlite::Error::SqliteFailure(failure, _) = &error {
        if failure.code == rusqlite::ErrorCode::ConstraintViolation {
            let reason = match failure.extended_code {
                ffi::SQLITE_CONSTRAINT_UNIQUE | ffi::SQLITE_CONSTRAINT_PRIMARYKEY => {
                    "a record with the same identity already exists"
                }
                ffi::SQLITE_CONSTRAINT_FOREIGNKEY => {
                    "the record refers to a missing or still-referenced record"
                }
                _ => "the data violates a storage constraint",
            };
            return StoreError::Conflict { reason };
        }
    }
    StoreError::Backend(Box::new(error))
}
