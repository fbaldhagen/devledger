use std::fmt;
use std::hash::{Hash, Hasher};
use std::marker::PhantomData;
use std::str::FromStr;

use uuid::Uuid;

/// A strongly typed identifier.
///
/// `Id<Project>` and `Id<Repository>` are distinct types, so mixing them up is
/// a compile error. Identifiers are time-ordered UUIDs (v7) and are generated
/// by the application, never by the database.
pub struct Id<T> {
    uuid: Uuid,
    marker: PhantomData<fn() -> T>,
}

/// Raised when a string is not a valid identifier.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("invalid identifier")]
pub struct ParseIdError;

impl<T> Id<T> {
    /// Generates a new unique identifier.
    #[must_use]
    pub fn generate() -> Self {
        Self::from_uuid(Uuid::now_v7())
    }

    #[must_use]
    pub const fn from_uuid(uuid: Uuid) -> Self {
        Self {
            uuid,
            marker: PhantomData,
        }
    }

    #[must_use]
    pub const fn as_uuid(&self) -> Uuid {
        self.uuid
    }
}

// Manual impls: derives would add unwanted `T: Trait` bounds.
impl<T> Clone for Id<T> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<T> Copy for Id<T> {}
impl<T> PartialEq for Id<T> {
    fn eq(&self, other: &Self) -> bool {
        self.uuid == other.uuid
    }
}
impl<T> Eq for Id<T> {}
impl<T> Hash for Id<T> {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.uuid.hash(state);
    }
}
impl<T> fmt::Debug for Id<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Id({})", self.uuid)
    }
}
impl<T> fmt::Display for Id<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(&self.uuid, f)
    }
}
impl<T> FromStr for Id<T> {
    type Err = ParseIdError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Uuid::parse_str(s)
            .map(Self::from_uuid)
            .map_err(|_| ParseIdError)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Marker;

    #[test]
    fn generated_ids_are_unique() {
        assert_ne!(Id::<Marker>::generate(), Id::<Marker>::generate());
    }

    #[test]
    fn round_trips_through_text() {
        let id = Id::<Marker>::generate();
        assert_eq!(id.to_string().parse::<Id<Marker>>(), Ok(id));
    }

    #[test]
    fn rejects_garbage() {
        assert_eq!("not-an-id".parse::<Id<Marker>>(), Err(ParseIdError));
    }
}
