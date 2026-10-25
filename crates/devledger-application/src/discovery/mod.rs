//! Finding and registering local repositories.

mod naming;
mod service;

pub use service::{
    CheckoutHealth, DiscoveredCheckout, DiscoveryConfig, DiscoveryIssue, DiscoveryIssueKind,
    DiscoveryReport, DiscoveryService,
};

#[cfg(test)]
mod tests;
