//! Keeping the inventory of remote repositories up to date.

mod plan;
mod service;

pub use service::{RefreshReport, RemoteInventoryService};

#[cfg(test)]
mod tests;
