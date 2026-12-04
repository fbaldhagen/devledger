use devledger_application::ports::{
    ActionScope, ArchiveFilter, ExportSnapshot, ExportStore, StoreResult,
};

use super::{SqliteStore, decisions, journal, next_actions, projects, repositories};

impl ExportStore for SqliteStore {
    /// Reads everything inside one transaction, so the export is a single
    /// consistent picture even if something else changes the data meanwhile.
    fn snapshot(&self) -> StoreResult<ExportSnapshot> {
        self.with_connection(|conn| {
            let transaction = conn.transaction()?;
            let snapshot = ExportSnapshot {
                projects: projects::list_in(&transaction, ArchiveFilter::IncludeArchived)?,
                repositories: repositories::list_all(&transaction)?,
                journal_entries: journal::list_all(&transaction)?,
                decisions: decisions::list_all(&transaction)?,
                next_actions: next_actions::list_in(&transaction, ActionScope::All)?,
            };
            // Read-only: nothing to commit, so end it by dropping.
            Ok(snapshot)
        })
    }
}
