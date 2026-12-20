//! Domain models: prayers, daily timings, Hijri dates, iqamah tables and the resolved day schedule.

use chrono::{DateTime, Datelike, NaiveDate, Weekday};
use chrono_tz::Tz;
use serde::{Deserialize, Serialize};

use crate::config::PrayerAdjustments;
use crate::time::{julian_day_number, local_instant, TimeOfDay};

/// One of the timings the app shows, in day order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Prayer {
    /// Pre-dawn prayer.
    Fajr,
    /// Sunrise; not a prayer, has no iqamah.
    Sunrise,
    /// Midday prayer.
    Dhuhr,
    /// Afternoon prayer.
    Asr,
    /// Sunset prayer.
    Maghrib,
    /// Night prayer.
    Isha,
}

impl Prayer {
    /// All six timings in day order.
    pub const ALL: [Prayer; 6] = [
        Prayer::Fajr,
        Prayer::Sunrise,
        Prayer::Dhuhr,
        Prayer::Asr,
        Prayer::Maghrib,
        Prayer::Isha,
    ];

    /// English name, e.g. `Fajr`.
    pub fn name(self) -> &'static str {
        match self {
            Self::Fajr => "Fajr",
            Self::Sunrise => "Sunrise",
            Self::Dhuhr => "Dhuhr",
            Self::Asr => "Asr",
            Self::Maghrib => "Maghrib",
            Self::Isha => "Isha",
        }
    }

    /// Arabic label, e.g. `الفجر`.
    pub fn label(self) -> &'static str {
        match self {
            Self::Fajr => "الفجر",
            Self::Sunrise => "الشروق",
            Self::Dhuhr => "الظهر",
            Self::Asr => "العصر",
            Self::Maghrib => "المغرب",
            Self::Isha => "العشاء",
        }
    }

    /// Whether this is one of the five daily prayers that have an athan and an iqamah.
    pub fn is_daily(self) -> bool {
        self != Self::Sunrise
    }
}

/// Calculated daily timings. Imsak, midnight and the thirds are optional because not every
/// source provides them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrayerTimes {
    /// Fajr (dawn prayer).
    pub fajr: TimeOfDay,
    /// Sunrise.
    pub sunrise: TimeOfDay,
    /// Dhuhr (solar noon).
    pub dhuhr: TimeOfDay,
    /// Asr.
    pub asr: TimeOfDay,
    /// Sunset.
    pub sunset: TimeOfDay,
    /// Maghrib (same instant as sunset for the supported sources).
    pub maghrib: TimeOfDay,
    /// Isha.
    pub isha: TimeOfDay,
    /// Imsak (start of fasting), if provided.
    pub imsak: Option<TimeOfDay>,
    /// Islamic midnight, if provided.
    pub midnight: Option<TimeOfDay>,
    /// End of the first third of the night, if provided.
    pub first_third: Option<TimeOfDay>,
    /// Start of the last third of the night, if provided.
    pub last_third: Option<TimeOfDay>,
}

impl PrayerTimes {
    /// The time for `prayer`.
    pub fn get(&self, prayer: Prayer) -> TimeOfDay {
        match prayer {
            Prayer::Fajr => self.fajr,
            Prayer::Sunrise => self.sunrise,
            Prayer::Dhuhr => self.dhuhr,
            Prayer::Asr => self.asr,
            Prayer::Maghrib => self.maghrib,
            Prayer::Isha => self.isha,
        }
    }

    /// A copy with per-prayer adjustments applied. Maghrib also moves sunset.
    pub fn with_adjustments(&self, adjustments: &PrayerAdjustments) -> Self {
        Self {
            fajr: self.fajr.add_minutes(adjustments.fajr),
            dhuhr: self.dhuhr.add_minutes(adjustments.dhuhr),
            asr: self.asr.add_minutes(adjustments.asr),
            sunset: self.sunset.add_minutes(adjustments.maghrib),
            maghrib: self.maghrib.add_minutes(adjustments.maghrib),
            isha: self.isha.add_minutes(adjustments.isha),
            ..*self
        }
    }
}

/// Hijri (Islamic) calendar date for display.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HijriDate {
    /// Day of the Hijri month (1-30).
    pub day: u8,
    /// Hijri month number (1-12).
    pub month_number: u8,
    /// English month name, e.g. `Rajab`.
    pub month_en: String,
    /// Arabic month name; empty when computed locally.
    pub month_ar: String,
    /// Hijri year, e.g. 1448.
    pub year: u16,
    /// English weekday name; empty when the source does not provide it.
    pub weekday_en: String,
    /// Arabic weekday name; empty when the source does not provide it.
    pub weekday_ar: String,
    /// Era designation, normally `AH`.
    pub designation: String,
    /// Holiday names for the day, if any.
    #[serde(default)]
    pub holidays: Vec<String>,
}

const MONTHS_EN: [&str; 12] = [
    "Muharram",
    "Safar",
    "Rabi al-Awwal",
    "Rabi al-Thani",
    "Jumada al-Ula",
    "Jumada al-Thani",
    "Rajab",
    "Sha'ban",
    "Ramadan",
    "Shawwal",
    "Dhu al-Qi'dah",
    "Dhu al-Hijjah",
];

impl HijriDate {
    /// Tabular (arithmetical) Islamic calendar date for a Gregorian date. Used when the source
    /// does not supply a Hijri date; it can differ by a day from sighting-based calendars.
    pub fn from_gregorian(date: NaiveDate) -> Self {
        let jdn = julian_day_number(date);
        let mut l = jdn - 1_948_440 + 10_632;
        let n = (l - 1) / 10_631;
        l -= 10_631 * n;
        l += 354;
        let j = ((10_985 - l) / 5_316) * ((50 * l) / 17_719) + (l / 5_670) * ((43 * l) / 15_238);
        l -= ((30 - j) / 15) * ((17_719 * j) / 50) + (j / 16) * ((15_238 * j) / 43);
        l += 29;
        let month = (24 * l) / 709;
        let day = l - (709 * month) / 24;
        let year = 30 * n + j - 30;
        let month_en = usize::try_from(month - 1)
            .ok()
            .and_then(|index| MONTHS_EN.get(index))
            .copied()
            .unwrap_or_default()
            .to_owned();
        Self {
            day: u8::try_from(day).unwrap_or(1),
            month_number: u8::try_from(month).unwrap_or(1),
            month_en,
            month_ar: String::new(),
            year: u16::try_from(year).unwrap_or(0),
            weekday_en: date.format("%A").to_string(),
            weekday_ar: String::new(),
            designation: "AH".to_owned(),
            holidays: Vec::new(),
        }
    }
}

/// Raw athan and iqamah strings for one prayer, as published by the iqamah table.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Slot {
    /// Athan value: absolute (`6:30 AM`), relative (`+10 mins`), `Sunset`, or empty.
    pub athan: String,
    /// Iqamah value: absolute, relative (`+10 mins`), or empty.
    pub iqamah: String,
}

/// The iqamah table of one masjid store, values unresolved.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct IqamahTable {
    /// Store id the table belongs to.
    pub store_id: String,
    /// Source timestamp of the last update.
    pub updated_at: String,
    /// Fajr athan and iqamah.
    pub fajr: Slot,
    /// Dhuhr athan and iqamah.
    pub dhuhr: Slot,
    /// Asr athan and iqamah.
    pub asr: Slot,
    /// Maghrib athan (often `Sunset`) and iqamah (often `+N mins`).
    pub maghrib: Slot,
    /// Isha athan and iqamah.
    pub isha: Slot,
    /// Jumu'ah athan and iqamah (single session).
    pub jummah: Slot,
    /// Jumu'ah khateeb time; empty when not published.
    pub jummah_khateeb: String,
    /// First Jumu'ah session.
    pub jummah1: Slot,
    /// Second Jumu'ah session.
    pub jummah2: Slot,
}

/// Resolved athan and iqamah for one prayer.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AthanIqamah {
    /// Athan time, when the source gives a resolvable value.
    pub athan: Option<TimeOfDay>,
    /// Iqamah time, when the source gives a resolvable value.
    pub iqamah: Option<TimeOfDay>,
}

/// The iqamah table resolved against a day's calculated times.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ResolvedIqamah {
    /// Fajr.
    pub fajr: AthanIqamah,
    /// Dhuhr.
    pub dhuhr: AthanIqamah,
    /// Asr.
    pub asr: AthanIqamah,
    /// Maghrib.
    pub maghrib: AthanIqamah,
    /// Isha.
    pub isha: AthanIqamah,
    /// Jumu'ah (single session).
    pub jummah: AthanIqamah,
    /// First Jumu'ah session.
    pub jummah1: AthanIqamah,
    /// Second Jumu'ah session.
    pub jummah2: AthanIqamah,
    /// Jumu'ah khateeb time, when published.
    pub khateeb: Option<TimeOfDay>,
}

/// A schedule value from the iqamah table.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ScheduleValue {
    /// Absolute clock time.
    Clock(TimeOfDay),
    /// Minutes relative to the calculated prayer time.
    Offset(i32),
    /// The calculated sunset.
    Sunset,
}

impl ScheduleValue {
    /// Parses `6:30 AM`, `18:30`, `Sunset`, `+10 mins`, `-5 min`, or `10 minutes`.
    /// Returns `None` for empty or unrecognised text.
    fn parse(text: &str) -> Option<Self> {
        let trimmed = text.trim();
        if trimmed.is_empty() {
            return None;
        }
        let lower = trimmed.to_ascii_lowercase();
        if lower == "sunset" {
            return Some(Self::Sunset);
        }
        if lower.starts_with(['+', '-']) || lower.contains("min") {
            let (sign, rest) = if let Some(rest) = lower.strip_prefix('-') {
                (-1, rest)
            } else {
                (1, lower.strip_prefix('+').unwrap_or(lower.as_str()))
            };
            let number = rest
                .trim()
                .trim_end_matches(|c: char| c.is_ascii_alphabetic())
                .trim();
            if let Ok(minutes) = number.parse::<i32>() {
                return Some(Self::Offset(sign * minutes));
            }
        }
        TimeOfDay::parse_clock(trimmed).map(Self::Clock)
    }

    /// Resolves to a concrete time given the calculated prayer time and sunset.
    fn resolve(self, calculated: TimeOfDay, sunset: TimeOfDay) -> TimeOfDay {
        match self {
            Self::Clock(time) => time,
            Self::Offset(minutes) => calculated.add_minutes(minutes),
            Self::Sunset => sunset,
        }
    }
}

fn resolve_slot(slot: &Slot, calculated: TimeOfDay, sunset: TimeOfDay) -> AthanIqamah {
    AthanIqamah {
        athan: ScheduleValue::parse(&slot.athan).map(|value| value.resolve(calculated, sunset)),
        iqamah: ScheduleValue::parse(&slot.iqamah).map(|value| value.resolve(calculated, sunset)),
    }
}

impl IqamahTable {
    /// Resolves every slot against `base`. Relative values (`+N mins`) are measured from the
    /// calculated prayer time; `Sunset` resolves to `base.sunset`; empty or unknown values become
    /// `None`.
    pub fn resolve_athans(&self, base: &PrayerTimes) -> ResolvedIqamah {
        let sunset = base.sunset;
        ResolvedIqamah {
            fajr: resolve_slot(&self.fajr, base.fajr, sunset),
            dhuhr: resolve_slot(&self.dhuhr, base.dhuhr, sunset),
            asr: resolve_slot(&self.asr, base.asr, sunset),
            maghrib: resolve_slot(&self.maghrib, base.maghrib, sunset),
            isha: resolve_slot(&self.isha, base.isha, sunset),
            jummah: resolve_slot(&self.jummah, base.dhuhr, sunset),
            jummah1: resolve_slot(&self.jummah1, base.dhuhr, sunset),
            jummah2: resolve_slot(&self.jummah2, base.dhuhr, sunset),
            khateeb: TimeOfDay::parse_clock(&self.jummah_khateeb),
        }
    }
}

/// One row of the display: the calculated athan and the masjid iqamah.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PrayerEntry {
    /// Which timing this row is.
    pub prayer: Prayer,
    /// Calculated athan (adjusted). Always present for the six timings.
    pub athan: Option<TimeOfDay>,
    /// Masjid iqamah. `None` for sunrise and for unresolvable values.
    pub iqamah: Option<TimeOfDay>,
}

/// Jumu'ah details for the schedule.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Jummah {
    /// First session.
    pub first: AthanIqamah,
    /// Second session.
    pub second: AthanIqamah,
    /// Khateeb time, when published.
    pub khateeb: Option<TimeOfDay>,
}

/// What the app renders for one day: calculated times, iqamah and Jumu'ah.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DaySchedule {
    /// Local date this schedule applies to.
    pub date: NaiveDate,
    /// Calculated timings with adjustments applied.
    pub times: PrayerTimes,
    /// The six timings in day order.
    pub entries: Vec<PrayerEntry>,
    /// Jumu'ah sessions and khateeb.
    pub jummah: Jummah,
    /// Hijri date to display, when known.
    pub hijri: Option<HijriDate>,
}

impl DaySchedule {
    /// Builds the day's schedule from calculated `times`, the iqamah table, per-prayer
    /// adjustments and an optional Hijri date.
    pub fn build(
        date: NaiveDate,
        times: &PrayerTimes,
        iqamah: &IqamahTable,
        adjustments: &PrayerAdjustments,
        hijri: Option<HijriDate>,
    ) -> Self {
        let times = times.with_adjustments(adjustments);
        let resolved = iqamah.resolve_athans(&times);
        let entries = Prayer::ALL
            .iter()
            .map(|&prayer| PrayerEntry {
                prayer,
                athan: Some(times.get(prayer)),
                iqamah: match prayer {
                    Prayer::Fajr => resolved.fajr.iqamah,
                    Prayer::Dhuhr => resolved.dhuhr.iqamah,
                    Prayer::Asr => resolved.asr.iqamah,
                    Prayer::Maghrib => resolved.maghrib.iqamah,
                    Prayer::Isha => resolved.isha.iqamah,
                    Prayer::Sunrise => None,
                },
            })
            .collect();
        Self {
            date,
            times,
            entries,
            jummah: Jummah {
                first: resolved.jummah1,
                second: resolved.jummah2,
                khateeb: resolved.khateeb,
            },
            hijri,
        }
    }

    /// The row for `prayer`, if present.
    pub fn entry(&self, prayer: Prayer) -> Option<&PrayerEntry> {
        self.entries.iter().find(|entry| entry.prayer == prayer)
    }

    /// Whether the date is a Friday, when the Dhuhr slot shows Jumu'ah instead.
    pub fn is_friday(&self) -> bool {
        self.date.weekday() == Weekday::Fri
    }
}

/// Which time a countdown targets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TargetKind {
    /// The athan (calculated prayer time).
    Athan,
    /// The masjid iqamah.
    Iqamah,
}

/// The next target for a countdown.
#[derive(Clone, Debug, PartialEq)]
pub struct NextPrayer {
    /// Prayer the countdown is for.
    pub prayer: Prayer,
    /// Whether the target is the athan or the iqamah.
    pub kind: TargetKind,
    /// Instant of the target in the timezone of `now`.
    pub at: DateTime<Tz>,
    /// Time from `now` until `at` (positive).
    pub remaining: chrono::TimeDelta,
}

type Pick = fn(&PrayerEntry) -> Option<(TargetKind, TimeOfDay)>;

fn iqamah_target(entry: &PrayerEntry) -> Option<(TargetKind, TimeOfDay)> {
    entry.iqamah.map(|time| (TargetKind::Iqamah, time))
}

fn athan_target(entry: &PrayerEntry) -> Option<(TargetKind, TimeOfDay)> {
    entry.athan.map(|time| (TargetKind::Athan, time))
}

fn prayer_target(entry: &PrayerEntry) -> Option<(TargetKind, TimeOfDay)> {
    iqamah_target(entry).or_else(|| athan_target(entry))
}

fn targets(
    date: NaiveDate,
    entries: &[PrayerEntry],
    tz: Tz,
    pick: Pick,
) -> Vec<(Prayer, TargetKind, DateTime<Tz>)> {
    entries
        .iter()
        .filter(|entry| entry.prayer.is_daily())
        .filter_map(|entry| {
            let (kind, time) = pick(entry)?;
            let at = local_instant(date, time, tz)?;
            Some((entry.prayer, kind, at))
        })
        .collect()
}

fn next_with(
    now: DateTime<Tz>,
    today: &DaySchedule,
    tomorrow: Option<&DaySchedule>,
    pick: Pick,
) -> Option<NextPrayer> {
    let tz = now.timezone();
    let found = targets(today.date, &today.entries, tz, pick)
        .into_iter()
        .find(|(_, _, at)| *at > now);
    let (prayer, kind, at) = found.or_else(|| {
        let (date, entries) = match tomorrow {
            Some(schedule) => (schedule.date, schedule.entries.as_slice()),
            None => (today.date.succ_opt()?, today.entries.as_slice()),
        };
        targets(date, entries, tz, pick).into_iter().next()
    })?;
    Some(NextPrayer {
        prayer,
        kind,
        at,
        remaining: at - now,
    })
}

/// Next countdown target: the iqamah when known, otherwise the athan.
///
/// Looks through `today` first, then `tomorrow` (its Fajr). When `tomorrow` is `None`, the
/// fallback is today's entries shifted to the next calendar date, which can be off by a few
/// minutes from the true next-day Fajr.
pub fn next_prayer(
    now: DateTime<Tz>,
    today: &DaySchedule,
    tomorrow: Option<&DaySchedule>,
) -> Option<NextPrayer> {
    next_with(now, today, tomorrow, prayer_target)
}

/// Like [`next_prayer`] but always targets the iqamah.
pub fn next_iqamah(
    now: DateTime<Tz>,
    today: &DaySchedule,
    tomorrow: Option<&DaySchedule>,
) -> Option<NextPrayer> {
    next_with(now, today, tomorrow, iqamah_target)
}

/// Like [`next_prayer`] but always targets the athan.
pub fn next_athan(
    now: DateTime<Tz>,
    today: &DaySchedule,
    tomorrow: Option<&DaySchedule>,
) -> Option<NextPrayer> {
    next_with(now, today, tomorrow, athan_target)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::time::TimeOfDay;
    use chrono::{NaiveDate, TimeZone};

    fn t(text: &str) -> TimeOfDay {
        TimeOfDay::parse_24h(text).expect("valid time")
    }

    fn sample_times() -> PrayerTimes {
        PrayerTimes {
            fajr: t("06:20"),
            sunrise: t("07:47"),
            dhuhr: t("12:15"),
            asr: t("14:26"),
            sunset: t("16:43"),
            maghrib: t("16:43"),
            isha: t("18:10"),
            imsak: Some(t("06:10")),
            midnight: Some(t("00:15")),
            first_third: Some(t("21:45")),
            last_third: Some(t("02:46")),
        }
    }

    fn slot(athan: &str, iqamah: &str) -> Slot {
        Slot {
            athan: athan.to_owned(),
            iqamah: iqamah.to_owned(),
        }
    }

    fn sample_table() -> IqamahTable {
        IqamahTable {
            store_id: "muslimoon".to_owned(),
            updated_at: "2026-12-20T00:00:00.197Z".to_owned(),
            fajr: slot("6:30 AM", "6:45 AM"),
            dhuhr: slot("12:30 PM", "12:45 PM"),
            asr: slot("3:15 PM", "3:30 PM"),
            maghrib: slot("Sunset", "+10 mins"),
            isha: slot("7:45 PM", "8:00 PM"),
            jummah: slot("12:30 PM", "1:00 PM"),
            jummah_khateeb: String::new(),
            jummah1: slot("12:30 PM", "1:00 PM"),
            jummah2: slot("1:40 PM", "2:05 PM"),
        }
    }

    fn schedule(date: NaiveDate) -> DaySchedule {
        DaySchedule::build(
            date,
            &sample_times(),
            &sample_table(),
            &PrayerAdjustments::default(),
            None,
        )
    }

    #[test]
    fn resolves_maghrib_symbols_and_offsets() {
        let resolved = sample_table().resolve_athans(&sample_times());
        assert_eq!(resolved.maghrib.athan, Some(t("16:43")));
        assert_eq!(resolved.maghrib.iqamah, Some(t("16:53")));
        assert_eq!(resolved.fajr.iqamah, Some(t("06:45")));
        assert_eq!(resolved.khateeb, None);
    }

    #[test]
    fn schedule_parses_every_value_form() {
        assert_eq!(
            ScheduleValue::parse("+10 mins"),
            Some(ScheduleValue::Offset(10))
        );
        assert_eq!(
            ScheduleValue::parse("-5 min"),
            Some(ScheduleValue::Offset(-5))
        );
        assert_eq!(
            ScheduleValue::parse("15 minutes"),
            Some(ScheduleValue::Offset(15))
        );
        assert_eq!(ScheduleValue::parse("sunset"), Some(ScheduleValue::Sunset));
        assert_eq!(
            ScheduleValue::parse("18:30"),
            Some(ScheduleValue::Clock(t("18:30")))
        );
        assert_eq!(ScheduleValue::parse(""), None);
        assert_eq!(ScheduleValue::parse("later"), None);
    }

    #[test]
    fn entries_cover_six_timings_with_iqamah_only_on_daily_prayers() {
        let day = schedule(NaiveDate::from_ymd_opt(2026, 12, 20).expect("date"));
        assert_eq!(day.entries.len(), 6);
        assert_eq!(day.entry(Prayer::Sunrise).and_then(|e| e.iqamah), None);
        assert_eq!(
            day.entry(Prayer::Dhuhr).and_then(|e| e.iqamah),
            Some(t("12:45"))
        );
        assert_eq!(
            day.entry(Prayer::Dhuhr).and_then(|e| e.athan),
            Some(t("12:15"))
        );
        assert_eq!(day.jummah.first.iqamah, Some(t("13:00")));
        assert_eq!(day.jummah.second.athan, Some(t("13:40")));
    }

    #[test]
    fn adjustments_move_athan_and_sunset() {
        let adjustments = PrayerAdjustments {
            maghrib: 2,
            fajr: -3,
            ..PrayerAdjustments::default()
        };
        let adjusted = sample_times().with_adjustments(&adjustments);
        assert_eq!(adjusted.maghrib, t("16:45"));
        assert_eq!(adjusted.sunset, t("16:45"));
        assert_eq!(adjusted.fajr, t("06:17"));
        assert_eq!(adjusted.dhuhr, t("12:15"));
    }

    #[test]
    fn next_prayer_counts_down_to_iqamah() {
        let tz: Tz = "America/Toronto".parse().expect("tz");
        let date = NaiveDate::from_ymd_opt(2026, 12, 20).expect("date");
        let day = schedule(date);
        let now = tz
            .with_ymd_and_hms(2026, 12, 20, 13, 0, 0)
            .single()
            .expect("now");
        let next = next_prayer(now, &day, None).expect("next");
        assert_eq!(next.prayer, Prayer::Asr);
        assert_eq!(next.kind, TargetKind::Iqamah);
        assert_eq!(
            next.remaining,
            chrono::TimeDelta::try_minutes(150).expect("150")
        );
    }

    #[test]
    fn next_athan_and_iqamah_helpers_differ() {
        let tz: Tz = "America/Toronto".parse().expect("tz");
        let day = schedule(NaiveDate::from_ymd_opt(2026, 12, 20).expect("date"));
        let now = tz
            .with_ymd_and_hms(2026, 12, 20, 13, 0, 0)
            .single()
            .expect("now");
        let athan = next_athan(now, &day, None).expect("athan");
        assert_eq!(athan.prayer, Prayer::Asr);
        assert_eq!(athan.kind, TargetKind::Athan);
        assert_eq!(
            athan.remaining,
            chrono::TimeDelta::try_minutes(86).expect("86")
        );
        let iqamah = next_iqamah(now, &day, None).expect("iqamah");
        assert_eq!(iqamah.kind, TargetKind::Iqamah);
    }

    #[test]
    fn after_isha_iqamah_wraps_to_next_fajr() {
        let tz: Tz = "America/Toronto".parse().expect("tz");
        let day = schedule(NaiveDate::from_ymd_opt(2026, 12, 20).expect("date"));
        let now = tz
            .with_ymd_and_hms(2026, 12, 20, 20, 30, 0)
            .single()
            .expect("now");
        let next = next_prayer(now, &day, None).expect("next");
        assert_eq!(next.prayer, Prayer::Fajr);
        assert_eq!(
            next.at.date_naive(),
            NaiveDate::from_ymd_opt(2026, 12, 21).expect("date")
        );
        assert_eq!(
            next.remaining,
            chrono::TimeDelta::try_minutes(615).expect("615")
        );
    }

    #[test]
    fn wrap_uses_tomorrow_schedule_when_given() {
        let tz: Tz = "America/Toronto".parse().expect("tz");
        let today = schedule(NaiveDate::from_ymd_opt(2026, 12, 20).expect("date"));
        let mut tomorrow = schedule(NaiveDate::from_ymd_opt(2026, 12, 21).expect("date"));
        tomorrow.times.fajr = t("06:19");
        tomorrow.entries[0].iqamah = Some(t("06:44"));
        let now = tz
            .with_ymd_and_hms(2026, 12, 20, 20, 30, 0)
            .single()
            .expect("now");
        let next = next_prayer(now, &today, Some(&tomorrow)).expect("next");
        assert_eq!(next.prayer, Prayer::Fajr);
        assert_eq!(
            next.remaining,
            chrono::TimeDelta::try_minutes(614).expect("614")
        );
    }

    #[test]
    fn wrap_is_dst_safe() {
        let tz: Tz = "America/Toronto".parse().expect("tz");
        let day = schedule(NaiveDate::from_ymd_opt(2026, 3, 7).expect("date"));
        let now = tz
            .with_ymd_and_hms(2026, 3, 7, 20, 30, 0)
            .single()
            .expect("now");
        let next = next_prayer(now, &day, None).expect("next");
        assert_eq!(next.prayer, Prayer::Fajr);
        assert_eq!(next.at.to_rfc3339(), "2026-03-08T06:45:00-04:00");
        assert_eq!(
            next.remaining,
            chrono::TimeDelta::try_minutes(555).expect("555")
        );
    }

    #[test]
    fn hijri_from_gregorian_is_close_to_source() {
        let hijri = HijriDate::from_gregorian(NaiveDate::from_ymd_opt(2026, 12, 20).expect("date"));
        assert_eq!(hijri.year, 1448);
        assert_eq!(hijri.month_number, 7);
        assert_eq!(hijri.month_en, "Rajab");
        assert!((10..=11).contains(&hijri.day));
    }

    #[test]
    fn friday_detection() {
        let friday = schedule(NaiveDate::from_ymd_opt(2026, 12, 18).expect("date"));
        assert!(friday.is_friday());
        let sunday = schedule(NaiveDate::from_ymd_opt(2026, 12, 20).expect("date"));
        assert!(!sunday.is_friday());
    }
}
