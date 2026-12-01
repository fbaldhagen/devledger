//! Next actions: small, concrete things still to do, kept next to the
//! reasoning (journal entries, decisions) that led to them.

mod action;
mod error;
mod title;

pub use action::{ActionStatus, MAX_DESCRIPTION_BYTES, NextAction, NextActionId, NextActionInput};
pub use error::NextActionError;
pub use title::{ActionTitle, MAX_TITLE_CHARS};
