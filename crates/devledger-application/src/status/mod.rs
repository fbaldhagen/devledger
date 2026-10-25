//! Live observation of registered checkouts.

mod service;

pub use service::{CheckoutObservation, CheckoutStatus, StatusService};

#[cfg(test)]
mod tests;
