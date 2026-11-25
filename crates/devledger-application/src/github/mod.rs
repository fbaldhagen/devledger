//! Signing in to GitHub and remembering who is signed in.

mod service;

pub use service::{
    AccountState, AccountStatus, DeviceChallenge, GitHubAccountService, GitHubSession,
};

#[cfg(test)]
mod tests;
