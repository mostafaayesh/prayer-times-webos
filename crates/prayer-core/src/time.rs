//! Clock times, countdowns, dates and timezone helpers.

use chrono::{DateTime, Datelike, NaiveDate, NaiveTime, TimeDelta, TimeZone, Timelike, Utc};
use chrono_tz::Tz;
use serde::{Deserialize, Serialize};

const MINUTES_PER_DAY: i64 = 1440;

/// A wall-clock time of day, stored as whole minutes after local midnight (0..1440).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct TimeOfDay {
    minutes: u16,
}

impl TimeOfDay {
    /// Builds a time from an hour (0-23) and minute (0-59); `None` when out of range.
    pub fn from_hm(hour: u8, minute: u8) -> Option<Self> {
        (hour < 24 && minute < 60).then_some(Self {
            minutes: u16::from(hour) * 60 + u16::from(minute),
        })
    }

    /// Builds a time from minutes after midnight, wrapping into one day.
    pub fn from_minutes(minutes: i64) -> Self {
        let wrapped = minutes.rem_euclid(MINUTES_PER_DAY);
        Self {
            minutes: u16::try_from(wrapped).unwrap_or_default(),
        }
    }

    /// Rounds a naive time of day to the nearest minute.
    pub fn from_naive(time: NaiveTime) -> Self {
        let seconds = i64::from(time.num_seconds_from_midnight());
        Self::from_minutes((seconds + 30) / 60)
    }

    /// Minutes after local midnight (0..1440).
    pub fn minutes(self) -> u16 {
        self.minutes
    }

    /// Returns this time shifted by `delta` minutes, wrapping past midnight.
    pub fn add_minutes(self, delta: i32) -> Self {
        Self::from_minutes(i64::from(self.minutes) + i64::from(delta))
    }

    /// Parses `HH:MM` in 24-hour notation (`"06:20"`, `"6:20"`).
    pub fn parse_24h(text: &str) -> Option<Self> {
        let (hour, minute) = text.trim().split_once(':')?;
        Self::from_hm(hour.trim().parse().ok()?, minute.trim().parse().ok()?)
    }

    /// Parses 12-hour `h:mm AM` / `h:mm PM` (case and spacing tolerant), or 24-hour `HH:MM` without a suffix.
    pub fn parse_clock(text: &str) -> Option<Self> {
        let upper = text.trim().to_ascii_uppercase();
        let (body, meridiem) = if let Some(body) = upper.strip_suffix("AM") {
            (body, Some(false))
        } else if let Some(body) = upper.strip_suffix("PM") {
            (body, Some(true))
        } else {
            (upper.as_str(), None)
        };
        let (hour, minute) = body.trim().split_once(':')?;
        let hour: u8 = hour.trim().parse().ok()?;
        let minute: u8 = minute.trim().parse().ok()?;
        match meridiem {
            None => Self::from_hm(hour, minute),
            Some(pm) => {
                if !(1..=12).contains(&hour) {
                    return None;
                }
                let base = hour % 12;
                let hour24 = if pm { base + 12 } else { base };
                Self::from_hm(hour24, minute)
            }
        }
    }

    /// Formats as `6:45 AM` (12-hour) or `06:45` (24-hour).
    pub fn format(self, use_24h: bool) -> String {
        let hour = self.minutes / 60;
        let minute = self.minutes % 60;
        if use_24h {
            format!("{hour:02}:{minute:02}")
        } else {
            let suffix = if hour < 12 { "AM" } else { "PM" };
            let hour12 = match hour % 12 {
                0 => 12,
                h => h,
            };
            format!("{hour12}:{minute:02} {suffix}")
        }
    }
}

/// Parses an IANA timezone name such as `America/Toronto`.
pub fn parse_timezone(name: &str) -> Option<Tz> {
    name.trim().parse().ok()
}

/// The current instant expressed in `tz`.
pub fn now_in(tz: Tz) -> DateTime<Tz> {
    Utc::now().with_timezone(&tz)
}

/// The instant at which the local wall clock in `tz` reads `time` on `date`.
///
/// `None` when that wall-clock time does not exist (DST gap). When the time occurs twice
/// (DST overlap) the earlier instant is returned.
pub fn local_instant(date: NaiveDate, time: TimeOfDay, tz: Tz) -> Option<DateTime<Tz>> {
    let naive = date.and_time(NaiveTime::MIN) + TimeDelta::try_minutes(i64::from(time.minutes))?;
    tz.from_local_datetime(&naive).earliest()
}

/// Formats a remaining duration: `1h 3m`, `23m`, `<1m`, or `now` when not positive.
pub fn format_countdown(remaining: TimeDelta) -> String {
    let seconds = remaining.num_seconds();
    if seconds <= 0 {
        return "now".to_owned();
    }
    if seconds < 60 {
        return "<1m".to_owned();
    }
    let minutes = seconds / 60;
    let (hours, minutes) = (minutes / 60, minutes % 60);
    if hours > 0 {
        format!("{hours}h {minutes}m")
    } else {
        format!("{minutes}m")
    }
}

/// Formats a date for the header, e.g. `Sunday, 20 December 2026`.
pub fn format_date(date: NaiveDate) -> String {
    date.format("%A, %-d %B %Y").to_string()
}

/// Describes how long ago data was fetched: `just now`, `5 min ago`, `3 h ago`, `2 d ago`.
pub fn format_age(fetched_at: DateTime<Utc>, now: DateTime<Utc>) -> String {
    let minutes = (now - fetched_at).num_minutes();
    if minutes < 1 {
        "just now".to_owned()
    } else if minutes < 60 {
        format!("{minutes} min ago")
    } else if minutes < 24 * 60 {
        format!("{} h ago", minutes / 60)
    } else {
        format!("{} d ago", minutes / (24 * 60))
    }
}

/// Julian Day Number (noon-based integer) of a Gregorian calendar date.
pub(crate) fn julian_day_number(date: NaiveDate) -> i64 {
    let (year, month, day) = (
        i64::from(date.year()),
        i64::from(date.month()),
        i64::from(date.day()),
    );
    let a = (14 - month) / 12;
    let y = year + 4800 - a;
    let m = month + 12 * a - 3;
    day + (153 * m + 2) / 5 + 365 * y + y / 4 - y / 100 + y / 400 - 32045
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::NaiveDate;

    fn t(text: &str) -> TimeOfDay {
        TimeOfDay::parse_24h(text).expect("valid 24h time")
    }

    #[test]
    fn parses_24h_and_rejects_out_of_range() {
        assert_eq!(t("06:20").minutes(), 380);
        assert_eq!(t("6:20").minutes(), 380);
        assert_eq!(TimeOfDay::parse_24h("24:00"), None);
        assert_eq!(TimeOfDay::parse_24h("12:60"), None);
        assert_eq!(TimeOfDay::parse_24h("6:20 AM"), None);
    }

    #[test]
    fn parses_12h_clock_including_midnight_and_noon() {
        assert_eq!(TimeOfDay::parse_clock("6:45 AM"), Some(t("06:45")));
        assert_eq!(TimeOfDay::parse_clock("7:00 pm"), Some(t("19:00")));
        assert_eq!(TimeOfDay::parse_clock("12:05 AM"), Some(t("00:05")));
        assert_eq!(TimeOfDay::parse_clock("12:00 PM"), Some(t("12:00")));
        assert_eq!(TimeOfDay::parse_clock("  1:30PM "), Some(t("13:30")));
        assert_eq!(TimeOfDay::parse_clock("13:00 PM"), None);
        assert_eq!(TimeOfDay::parse_clock("0:30 AM"), None);
        assert_eq!(TimeOfDay::parse_clock("18:10"), Some(t("18:10")));
        assert_eq!(TimeOfDay::parse_clock("soon"), None);
    }

    #[test]
    fn formats_both_notations() {
        assert_eq!(t("06:45").format(false), "6:45 AM");
        assert_eq!(t("06:45").format(true), "06:45");
        assert_eq!(t("00:05").format(false), "12:05 AM");
        assert_eq!(t("12:00").format(false), "12:00 PM");
        assert_eq!(t("16:43").format(false), "4:43 PM");
    }

    #[test]
    fn add_minutes_wraps_past_midnight() {
        assert_eq!(t("23:55").add_minutes(10), t("00:05"));
        assert_eq!(t("00:05").add_minutes(-10), t("23:55"));
        assert_eq!(t("16:43").add_minutes(10), t("16:53"));
    }

    #[test]
    fn countdown_formatting() {
        let mins = |m: i64| TimeDelta::try_minutes(m).expect("in range");
        assert_eq!(format_countdown(mins(83)), "1h 23m");
        assert_eq!(format_countdown(mins(23)), "23m");
        assert_eq!(
            format_countdown(TimeDelta::try_seconds(30).expect("in range")),
            "<1m"
        );
        assert_eq!(format_countdown(TimeDelta::zero()), "now");
        assert_eq!(format_countdown(mins(-5)), "now");
    }

    #[test]
    fn local_instant_is_dst_aware() {
        let tz: Tz = "America/Toronto".parse().expect("tz");
        let date = NaiveDate::from_ymd_opt(2026, 3, 8).expect("date");
        let at = local_instant(date, t("06:45"), tz).expect("instant");
        assert_eq!(at.to_rfc3339(), "2026-03-08T06:45:00-04:00");
        let gap = local_instant(date, t("02:30"), tz);
        assert_eq!(gap, None);
    }

    #[test]
    fn timezone_names_parse() {
        assert!(parse_timezone("America/Toronto").is_some());
        assert!(parse_timezone("Mars/Olympus").is_none());
    }

    #[test]
    fn julian_day_number_matches_reference() {
        let date = NaiveDate::from_ymd_opt(2000, 1, 1).expect("date");
        assert_eq!(julian_day_number(date), 2_451_545);
    }

    #[test]
    fn age_formatting() {
        let now = DateTime::parse_from_rfc3339("2026-12-20T12:00:00Z")
            .expect("ts")
            .with_timezone(&Utc);
        let earlier = now - TimeDelta::try_minutes(5).expect("in range");
        assert_eq!(format_age(earlier, now), "5 min ago");
        assert_eq!(format_age(now, now), "just now");
    }
}
