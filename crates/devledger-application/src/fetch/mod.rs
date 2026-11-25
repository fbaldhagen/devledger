//! Fetching a repository's remote: the one operation that adds to a repository.

mod service;

pub use service::{FetchReport, FetchService};

#[cfg(test)]
mod tests;
