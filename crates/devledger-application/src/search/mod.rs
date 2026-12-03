//! Unified search.

mod query;
mod service;

pub use query::{MAX_TERM_CHARS, MAX_TERMS, SearchQuery};
pub use service::{PER_KIND, SearchService};

#[cfg(test)]
mod tests;
