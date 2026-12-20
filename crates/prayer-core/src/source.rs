//! Data sources: fetching (through the system `curl`), parsing, and the cached snapshot service.

use std::collections::HashMap;
use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;

use chrono::{DateTime, NaiveDate, Utc};
use serde::{Deserialize, Serialize};

use crate::calc;
use crate::config::{
    write_atomic, IqamahConfig, PrayerTimesConfig, Settings, PRAYERS_URL, PRAYER_TIMES_URL,
};
use crate::model::{DaySchedule, HijriDate, IqamahTable, PrayerTimes, Slot};
use crate::time::{now_in, parse_timezone, TimeOfDay};
use chrono_tz::Tz;

const USER_AGENT: &str = "prayer-times-webos/0.1";
const PRAYER_TIMES_FILE: &str = "prayer-times.json";
const PRAYERS_FILE: &str = "prayers.json";
const SNAPSHOT_FILE: &str = "snapshot.json";

/// Error fetching, parsing or caching source data.
#[derive(Debug)]
pub enum SourceError {
    /// The URL could not be fetched.
    Fetch {
        /// URL that failed.
        url: String,
        /// Error text from the transport.
        message: String,
    },
    /// The response was not the expected JSON shape or had an invalid value.
    Parse(String),
    /// The requested store id is not in the iqamah table.
    UnknownStore {
        /// Store id that was requested.
        wanted: String,
        /// Store ids present in the response.
        available: Vec<String>,
    },
    /// The cache exists but cannot be read or decoded.
    Cache(String),
    /// A file operation failed.
    Io(io::Error),
}

impl fmt::Display for SourceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Fetch { url, message } => write!(f, "fetching {url} failed: {message}"),
            Self::Parse(message) => write!(f, "unexpected response: {message}"),
            Self::UnknownStore { wanted, available } => write!(
                f,
                "store `{wanted}` not found; available: {}",
                available.join(", ")
            ),
            Self::Cache(message) => write!(f, "cache unreadable: {message}"),
            Self::Io(error) => write!(f, "I/O error: {error}"),
        }
    }
}

impl std::error::Error for SourceError {}

impl From<io::Error> for SourceError {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

/// Fetches a URL and returns the response body as text.
pub trait Fetcher {
    /// GETs `url` and returns the body.
    fn get(&self, url: &str) -> Result<String, SourceError>;
}

/// Fetches with the system `curl` binary (the TV ships `/usr/bin/curl`, so the app carries no
/// TLS stack).
#[derive(Clone, Copy, Debug, Default)]
pub struct CurlFetcher;

impl Fetcher for CurlFetcher {
    fn get(&self, url: &str) -> Result<String, SourceError> {
        if !(url.starts_with("https://") || url.starts_with("http://")) {
            return Err(fetch_error(url, "only http and https URLs are supported"));
        }
        let output = Command::new("curl")
            .args([
                "-fsSL",
                "--max-time",
                "15",
                "--compressed",
                "--user-agent",
                USER_AGENT,
            ])
            .arg(url)
            .output()
            .map_err(|error| fetch_error(url, &error.to_string()))?;
        if !output.status.success() {
            let message = String::from_utf8_lossy(&output.stderr).trim().to_owned();
            return Err(fetch_error(url, &message));
        }
        String::from_utf8(output.stdout).map_err(|error| {
            SourceError::Parse(format!("response from {url} is not UTF-8: {error}"))
        })
    }
}

/// Serves canned responses by URL; any other URL fails. Intended for tests.
#[derive(Clone, Debug, Default)]
pub struct FixtureFetcher {
    responses: HashMap<String, String>,
}

impl FixtureFetcher {
    /// Creates a fetcher from `(url, body)` pairs.
    pub fn new<I, K, V>(entries: I) -> Self
    where
        I: IntoIterator<Item = (K, V)>,
        K: Into<String>,
        V: Into<String>,
    {
        Self {
            responses: entries
                .into_iter()
                .map(|(url, body)| (url.into(), body.into()))
                .collect(),
        }
    }
}

impl Fetcher for FixtureFetcher {
    fn get(&self, url: &str) -> Result<String, SourceError> {
        self.responses
            .get(url)
            .cloned()
            .ok_or_else(|| fetch_error(url, "no fixture for this URL"))
    }
}

fn fetch_error(url: &str, message: &str) -> SourceError {
    SourceError::Fetch {
        url: url.to_owned(),
        message: message.to_owned(),
    }
}

/// Prayer timings from a source, with the Hijri date when the source provides one.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ParsedPrayerTimes {
    /// Calculated timings.
    pub times: PrayerTimes,
    /// Hijri date from the source, if present.
    pub hijri: Option<HijriDate>,
}

/// A time value as published: either `HH:MM` / `h:mm AM` text, or minutes after midnight.
#[derive(Deserialize)]
#[serde(untagged)]
enum RawTime {
    Text(String),
    Minutes(u16),
}

impl RawTime {
    fn into_time(self, name: &str) -> Result<TimeOfDay, SourceError> {
        match self {
            Self::Text(text) => {
                TimeOfDay::parse_24h(&text).or_else(|| TimeOfDay::parse_clock(&text))
            }
            Self::Minutes(minutes) => Some(TimeOfDay::from_minutes(i64::from(minutes))),
        }
        .ok_or_else(|| SourceError::Parse(format!("invalid {name} time")))
    }
}

fn optional_time(value: Option<RawTime>, name: &str) -> Result<Option<TimeOfDay>, SourceError> {
    value.map(|raw| raw.into_time(name)).transpose()
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct RawTimings {
    fajr: RawTime,
    sunrise: RawTime,
    dhuhr: RawTime,
    asr: RawTime,
    sunset: Option<RawTime>,
    maghrib: RawTime,
    isha: RawTime,
    imsak: Option<RawTime>,
    midnight: Option<RawTime>,
    #[serde(rename = "Firstthird")]
    first_third: Option<RawTime>,
    #[serde(rename = "Lastthird")]
    last_third: Option<RawTime>,
}

#[derive(Deserialize)]
struct RawName {
    en: String,
    #[serde(default)]
    ar: String,
}

#[derive(Deserialize)]
struct RawMonth {
    number: u8,
    en: String,
    #[serde(default)]
    ar: String,
}

#[derive(Deserialize)]
struct RawDesignation {
    #[serde(default)]
    abbreviated: String,
}

#[derive(Deserialize)]
struct RawHijri {
    day: String,
    year: String,
    weekday: Option<RawName>,
    month: RawMonth,
    designation: Option<RawDesignation>,
    #[serde(default)]
    holidays: Vec<String>,
}

#[derive(Deserialize)]
struct RawPrayerTimes {
    timings: RawTimings,
    hijri: Option<RawHijri>,
}

fn invalid(what: &str) -> SourceError {
    SourceError::Parse(format!("invalid {what}"))
}

fn hijri_from_raw(raw: RawHijri) -> Result<HijriDate, SourceError> {
    let day: u8 = raw.day.trim().parse().map_err(|_| invalid("Hijri day"))?;
    let year: u16 = raw.year.trim().parse().map_err(|_| invalid("Hijri year"))?;
    let (weekday_en, weekday_ar) = raw
        .weekday
        .map(|weekday| (weekday.en, weekday.ar))
        .unwrap_or_default();
    let designation = raw
        .designation
        .map(|designation| designation.abbreviated)
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| "AH".to_owned());
    Ok(HijriDate {
        day,
        month_number: raw.month.number,
        month_en: raw.month.en,
        month_ar: raw.month.ar,
        year,
        weekday_en,
        weekday_ar,
        designation,
        holidays: raw.holidays,
    })
}

/// Parses `GET /api/prayer-times-cached`: a `timings` object (Fajr, Sunrise, …, `Firstthird`,
/// `Lastthird`) and an optional `hijri` object. Times may be `HH:MM` text or minutes.
pub fn parse_prayer_times(json: &str) -> Result<ParsedPrayerTimes, SourceError> {
    let raw: RawPrayerTimes =
        serde_json::from_str(json).map_err(|error| SourceError::Parse(error.to_string()))?;
    let timings = raw.timings;
    let maghrib = timings.maghrib.into_time("Maghrib")?;
    let times = PrayerTimes {
        fajr: timings.fajr.into_time("Fajr")?,
        sunrise: timings.sunrise.into_time("Sunrise")?,
        dhuhr: timings.dhuhr.into_time("Dhuhr")?,
        asr: timings.asr.into_time("Asr")?,
        sunset: optional_time(timings.sunset, "Sunset")?.unwrap_or(maghrib),
        maghrib,
        isha: timings.isha.into_time("Isha")?,
        imsak: optional_time(timings.imsak, "Imsak")?,
        midnight: optional_time(timings.midnight, "Midnight")?,
        first_third: optional_time(timings.first_third, "Firstthird")?,
        last_third: optional_time(timings.last_third, "Lastthird")?,
    };
    let hijri = raw.hijri.map(hijri_from_raw).transpose()?;
    Ok(ParsedPrayerTimes { times, hijri })
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct RawStore {
    id: String,
    store_id: String,
    fajr_athan: String,
    fajr_iqamah: String,
    dhuhr_athan: String,
    dhuhr_iqamah: String,
    asr_athan: String,
    asr_iqamah: String,
    maghrib_athan: String,
    maghrib_iqamah: String,
    isha_athan: String,
    isha_iqamah: String,
    jummah_athan: String,
    jummah_iqamah: String,
    jummah_khateeb: String,
    jummah1_athan: String,
    jummah1_iqamah: String,
    jummah2_athan: String,
    jummah2_iqamah: String,
    updated_at: String,
}

impl RawStore {
    fn into_table(self) -> IqamahTable {
        let slot = |athan: String, iqamah: String| Slot { athan, iqamah };
        IqamahTable {
            store_id: if self.store_id.is_empty() {
                self.id
            } else {
                self.store_id
            },
            updated_at: self.updated_at,
            fajr: slot(self.fajr_athan, self.fajr_iqamah),
            dhuhr: slot(self.dhuhr_athan, self.dhuhr_iqamah),
            asr: slot(self.asr_athan, self.asr_iqamah),
            maghrib: slot(self.maghrib_athan, self.maghrib_iqamah),
            isha: slot(self.isha_athan, self.isha_iqamah),
            jummah: slot(self.jummah_athan, self.jummah_iqamah),
            jummah_khateeb: self.jummah_khateeb,
            jummah1: slot(self.jummah1_athan, self.jummah1_iqamah),
            jummah2: slot(self.jummah2_athan, self.jummah2_iqamah),
        }
    }
}

/// Parses `GET /api/prayers-cached` (an array of store objects) and selects the store whose
/// `storeId` (or `id`) equals `store_id`.
pub fn parse_prayers(json: &str, store_id: &str) -> Result<IqamahTable, SourceError> {
    let stores: Vec<RawStore> =
        serde_json::from_str(json).map_err(|error| SourceError::Parse(error.to_string()))?;
    let wanted = store_id.trim();
    let available = stores
        .iter()
        .map(|store| {
            if store.store_id.is_empty() {
                store.id.clone()
            } else {
                store.store_id.clone()
            }
        })
        .collect();
    stores
        .into_iter()
        .find(|store| store.store_id == wanted || store.id == wanted)
        .map(RawStore::into_table)
        .ok_or_else(|| SourceError::UnknownStore {
            wanted: wanted.to_owned(),
            available,
        })
}

/// Reads the IANA timezone from `GET /api/org-settings` (`timezone` field). Returns `None` when
/// the field is missing or not a valid timezone.
pub fn parse_org_timezone(json: &str) -> Option<String> {
    let value: serde_json::Value = serde_json::from_str(json).ok()?;
    value
        .get("timezone")?
        .as_str()
        .map(str::to_owned)
        .filter(|name| parse_timezone(name).is_some())
}

/// Raw response bodies to cache, keyed by file name.
type RawFiles = Vec<(&'static str, String)>;

/// Everything the app needs for one local day, as fetched or calculated.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Snapshot {
    /// Local date the timings belong to (in `timezone`).
    pub date: NaiveDate,
    /// IANA timezone the snapshot was built for.
    pub timezone: String,
    /// Calculated timings and the source's Hijri date, if any.
    pub prayer_times: ParsedPrayerTimes,
    /// Hijri date to display (from the source, or computed when absent).
    pub hijri: HijriDate,
    /// Iqamah table for the configured store.
    pub iqamah: IqamahTable,
    /// When the data was fetched or calculated.
    pub fetched_at: DateTime<Utc>,
    /// `true` when this snapshot came from the cache after a failed refresh.
    pub stale: bool,
}

impl Snapshot {
    /// Builds the display schedule using `adjustments` from the current settings.
    pub fn schedule(&self, adjustments: &crate::config::PrayerAdjustments) -> DaySchedule {
        DaySchedule::build(
            self.date,
            &self.prayer_times.times,
            &self.iqamah,
            adjustments,
            Some(self.hijri.clone()),
        )
    }
}

/// Loads the last snapshot written by [`Service::refresh`]. The result is always marked
/// `stale: true`, because it was not fetched by this process.
pub fn load_cache(cache_dir: &Path) -> Result<Snapshot, SourceError> {
    let text = fs::read_to_string(cache_dir.join(SNAPSHOT_FILE))?;
    let mut snapshot: Snapshot =
        serde_json::from_str(&text).map_err(|error| SourceError::Cache(error.to_string()))?;
    snapshot.stale = true;
    Ok(snapshot)
}

/// Fetches, parses and caches source data.
pub struct Service<F: Fetcher> {
    fetcher: F,
    cache_dir: PathBuf,
}

impl<F: Fetcher> Service<F> {
    /// Creates a service that fetches through `fetcher` and caches under `cache_dir`.
    pub fn new(fetcher: F, cache_dir: impl Into<PathBuf>) -> Self {
        Self {
            fetcher,
            cache_dir: cache_dir.into(),
        }
    }

    /// Refreshes the snapshot for `settings`.
    ///
    /// On success the raw responses and the snapshot are written to the cache directory. If
    /// fetching or parsing fails, the cached snapshot is returned with `stale: true`; the
    /// original error is returned only when no usable cache exists. A cache write failure does
    /// not hide fresh data.
    pub fn refresh(&self, settings: &Settings) -> Result<Snapshot, SourceError> {
        match self.fetch(settings) {
            Ok((snapshot, raw)) => {
                let _ = self.write_cache(&snapshot, &raw);
                Ok(snapshot)
            }
            Err(error) => load_cache(&self.cache_dir)
                .map(|mut cached| {
                    cached.stale = true;
                    cached
                })
                .map_err(|_| error),
        }
    }

    fn fetch(&self, settings: &Settings) -> Result<(Snapshot, RawFiles), SourceError> {
        let tz: Tz = parse_timezone(&settings.timezone).ok_or_else(|| {
            SourceError::Parse(format!("unknown timezone `{}`", settings.timezone))
        })?;
        let date = now_in(tz).date_naive();
        let mut raw = Vec::new();

        let prayer_times = match &settings.prayer_times {
            PrayerTimesConfig::Local { method, madhab } => ParsedPrayerTimes {
                times: calc::calculate(
                    date,
                    settings.location.latitude,
                    settings.location.longitude,
                    tz,
                    *method,
                    *madhab,
                ),
                hijri: Some(HijriDate::from_gregorian(date)),
            },
            PrayerTimesConfig::AbuHuraira => self.load_prayer_times(PRAYER_TIMES_URL, &mut raw)?,
            PrayerTimesConfig::Custom { url } => self.load_prayer_times(url, &mut raw)?,
        };

        let iqamah_url = match &settings.iqamah {
            IqamahConfig::AbuHuraira => PRAYERS_URL,
            IqamahConfig::Custom { url } => url.as_str(),
        };
        let body = self.fetcher.get(iqamah_url)?;
        let iqamah = parse_prayers(&body, &settings.store_id)?;
        raw.push((PRAYERS_FILE, body));

        let hijri = prayer_times
            .hijri
            .clone()
            .unwrap_or_else(|| HijriDate::from_gregorian(date));
        let snapshot = Snapshot {
            date,
            timezone: settings.timezone.clone(),
            prayer_times,
            hijri,
            iqamah,
            fetched_at: Utc::now(),
            stale: false,
        };
        Ok((snapshot, raw))
    }

    fn load_prayer_times(
        &self,
        url: &str,
        raw: &mut RawFiles,
    ) -> Result<ParsedPrayerTimes, SourceError> {
        let body = self.fetcher.get(url)?;
        let parsed = parse_prayer_times(&body)?;
        raw.push((PRAYER_TIMES_FILE, body));
        Ok(parsed)
    }

    fn write_cache(
        &self,
        snapshot: &Snapshot,
        raw: &[(&'static str, String)],
    ) -> Result<(), SourceError> {
        fs::create_dir_all(&self.cache_dir)?;
        for (name, body) in raw {
            write_atomic(&self.cache_dir.join(name), body.as_bytes())?;
        }
        let json = serde_json::to_string(snapshot)
            .map_err(|error| SourceError::Parse(error.to_string()))?;
        write_atomic(&self.cache_dir.join(SNAPSHOT_FILE), json.as_bytes())?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::temp_dir;

    const PRAYER_TIMES_JSON: &str = r#"{
      "timings": {"Fajr": "06:20", "Sunrise": "07:47", "Dhuhr": "12:15", "Asr": "14:26",
                  "Sunset": "16:43", "Maghrib": "16:43", "Isha": "18:10", "Imsak": "06:10",
                  "Midnight": "00:15", "Firstthird": "21:45", "Lastthird": "02:46"},
      "hijri": {"date": "11-07-1448", "format": "DD-MM-YYYY", "day": "11",
                "weekday": {"en": "Al Ahad", "ar": "الأحد"},
                "month": {"number": 7, "en": "Rajab", "ar": "رجب", "days": 30},
                "year": "1448", "designation": {"abbreviated": "AH", "expanded": "Anno Hegirae"},
                "holidays": [], "adjustedHolidays": [], "method": "HJCoSA"}
    }"#;

    const PRAYERS_JSON: &str = r#"[{"id": "muslimoon", "storeId": "muslimoon",
      "fajrAthan": "6:30 AM", "fajrIqamah": "6:45 AM", "dhuhrAthan": "12:30 PM",
      "dhuhrIqamah": "12:45 PM", "asrAthan": "3:15 PM", "asrIqamah": "3:30 PM",
      "maghribAthan": "Sunset", "maghribIqamah": "+10 mins", "ishaAthan": "7:45 PM",
      "ishaIqamah": "8:00 PM", "jummahAthan": "12:30 PM", "jummahIqamah": "1:00 PM",
      "jummahKhateeb": "", "jummah1Athan": "12:30 PM", "jummah1Iqamah": "1:00 PM",
      "jummah2Athan": "1:40 PM", "jummah2Iqamah": "2:05 PM",
      "updatedAt": "2026-12-20T00:00:00.197Z"}]"#;

    fn t(text: &str) -> TimeOfDay {
        TimeOfDay::parse_24h(text).expect("time")
    }

    #[test]
    fn parses_timings_and_hijri() {
        let parsed = parse_prayer_times(PRAYER_TIMES_JSON).expect("parse");
        assert_eq!(parsed.times.fajr, t("06:20"));
        assert_eq!(parsed.times.last_third, Some(t("02:46")));
        let hijri = parsed.hijri.expect("hijri");
        assert_eq!(hijri.day, 11);
        assert_eq!(hijri.year, 1448);
        assert_eq!(hijri.month_en, "Rajab");
    }

    #[test]
    fn accepts_minutes_and_missing_sunset() {
        let json = r#"{"timings": {"Fajr": 380, "Sunrise": "07:47", "Dhuhr": "12:15",
            "Asr": "14:26", "Maghrib": "16:43", "Isha": "18:10"}}"#;
        let parsed = parse_prayer_times(json).expect("parse");
        assert_eq!(parsed.times.fajr, t("06:20"));
        assert_eq!(parsed.times.sunset, t("16:43"));
        assert!(parsed.hijri.is_none());
    }

    #[test]
    fn rejects_bad_time_values() {
        let json = r#"{"timings": {"Fajr": "soon", "Sunrise": "07:47", "Dhuhr": "12:15",
            "Asr": "14:26", "Maghrib": "16:43", "Isha": "18:10"}}"#;
        assert!(matches!(
            parse_prayer_times(json),
            Err(SourceError::Parse(_))
        ));
    }

    #[test]
    fn selects_store_and_reports_unknown() {
        let table = parse_prayers(PRAYERS_JSON, "muslimoon").expect("store");
        assert_eq!(table.store_id, "muslimoon");
        assert_eq!(table.maghrib.iqamah, "+10 mins");
        assert_eq!(table.jummah2.iqamah, "2:05 PM");
        match parse_prayers(PRAYERS_JSON, "other") {
            Err(SourceError::UnknownStore { wanted, available }) => {
                assert_eq!(wanted, "other");
                assert_eq!(available, vec!["muslimoon".to_owned()]);
            }
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn org_timezone_is_read_when_valid() {
        assert_eq!(
            parse_org_timezone(
                r#"{"display_name": "Abu Huraira Center", "timezone": "America/Toronto"}"#
            ),
            Some("America/Toronto".to_owned())
        );
        assert_eq!(parse_org_timezone(r#"{"timezone": "Mars/Olympus"}"#), None);
        assert_eq!(parse_org_timezone("[]"), None);
    }

    #[test]
    fn refresh_caches_and_falls_back_to_stale_cache() {
        let dir = temp_dir("service");
        let fetcher = FixtureFetcher::new([
            (PRAYER_TIMES_URL, PRAYER_TIMES_JSON),
            (PRAYERS_URL, PRAYERS_JSON),
        ]);
        let settings = Settings::default();
        let fresh = Service::new(fetcher, dir.clone())
            .refresh(&settings)
            .expect("fresh fetch");
        assert!(!fresh.stale);
        assert_eq!(fresh.prayer_times.times.dhuhr, t("12:15"));
        assert!(dir.join(PRAYER_TIMES_FILE).exists());
        assert!(dir.join(PRAYERS_FILE).exists());

        let cached = Service::new(FixtureFetcher::default(), dir.clone())
            .refresh(&settings)
            .expect("cache fallback");
        assert!(cached.stale);
        assert_eq!(cached.iqamah.store_id, "muslimoon");

        let loaded = load_cache(&dir).expect("cache");
        assert!(loaded.stale);
        assert_eq!(loaded.hijri.month_en, "Rajab");

        let empty = temp_dir("service-empty");
        let none = Service::new(FixtureFetcher::default(), empty).refresh(&settings);
        assert!(none.is_err());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn local_method_needs_no_prayer_times_fetch() {
        let dir = temp_dir("service-local");
        let settings = Settings {
            prayer_times: PrayerTimesConfig::Local {
                method: crate::config::CalculationMethod::Isna,
                madhab: crate::config::Madhab::Shafi,
            },
            ..Settings::default()
        };
        let fetcher = FixtureFetcher::new([(PRAYERS_URL, PRAYERS_JSON)]);
        let snapshot = Service::new(fetcher, dir.clone())
            .refresh(&settings)
            .expect("local refresh");
        assert!(!snapshot.stale);
        let times = snapshot.prayer_times.times;
        assert!(times.fajr < times.sunrise && times.sunrise < times.dhuhr);
        assert!(times.dhuhr < times.asr && times.asr < times.maghrib);
        assert!(!dir.join(PRAYER_TIMES_FILE).exists());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn custom_iqamah_url_is_used() {
        let dir = temp_dir("service-custom");
        let settings = Settings {
            iqamah: IqamahConfig::Custom {
                url: "https://example.org/iqamah".to_owned(),
            },
            ..Settings::default()
        };
        let fetcher = FixtureFetcher::new([
            (PRAYER_TIMES_URL, PRAYER_TIMES_JSON),
            ("https://example.org/iqamah", PRAYERS_JSON),
        ]);
        let snapshot = Service::new(fetcher, dir.clone())
            .refresh(&settings)
            .expect("custom iqamah");
        assert_eq!(snapshot.iqamah.fajr.iqamah, "6:45 AM");
        let _ = fs::remove_dir_all(&dir);
    }
}
