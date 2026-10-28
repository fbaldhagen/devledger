//! Browsing repository history: refs, commits, diffs and working-tree changes.

mod service;

pub use service::{HistoryPage, HistoryService, MAX_PAGE_SIZE, PAGE_SIZE, PageSizer};

#[cfg(test)]
mod tests;
