//! Formatting helpers for values shown to people.

use devledger_domain::common::Timestamp;
use gtk4::glib;

/// Formats a UTC instant in the user's local time zone and locale.
pub fn timestamp(value: Timestamp) -> String {
    glib::DateTime::from_unix_utc(value.unix_millis().div_euclid(1000))
        .and_then(|utc| utc.to_local())
        .and_then(|local| local.format("%x %H:%M"))
        .map_or_else(|_| "unknown date".to_owned(), |text| text.to_string())
}

/// Time of day (no date) in the user's local time zone and locale.
pub fn time_of_day(value: Timestamp) -> String {
    glib::DateTime::from_unix_utc(value.unix_millis().div_euclid(1000))
        .and_then(|utc| utc.to_local())
        .and_then(|local| local.format("%X"))
        .map_or_else(|_| "unknown time".to_owned(), |text| text.to_string())
}
