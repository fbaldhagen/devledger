use devledger_domain::common::Timestamp;
use devledger_domain::journal::{EntryTitle, FollowUp, JournalEntry, JournalEntryId, Tag};
use devledger_domain::projects::ProjectId;
use devledger_domain::repositories::RepositoryId;

use super::StoreResult;

/// A tag and how many entries carry it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TagCount {
    pub tag: Tag,
    pub entries: u32,
}

/// The most notes a commit's list ever holds.
pub const MAX_NOTES_PER_COMMIT: usize = 50;

/// An entry reduced to what a short list needs, without its body.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EntrySummary {
    pub id: JournalEntryId,
    pub title: EntryTitle,
    pub follow_up: FollowUp,
    pub updated_at: Timestamp,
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

    /// The entries about a commit, most recently changed first, at most
    /// [`MAX_NOTES_PER_COMMIT`].
    ///
    /// An entry stores an abbreviated or full hash; it is about `commit` (a
    /// full hash) when what it stored is the start of it. An entry that names
    /// a repository is only about the commit in that repository: with
    /// `repository` set, entries naming another repository are left out; with
    /// `None` (the checkout belongs to no known repository), only entries
    /// naming no repository are returned. Entries naming no repository match
    /// either way.
    fn list_entries_for_commit(
        &self,
        commit: &str,
        repository: Option<RepositoryId>,
    ) -> StoreResult<Vec<EntrySummary>>;

    /// The entries changed most recently, newest first, at most `limit`.
    /// Bodies are never read: this serves overviews that must stay cheap
    /// however large the journal grows.
    fn list_recent_entries(&self, limit: usize) -> StoreResult<Vec<EntrySummary>>;

    /// Entries whose follow-up is still open, most recently changed first,
    /// at most `limit`.
    fn list_open_follow_ups(&self, limit: usize) -> StoreResult<Vec<EntrySummary>>;

    /// Like [`list_recent_entries`](Self::list_recent_entries), for the entries
    /// that belong to `project`: those naming it, and those naming a
    /// repository linked to it.
    fn list_recent_entries_in_project(
        &self,
        project: ProjectId,
        limit: usize,
    ) -> StoreResult<Vec<EntrySummary>>;

    /// Like [`list_open_follow_ups`](Self::list_open_follow_ups), for the
    /// entries that belong to `project` (same meaning as above).
    fn list_open_follow_ups_in_project(
        &self,
        project: ProjectId,
        limit: usize,
    ) -> StoreResult<Vec<EntrySummary>>;
}
