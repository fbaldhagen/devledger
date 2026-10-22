//! GTK 4 presentation layer.
//!
//! Widgets, windows and view state live here and nowhere else. Business rules
//! belong in `devledger-domain`; orchestration in `devledger-application`.

mod app;
pub mod bridge;

pub use app::{APPLICATION_ID, run};
