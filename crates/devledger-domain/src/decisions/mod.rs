//! Architectural decision records (ADRs): consequential engineering decisions
//! with their context, rationale, alternatives and consequences.

mod decision;
mod error;
mod status;
mod text;
mod title;

pub use decision::{
    Decision, DecisionId, DecisionInput, DecisionNumber, MAX_RELATED_ENTRIES, MAX_TEXT_BYTES,
};
pub use error::DecisionError;
pub use status::DecisionStatus;
pub use text::TextField;
pub use title::{DecisionTitle, MAX_TITLE_CHARS};
