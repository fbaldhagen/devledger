use std::time::{SystemTime, UNIX_EPOCH};

use devledger_application::ports::Clock;
use devledger_domain::common::Timestamp;

/// [`Clock`] backed by the operating system's wall clock.
#[derive(Debug, Clone, Copy, Default)]
pub struct SystemClock;

impl Clock for SystemClock {
    fn now(&self) -> Timestamp {
        let millis = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |elapsed| {
                i64::try_from(elapsed.as_millis()).unwrap_or(i64::MAX)
            });
        Timestamp::from_unix_millis(millis)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reports_a_plausible_current_time() {
        // 2024-01-01T00:00:00Z
        assert!(SystemClock.now().unix_millis() > 1_704_067_200_000);
    }
}
