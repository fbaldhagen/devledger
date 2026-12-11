//! What needs attention across everything DevLedger knows (spec §3.7).
//!
//! Three kinds of information reach the Overview and they are kept apart:
//! *live* readings of local checkouts ([`concerns`]), *stored* application
//! data (notes, decisions, next actions) and *cached* provider data. The
//! rules that decide what deserves attention are pure and live in
//! [`attention`]; [`OverviewService`] only gathers the inputs.

mod attention;
mod service;
mod settings;

pub use attention::{Concern, Severity, concerns};
pub use service::{
    MAX_COMMIT_SOURCES, MAX_LIST, OverviewService, RECENT_LIST, RecentCommit, RecentCommits,
    StoredOverview,
};
pub use settings::{
    COMMITS_PER_CHECKOUT_CHOICES, CommitSources, DEFAULT_COMMITS_PER_CHECKOUT,
    DEFAULT_RECENT_COMMITS, RECENT_COMMITS_CHOICES, RecentCommitSettings,
};

#[cfg(test)]
mod tests;
