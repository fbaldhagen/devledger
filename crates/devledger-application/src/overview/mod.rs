//! What needs attention across everything DevLedger knows (spec §3.7).
//!
//! Three kinds of information reach the Overview and they are kept apart:
//! *live* readings of local checkouts ([`concerns`]), *stored* application
//! data (notes, decisions, next actions) and *cached* provider data. The
//! rules that decide what deserves attention are pure and live in
//! [`attention`]; [`OverviewService`] only gathers the inputs.

mod attention;
mod service;

pub use attention::{Concern, Severity, concerns};
pub use service::{
    COMMITS_PER_CHECKOUT, MAX_COMMIT_SOURCES, MAX_LIST, MAX_RECENT_COMMITS, OverviewService,
    RECENT_LIST, RecentCommit, RecentCommits, StoredOverview,
};

#[cfg(test)]
mod tests;
