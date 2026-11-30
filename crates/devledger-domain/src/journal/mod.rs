//! The engineering journal: notes that preserve why work was done.

mod entry;
mod error;
mod fields;
mod tag;

pub use entry::{EntryInput, FollowUp, JournalEntry, JournalEntryId, MAX_BODY_BYTES};
pub use error::JournalError;
pub use fields::{BranchRef, CommitRef, EntryTitle, MAX_TITLE_CHARS};
pub use tag::{MAX_TAG_CHARS, MAX_TAGS, Tag};
