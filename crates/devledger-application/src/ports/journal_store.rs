use devledger_domain::journal::{JournalEntry, JournalEntryId, Tag};

use super::StoreResult;

/// A tag and how many entries carry it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TagCount {
    pub tag: Tag,
    pub entries: u32,
}

/// Persistence of journal entries.
pub trait JournalStore: Send + Sync {
    /// Stores a new entry with its tags. Fails with `Conflict` if the project
    /// or repository it names does not exist.
    fn insert_entry(&self, entry: &JournalEntry) -> StoreResult<()>;

    /// Replaces an entry and its tags together. `NotFound` if it does not
    /// exist; `Conflict` as for [`insert_entry`](Self::insert_entry).
    fn update_entry(&self, entry: &JournalEntry) -> StoreResult<()>;

    /// Deletes an entry and its tags. `NotFound` if it does not exist.
    fn delete_entry(&self, id: JournalEntryId) -> StoreResult<()>;

    fn get_entry(&self, id: JournalEntryId) -> StoreResult<Option<JournalEntry>>;

    /// Every entry, most recently changed first.
    fn list_entries(&self) -> StoreResult<Vec<JournalEntry>>;

    /// Every tag in use, most used first, then alphabetical.
    fn list_tags(&self) -> StoreResult<Vec<TagCount>>;
}
