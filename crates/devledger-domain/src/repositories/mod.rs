//! Repository and local checkout concepts.

mod checkout;
mod name;
mod provider;
mod repository;

pub use checkout::{CheckoutPathError, LocalCheckout, LocalCheckoutId};
pub use name::{MAX_REPOSITORY_NAME_LEN, RepositoryName};
pub use provider::{Provider, Visibility};
pub use repository::{RemoteRepository, Repository, RepositoryId};
