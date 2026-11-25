//! Repository and local checkout concepts.

mod checkout;
mod name;
mod provider;
mod relationship;
mod remote_url;
mod repository;

pub use checkout::{CheckoutPathError, LocalCheckout, LocalCheckoutId};
pub use name::{MAX_REPOSITORY_NAME_LEN, RepositoryName};
pub use provider::{Provider, Visibility};
pub use relationship::{OwnerKind, RemoteRelationship};
pub use remote_url::GitHubRef;
pub use repository::{RemoteDetails, RemoteRepository, Repository, RepositoryId};
