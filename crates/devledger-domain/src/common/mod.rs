//! Building blocks shared by several domain concepts.

mod id;
mod name;
mod time;
mod variant;

pub use id::{Id, ParseIdError};
pub use name::NameError;
pub(crate) use name::normalise_name;
pub use time::Timestamp;
pub use variant::UnknownVariant;
