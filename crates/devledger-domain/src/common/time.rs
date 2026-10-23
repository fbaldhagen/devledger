/// A UTC instant with millisecond precision, stored as Unix milliseconds.
///
/// The domain never reads the clock itself; callers pass the current time in
/// (see the `Clock` port in the application layer).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Timestamp(i64);

impl Timestamp {
    #[must_use]
    pub const fn from_unix_millis(millis: i64) -> Self {
        Self(millis)
    }

    #[must_use]
    pub const fn unix_millis(self) -> i64 {
        self.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn orders_chronologically_and_round_trips() {
        let earlier = Timestamp::from_unix_millis(1_000);
        let later = Timestamp::from_unix_millis(2_000);
        assert!(earlier < later);
        assert_eq!(later.unix_millis(), 2_000);
    }
}
