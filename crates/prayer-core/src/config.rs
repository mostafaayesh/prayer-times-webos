//! Settings: data sources, calculation parameters and persistence.
//!
//! Settings live in `settings.json`. Every field is optional in the file and falls back to its
//! default; `kind` selects the source variant:
//!
//! ```json
//! {
//!   "timezone": "America/Toronto",
//!   "prayer_times": { "kind": "local", "method": "isna", "madhab": "shafi" },
//!   "iqamah": { "kind": "custom", "url": "https://example.org/iqamah.json" },
//!   "store_id": "muslimoon",
//!   "adjustments": { "fajr": 0, "dhuhr": 0, "asr": 0, "maghrib": 2, "isha": 0 },
//!   "location": { "latitude": 43.7615, "longitude": -79.4111 },
//!   "use_24h": false
//! }
//! ```
//!
//! [`Settings::load`] returns the defaults when the file does not exist and an error for
//! malformed or invalid content. The app logs that error and keeps running on
//! [`Settings::default`].

use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::time::parse_timezone;

/// Abu Huraira Center calculated prayer times and Hijri date.
pub const PRAYER_TIMES_URL: &str = "https://abuhuraira.org/api/prayer-times-cached";
/// Abu Huraira Center iqamah table, one object per store.
pub const PRAYERS_URL: &str = "https://abuhuraira.org/api/prayers-cached";
/// Default masjid store id in the iqamah table.
pub const DEFAULT_STORE_ID: &str = "muslimoon";
/// Default display timezone (Abu Huraira Center, North York).
pub const DEFAULT_TIMEZONE: &str = "America/Toronto";
/// Name of the settings file inside the app directory.
pub const SETTINGS_FILE: &str = "settings.json";
/// Environment variable that overrides the settings file location.
pub const CONFIG_ENV: &str = "PRAYER_TIMES_CONFIG";

/// Astronomical calculation method: twilight angles and the Isha rule.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CalculationMethod {
    /// Muslim World League: Fajr 18°, Isha 17°.
    MuslimWorldLeague,
    /// Islamic Society of North America: Fajr 15°, Isha 15°.
    #[default]
    Isna,
    /// Egyptian General Authority of Survey: Fajr 19.5°, Isha 17.5°.
    Egyptian,
    /// Umm al-Qura: Fajr 18.5°, Isha 90 minutes after Maghrib.
    UmmAlQura,
    /// University of Islamic Sciences, Karachi: Fajr 18°, Isha 18°.
    Karachi,
}

impl CalculationMethod {
    /// Sun depression below the horizon, in degrees, that starts Fajr.
    pub fn fajr_angle(self) -> f64 {
        match self {
            Self::MuslimWorldLeague | Self::Karachi => 18.0,
            Self::Isna => 15.0,
            Self::Egyptian => 19.5,
            Self::UmmAlQura => 18.5,
        }
    }

    /// Sun depression below the horizon, in degrees, that ends Isha. Unused when
    /// [`CalculationMethod::isha_after_maghrib`] is set.
    pub fn isha_angle(self) -> f64 {
        match self {
            Self::MuslimWorldLeague => 17.0,
            Self::Isna => 15.0,
            Self::Egyptian => 17.5,
            Self::UmmAlQura => 18.5,
            Self::Karachi => 18.0,
        }
    }

    /// Fixed Isha offset after Maghrib in minutes, for methods that use one instead of an angle.
    pub fn isha_after_maghrib(self) -> Option<u16> {
        match self {
            Self::UmmAlQura => Some(90),
            _ => None,
        }
    }
}

/// Juristic school that sets the Asr shadow length.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Madhab {
    /// Shafi'i, Maliki and Hanbali: Asr begins when the shadow equals the object's height.
    #[default]
    Shafi,
    /// Hanafi: Asr begins when the shadow equals twice the object's height.
    Hanafi,
}

impl Madhab {
    /// Shadow length factor used by the Asr altitude formula.
    pub fn asr_shadow_factor(self) -> f64 {
        match self {
            Self::Shafi => 1.0,
            Self::Hanafi => 2.0,
        }
    }
}

/// Where prayer times come from.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum PrayerTimesConfig {
    /// abuhuraira.org `prayer-times-cached` (default).
    AbuHuraira,
    /// Any URL returning the same JSON shape as `prayer-times-cached`.
    Custom {
        /// Endpoint URL (http or https).
        url: String,
    },
    /// Local astronomical calculation at [`Settings::location`].
    Local {
        /// Twilight angles and Isha rule.
        #[serde(default)]
        method: CalculationMethod,
        /// Asr shadow rule.
        #[serde(default)]
        madhab: Madhab,
    },
}

/// Where iqamah times come from.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum IqamahConfig {
    /// abuhuraira.org `prayers-cached` (default).
    AbuHuraira,
    /// Any URL returning the same JSON shape as `prayers-cached`.
    Custom {
        /// Endpoint URL (http or https).
        url: String,
    },
}

/// Per-prayer minute adjustments applied to calculated times (positive = later).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PrayerAdjustments {
    /// Fajr adjustment in minutes.
    pub fajr: i32,
    /// Dhuhr adjustment in minutes.
    pub dhuhr: i32,
    /// Asr adjustment in minutes.
    pub asr: i32,
    /// Maghrib (and sunset) adjustment in minutes.
    pub maghrib: i32,
    /// Isha adjustment in minutes.
    pub isha: i32,
}

/// Geographic location used by local calculation.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Location {
    /// Latitude in degrees, north positive.
    pub latitude: f64,
    /// Longitude in degrees, east positive.
    pub longitude: f64,
}

impl Default for Location {
    fn default() -> Self {
        Self {
            latitude: 43.7615,
            longitude: -79.4111,
        }
    }
}

/// User settings persisted as JSON.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// IANA timezone used for display and calculation.
    pub timezone: String,
    /// Prayer-time source.
    pub prayer_times: PrayerTimesConfig,
    /// Iqamah source.
    pub iqamah: IqamahConfig,
    /// Store id selected in the iqamah table.
    pub store_id: String,
    /// Per-prayer adjustments.
    pub adjustments: PrayerAdjustments,
    /// Location for local calculation.
    pub location: Location,
    /// Whether times are shown in 24-hour format.
    pub use_24h: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            timezone: DEFAULT_TIMEZONE.to_owned(),
            prayer_times: PrayerTimesConfig::AbuHuraira,
            iqamah: IqamahConfig::AbuHuraira,
            store_id: DEFAULT_STORE_ID.to_owned(),
            adjustments: PrayerAdjustments::default(),
            location: Location::default(),
            use_24h: false,
        }
    }
}

/// Error loading, validating or saving settings.
#[derive(Debug)]
pub enum ConfigError {
    /// The file could not be read or written.
    Io(io::Error),
    /// The file is not valid settings JSON.
    Parse(serde_json::Error),
    /// The settings parsed but contain an invalid value.
    Invalid(String),
}

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(error) => write!(f, "settings I/O error: {error}"),
            Self::Parse(error) => write!(f, "settings JSON is invalid: {error}"),
            Self::Invalid(message) => write!(f, "invalid settings: {message}"),
        }
    }
}

impl std::error::Error for ConfigError {}

impl Settings {
    /// Loads settings from `path`.
    ///
    /// A missing file yields [`Settings::default`]. Malformed JSON or invalid values yield an
    /// error; callers should log it and continue with the default.
    pub fn load(path: &Path) -> Result<Self, ConfigError> {
        let text = match fs::read_to_string(path) {
            Ok(text) => text,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(error) => return Err(ConfigError::Io(error)),
        };
        let settings: Self = serde_json::from_str(&text).map_err(ConfigError::Parse)?;
        settings.validate()?;
        Ok(settings)
    }

    /// Writes settings to `path` as pretty JSON, creating parent directories and replacing the
    /// file atomically (temporary file then rename).
    pub fn save(&self, path: &Path) -> Result<(), ConfigError> {
        self.validate()?;
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir).map_err(ConfigError::Io)?;
        }
        let text = serde_json::to_string_pretty(self).map_err(ConfigError::Parse)?;
        write_atomic(path, text.as_bytes()).map_err(ConfigError::Io)
    }

    /// Checks timezone, URLs, store id, location and adjustment ranges.
    pub fn validate(&self) -> Result<(), ConfigError> {
        if parse_timezone(&self.timezone).is_none() {
            return Err(invalid(format!("unknown timezone `{}`", self.timezone)));
        }
        if let PrayerTimesConfig::Custom { url } = &self.prayer_times {
            check_url(url)?;
        }
        if let IqamahConfig::Custom { url } = &self.iqamah {
            check_url(url)?;
        }
        if self.store_id.trim().is_empty() {
            return Err(invalid("store_id must not be empty".to_owned()));
        }
        let location = self.location;
        if !(-90.0..=90.0).contains(&location.latitude)
            || !(-180.0..=180.0).contains(&location.longitude)
        {
            return Err(invalid("location is out of range".to_owned()));
        }
        let adjustments = self.adjustments;
        for minutes in [
            adjustments.fajr,
            adjustments.dhuhr,
            adjustments.asr,
            adjustments.maghrib,
            adjustments.isha,
        ] {
            if !(-180..=180).contains(&minutes) {
                return Err(invalid(format!(
                    "adjustment {minutes} is outside ±180 minutes"
                )));
            }
        }
        Ok(())
    }
}

/// Settings file location: `$PRAYER_TIMES_CONFIG` when set, otherwise `app_dir/settings.json`.
pub fn config_path(app_dir: &Path) -> PathBuf {
    std::env::var_os(CONFIG_ENV).map_or_else(|| app_dir.join(SETTINGS_FILE), PathBuf::from)
}

/// Directory for cached raw responses and the last snapshot: `app_dir/cache`.
pub fn cache_dir(app_dir: &Path) -> PathBuf {
    app_dir.join("cache")
}

/// Writes `bytes` to `path` through a temporary sibling file and a rename.
pub(crate) fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let tmp = path.with_extension("tmp");
    fs::write(&tmp, bytes)?;
    fs::rename(&tmp, path)
}

fn invalid(message: String) -> ConfigError {
    ConfigError::Invalid(message)
}

fn check_url(url: &str) -> Result<(), ConfigError> {
    if url.starts_with("https://") || url.starts_with("http://") {
        Ok(())
    } else {
        Err(invalid(format!("URL must be http or https: `{url}`")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::temp_dir;

    #[test]
    fn defaults_match_abuhuraira() {
        let settings = Settings::default();
        assert_eq!(settings.timezone, "America/Toronto");
        assert_eq!(settings.prayer_times, PrayerTimesConfig::AbuHuraira);
        assert_eq!(settings.iqamah, IqamahConfig::AbuHuraira);
        assert_eq!(settings.store_id, "muslimoon");
        assert_eq!(settings.adjustments, PrayerAdjustments::default());
        assert!(!settings.use_24h);
        assert!(settings.validate().is_ok());
    }

    #[test]
    fn method_angles_match_published_values() {
        assert_eq!(CalculationMethod::MuslimWorldLeague.fajr_angle(), 18.0);
        assert_eq!(CalculationMethod::MuslimWorldLeague.isha_angle(), 17.0);
        assert_eq!(CalculationMethod::Isna.fajr_angle(), 15.0);
        assert_eq!(CalculationMethod::Isna.isha_angle(), 15.0);
        assert_eq!(CalculationMethod::Egyptian.fajr_angle(), 19.5);
        assert_eq!(CalculationMethod::UmmAlQura.isha_after_maghrib(), Some(90));
        assert_eq!(CalculationMethod::Karachi.isha_angle(), 18.0);
        assert_eq!(Madhab::Hanafi.asr_shadow_factor(), 2.0);
    }

    #[test]
    fn partial_file_takes_defaults() {
        let dir = temp_dir("config-partial");
        fs::create_dir_all(&dir).expect("dir");
        let path = dir.join(SETTINGS_FILE);
        fs::write(
            &path,
            r#"{"use_24h": true, "prayer_times": {"kind": "local"}, "adjustments": {"isha": 3}}"#,
        )
        .expect("write");
        let settings = Settings::load(&path).expect("load");
        assert!(settings.use_24h);
        assert_eq!(
            settings.prayer_times,
            PrayerTimesConfig::Local {
                method: CalculationMethod::Isna,
                madhab: Madhab::Shafi
            }
        );
        assert_eq!(settings.adjustments.isha, 3);
        assert_eq!(settings.adjustments.fajr, 0);
        assert_eq!(settings.store_id, "muslimoon");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn missing_file_yields_defaults() {
        let dir = temp_dir("config-missing");
        let settings = Settings::load(&dir.join(SETTINGS_FILE)).expect("default");
        assert_eq!(settings, Settings::default());
    }

    #[test]
    fn malformed_file_is_an_error() {
        let dir = temp_dir("config-malformed");
        fs::create_dir_all(&dir).expect("dir");
        let path = dir.join(SETTINGS_FILE);
        fs::write(&path, "{ not json").expect("write");
        assert!(matches!(Settings::load(&path), Err(ConfigError::Parse(_))));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn invalid_values_are_rejected() {
        let bad_timezone = Settings {
            timezone: "Mars/Olympus".to_owned(),
            ..Settings::default()
        };
        assert!(matches!(
            bad_timezone.validate(),
            Err(ConfigError::Invalid(_))
        ));

        let bad_url = Settings {
            iqamah: IqamahConfig::Custom {
                url: "ftp://example.org/x".to_owned(),
            },
            ..Settings::default()
        };
        assert!(matches!(bad_url.validate(), Err(ConfigError::Invalid(_))));

        let blank_store = Settings {
            store_id: "  ".to_owned(),
            ..Settings::default()
        };
        assert!(matches!(
            blank_store.validate(),
            Err(ConfigError::Invalid(_))
        ));

        let mut big_adjustment = Settings::default();
        big_adjustment.adjustments.dhuhr = 500;
        assert!(matches!(
            big_adjustment.validate(),
            Err(ConfigError::Invalid(_))
        ));
    }

    #[test]
    fn save_then_load_round_trips() {
        let dir = temp_dir("config-roundtrip");
        let path = dir.join("nested").join(SETTINGS_FILE);
        let settings = Settings {
            prayer_times: PrayerTimesConfig::Custom {
                url: "https://example.org/times".to_owned(),
            },
            adjustments: PrayerAdjustments {
                maghrib: 2,
                ..PrayerAdjustments::default()
            },
            use_24h: true,
            ..Settings::default()
        };
        settings.save(&path).expect("save");
        let loaded = Settings::load(&path).expect("load");
        assert_eq!(loaded, settings);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn config_path_defaults_into_app_dir() {
        let dir = Path::new("app-dir");
        if std::env::var_os(CONFIG_ENV).is_none() {
            assert_eq!(config_path(dir), dir.join(SETTINGS_FILE));
        }
        assert_eq!(cache_dir(dir), dir.join("cache"));
    }
}
