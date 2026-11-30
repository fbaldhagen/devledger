use std::sync::Arc;

use devledger_domain::journal::{EntryInput, JournalEntry, JournalEntryId};

use crate::error::{ApplicationError, ApplicationResult};
use crate::ports::{Clock, JournalStore, TagCount};

/// Use cases for journal entries.
///
/// All methods are synchronous and touch SQLite; call them from the UI
/// through the blocking-work helper, like the other CRUD services.
#[derive(Clone)]
pub struct JournalService {
    store: Arc<dyn JournalStore>,
    clock: Arc<dyn Clock>,
}

impl std::fmt::Debug for JournalService {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("JournalService").finish_non_exhaustive()
    }
}

impl JournalService {
    #[must_use]
    pub fn new(store: Arc<dyn JournalStore>, clock: Arc<dyn Clock>) -> Self {
        Self { store, clock }
    }

    /// Records a new entry. Nothing is stored if the input breaks a rule or
    /// names a project or repository that does not exist.
    pub fn create(&self, input: &EntryInput) -> ApplicationResult<JournalEntry> {
        let entry = JournalEntry::create(input, self.clock.now())?;
        self.store.insert_entry(&entry)?;
        Ok(entry)
    }

    /// Replaces an entry's content. The creation time is kept, and the
    /// "changed" time moves only if something really differs: saving an
    /// unchanged entry writes nothing.
    ///
    /// Concurrent editors are not detected: the last save wins (there is one
    /// person and one window).
    pub fn update(
        &self,
        id: JournalEntryId,
        input: &EntryInput,
    ) -> ApplicationResult<JournalEntry> {
        let mut entry = self
            .store
            .get_entry(id)?
            .ok_or(ApplicationError::NotFound {
                entity: "journal entry",
            })?;
        if entry.revise(input, self.clock.now())? {
            self.store.update_entry(&entry)?;
        }
        Ok(entry)
    }

    pub fn delete(&self, id: JournalEntryId) -> ApplicationResult<()> {
        Ok(self.store.delete_entry(id)?)
    }

    pub fn get(&self, id: JournalEntryId) -> ApplicationResult<Option<JournalEntry>> {
        Ok(self.store.get_entry(id)?)
    }

    /// Every entry, most recently changed first.
    pub fn list(&self) -> ApplicationResult<Vec<JournalEntry>> {
        Ok(self.store.list_entries()?)
    }

    /// Every tag in use with its count, for suggestions and filters.
    pub fn tags(&self) -> ApplicationResult<Vec<TagCount>> {
        Ok(self.store.list_tags()?)
    }
}
