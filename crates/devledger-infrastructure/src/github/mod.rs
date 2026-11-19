//! GitHub over HTTPS.

mod auth;
mod endpoints;
mod wire;

pub use auth::{GitHubAuthClient, UnavailableGitHub};
pub use endpoints::{EndpointError, GitHubEndpoints};
