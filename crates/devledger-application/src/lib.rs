//! DevLedger use cases and orchestration.
//!
//! Depends on `devledger-domain` only. Anything that touches the outside
//! world (`SQLite`, Git, `GitHub`, the clock) is expressed as a trait in
//! [`ports`] and implemented by `devledger-infrastructure`.
//!
//! Ports and services are synchronous. Callers on the GTK side run them on a
//! worker thread (see ADR 0004), so this crate needs no async runtime.

pub mod error;
pub mod ports;
pub mod projects;
pub mod repositories;
mod services;

#[cfg(test)]
mod testing;

pub use error::{ApplicationError, ApplicationResult};
pub use services::AppServices;
