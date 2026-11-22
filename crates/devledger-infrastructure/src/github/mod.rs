//! GitHub over HTTPS.

mod auth;
mod endpoints;
mod http;
mod link;
mod repos;
mod timestamp;
mod wire;

pub use auth::{GitHubAuthClient, UnavailableGitHub};
pub use endpoints::{EndpointError, GitHubEndpoints};
pub use repos::{GitHubRestClient, ListingConfig};
