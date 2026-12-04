//! Implementations of application ports and other process-level facilities.
//!
//! Provider-, database- and process-specific details live here and must not
//! leak into the domain or application crates.

pub mod clock;
pub mod credentials;
pub mod discovery;
pub mod export;
pub mod git;
pub mod github;
pub mod logging;
pub mod paths;
pub mod persistence;
