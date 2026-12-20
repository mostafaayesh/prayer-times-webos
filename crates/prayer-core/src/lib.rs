//! Prayer times and iqamah data layer for the prayer-times webOS app.
//!
//! Pure Rust with no C dependencies, so it builds for `armv7-unknown-linux-gnueabi`.
//!
//! - [`model`]: prayers, daily timings, Hijri dates, iqamah tables and the
//!   [`model::DaySchedule`] the UI renders, with next-prayer lookup.
//! - [`config`]: [`config::Settings`] with configurable sources, persisted as JSON.
//! - [`calc`]: local astronomical calculation from a method, madhab and location.
//! - [`source`]: fetching (through the system `curl`), parsing and cached snapshots.
//! - [`time`]: clock-time parsing and formatting, countdowns and timezone helpers.
#![warn(missing_docs)]

pub mod calc;
pub mod config;
pub mod model;
pub mod source;
pub mod time;

pub use config::{CalculationMethod, ConfigError, Madhab, Settings};
pub use model::{DaySchedule, IqamahTable, NextPrayer, Prayer, PrayerTimes};
pub use source::{Fetcher, Service, Snapshot, SourceError};
pub use time::TimeOfDay;

#[cfg(test)]
pub(crate) mod testutil {
    use std::fs;
    use std::path::PathBuf;

    /// A fresh, empty directory under the system temp dir, unique to this test run.
    pub(crate) fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("prayer-core-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        dir
    }
}
