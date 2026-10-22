//! DevLedger use cases and orchestration.
//!
//! Depends on `devledger-domain` only. Anything that touches the outside
//! world (Git, SQLite, GitHub, credentials) is expressed as a trait in
//! [`ports`] and implemented by `devledger-infrastructure`.

pub mod error;
pub mod ports;

pub use error::{ApplicationError, ApplicationResult};
