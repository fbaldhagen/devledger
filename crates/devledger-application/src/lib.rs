//! DevLedger use cases and orchestration.
//!
//! Depends on `devledger-domain` only. Anything that touches the outside
//! world (`SQLite`, Git, `GitHub`, the clock) is expressed as a trait in
//! [`ports`] and implemented by `devledger-infrastructure`.
//!
//! Persistence-backed services are synchronous; callers on the GTK side run
//! them on a worker thread (ADR 0004). Discovery is `async` because it
//! coordinates Git processes; it relies on Tokio primitives only
//! (`spawn_blocking`, `Semaphore`, `JoinSet`), never on I/O (ADR 0006).

mod blocking;
pub mod cancel;
pub mod decisions;
pub mod discovery;
pub mod error;
pub mod export;
pub mod fetch;
pub mod github;
pub mod history;
pub mod journal;
pub mod kanban;
pub mod next_actions;
pub mod overview;
pub mod ports;
pub mod preferences;
pub mod projects;
pub mod remote;
pub mod repositories;
pub mod search;
mod services;
pub mod status;

#[cfg(test)]
mod testing;

pub use error::{ApplicationError, ApplicationResult};
pub use services::AppServices;
