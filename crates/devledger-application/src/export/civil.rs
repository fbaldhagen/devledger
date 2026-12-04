use devledger_domain::common::Timestamp;

/// A UTC calendar date and time, for file names and the text of exports.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Civil {
    pub year: i64,
    pub month: u32,
    pub day: u32,
    pub hour: u32,
    pub minute: u32,
    pub second: u32,
    pub millis: u32,
}

/// Small non-negative numbers produced by `rem_euclid`/division always fit.
fn small(value: i64) -> u32 {
    u32::try_from(value).unwrap_or_default()
}

impl Civil {
    #[must_use]
    pub fn from_timestamp(at: Timestamp) -> Self {
        let millis = at.unix_millis();
        let days = millis.div_euclid(86_400_000);
        let in_day = millis.rem_euclid(86_400_000);

        // Days since 1970-01-01 to a proleptic Gregorian date
        // (Howard Hinnant's `civil_from_days`).
        let z = days + 719_468;
        let era = z.div_euclid(146_097);
        let day_of_era = z.rem_euclid(146_097);
        let year_of_era =
            (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
        let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
        let shifted_month = (5 * day_of_year + 2) / 153;
        let day = day_of_year - (153 * shifted_month + 2) / 5 + 1;
        let month = if shifted_month < 10 {
            shifted_month + 3
        } else {
            shifted_month - 9
        };
        let year = year_of_era + era * 400 + i64::from(month <= 2);

        Self {
            year,
            month: small(month),
            day: small(day),
            hour: small(in_day / 3_600_000),
            minute: small(in_day / 60_000 % 60),
            second: small(in_day / 1_000 % 60),
            millis: small(in_day % 1_000),
        }
    }

    /// `2026-12-03`
    #[must_use]
    pub fn date(&self) -> String {
        format!("{:04}-{:02}-{:02}", self.year, self.month, self.day)
    }

    /// `2026-12-03 14:05:09 UTC`, for people.
    #[must_use]
    pub fn readable(&self) -> String {
        format!(
            "{} {:02}:{:02}:{:02} UTC",
            self.date(),
            self.hour,
            self.minute,
            self.second
        )
    }

    /// `2026-12-03T14:05:09.123Z` (RFC 3339), for machines.
    #[must_use]
    pub fn iso(&self) -> String {
        format!(
            "{}T{:02}:{:02}:{:02}.{:03}Z",
            self.date(),
            self.hour,
            self.minute,
            self.second,
            self.millis
        )
    }

    /// `20261203-140509`, for file names (sorts in time order).
    #[must_use]
    pub fn compact(&self) -> String {
        format!(
            "{:04}{:02}{:02}-{:02}{:02}{:02}",
            self.year, self.month, self.day, self.hour, self.minute, self.second
        )
    }
}

/// `2026-12-03T14:05:09.123Z` for a timestamp.
#[must_use]
pub fn iso(at: Timestamp) -> String {
    Civil::from_timestamp(at).iso()
}
