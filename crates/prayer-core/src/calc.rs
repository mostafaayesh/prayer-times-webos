//! Local astronomical prayer-time calculation.
//!
//! Solar declination and equation of time come from a low-precision series (Meeus / NOAA
//! style, roughly 0.01° accuracy), which is far finer than the one-minute output. Times are
//! computed in UTC hours and converted to the requested timezone, so DST is handled by chrono.
//!
//! Conventions:
//! - Dhuhr is solar noon, with no extra minute.
//! - Sunrise and sunset use a -0.833° altitude (refraction plus solar radius).
//! - Asr uses the shadow factor from [`Madhab`]: 1 for Shafi'i, 2 for Hanafi.
//! - Fajr and Isha use the method's depression angles, or Umm al-Qura's fixed 90 minutes after
//!   Maghrib.
//! - Where the sun never reaches the required depression (high latitudes), Fajr and Isha use
//!   half of the night from sunrise and sunset respectively. This is an approximation; polar
//!   day or night yields degenerate values.
//! - Imsak is Fajr minus 10 minutes. Midnight and the thirds are measured across the night from
//!   sunset to next sunrise.

use chrono::{NaiveDate, NaiveTime, TimeDelta};
use chrono_tz::Tz;

use crate::config::{CalculationMethod, Madhab};
use crate::model::PrayerTimes;
use crate::time::{julian_day_number, TimeOfDay};

const SUNRISE_ALTITUDE: f64 = -0.833;
const IMSAK_MINUTES: i32 = 10;

/// Computes the day's prayer times at `latitude`/`longitude` (degrees, north and east positive)
/// as local clock times in `tz`.
pub fn calculate(
    date: NaiveDate,
    latitude: f64,
    longitude: f64,
    tz: Tz,
    method: CalculationMethod,
    madhab: Madhab,
) -> PrayerTimes {
    let (declination, equation_of_time) = sun_position(date);
    let noon = 12.0 - equation_of_time - longitude / 15.0;
    let half_day = hour_angle(SUNRISE_ALTITUDE, latitude, declination).unwrap_or(12.0);
    let sunrise = noon - half_day;
    let sunset = noon + half_day;
    let night_half = 12.0 - half_day;

    let asr_altitude = (1.0
        / (madhab.asr_shadow_factor()
            + (latitude - declination.to_degrees())
                .abs()
                .to_radians()
                .tan()))
    .atan()
    .to_degrees();
    let asr = noon + hour_angle(asr_altitude, latitude, declination).unwrap_or(0.0);

    let fajr = hour_angle(-method.fajr_angle(), latitude, declination)
        .map_or(sunrise - night_half, |angle| noon - angle);
    let isha = match method.isha_after_maghrib() {
        Some(minutes) => sunset + f64::from(minutes) / 60.0,
        None => hour_angle(-method.isha_angle(), latitude, declination)
            .map_or(sunset + night_half, |angle| noon + angle),
    };

    let to = |hours: f64| to_local(date, hours, tz);
    let fajr_time = to(fajr);
    PrayerTimes {
        fajr: fajr_time,
        sunrise: to(sunrise),
        dhuhr: to(noon),
        asr: to(asr),
        sunset: to(sunset),
        maghrib: to(sunset),
        isha: to(isha),
        imsak: Some(fajr_time.add_minutes(-IMSAK_MINUTES)),
        midnight: Some(to(sunset + night_half)),
        first_third: Some(to(sunset + 2.0 * night_half / 3.0)),
        last_third: Some(to(sunset + 4.0 * night_half / 3.0)),
    }
}

/// Solar declination (radians) and equation of time (hours) at 0h UT on `date`.
fn sun_position(date: NaiveDate) -> (f64, f64) {
    let days = julian_day_number(date) as f64 - 0.5 - 2_451_545.0;
    let mean_anomaly = (357.529 + 0.985_600_28 * days).rem_euclid(360.0);
    let mean_longitude = (280.459 + 0.985_647_36 * days).rem_euclid(360.0);
    let ecliptic_longitude = (mean_longitude
        + 1.915 * mean_anomaly.to_radians().sin()
        + 0.020 * (2.0 * mean_anomaly).to_radians().sin())
    .rem_euclid(360.0);
    let obliquity = (23.439 - 0.000_000_36 * days).to_radians();
    let longitude = ecliptic_longitude.to_radians();
    let right_ascension = (obliquity.cos() * longitude.sin())
        .atan2(longitude.cos())
        .to_degrees()
        .rem_euclid(360.0);
    let equation_of_time = mean_longitude / 15.0 - right_ascension / 15.0;
    let equation_of_time = (equation_of_time + 12.0).rem_euclid(24.0) - 12.0;
    let declination = (obliquity.sin() * longitude.sin()).asin();
    (declination, equation_of_time)
}

/// Half the day length in hours for a solar altitude, or `None` if the sun never reaches it.
fn hour_angle(altitude: f64, latitude: f64, declination: f64) -> Option<f64> {
    let lat = latitude.to_radians();
    let cos_h = (altitude.to_radians().sin() - lat.sin() * declination.sin())
        / (lat.cos() * declination.cos());
    (-1.0..=1.0)
        .contains(&cos_h)
        .then_some(cos_h.acos().to_degrees() / 15.0)
}

/// Converts UT hours after 0h UT on `date` to the local clock time in `tz`.
fn to_local(date: NaiveDate, hours_utc: f64, tz: Tz) -> TimeOfDay {
    let start = date.and_time(NaiveTime::MIN).and_utc();
    let seconds = (hours_utc * 3600.0).round() as i64;
    let instant = start + TimeDelta::try_seconds(seconds).unwrap_or_default();
    TimeOfDay::from_naive(instant.with_timezone(&tz).time())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn date(year: i32, month: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(year, month, day).expect("date")
    }

    fn minutes(time: TimeOfDay) -> i32 {
        i32::from(time.minutes())
    }

    fn hm(text: &str) -> i32 {
        minutes(TimeOfDay::parse_24h(text).expect("time"))
    }

    fn assert_near(actual: TimeOfDay, expected: &str, tolerance: i32, what: &str) {
        let diff = (minutes(actual) - hm(expected)).abs();
        assert!(
            diff <= tolerance,
            "{what}: got {actual:?} ({} min), expected {expected} ±{tolerance}",
            minutes(actual)
        );
    }

    #[test]
    fn toronto_matches_abuhuraira_reference_within_tolerance() {
        let tz: Tz = "America/Toronto".parse().expect("tz");
        let times = calculate(
            date(2026, 12, 20),
            43.7615,
            -79.4111,
            tz,
            CalculationMethod::Isna,
            Madhab::Shafi,
        );
        assert_near(times.fajr, "06:20", 3, "fajr");
        assert_near(times.sunrise, "07:47", 3, "sunrise");
        assert_near(times.dhuhr, "12:15", 3, "dhuhr");
        assert_near(times.asr, "14:26", 3, "asr");
        assert_near(times.maghrib, "16:43", 3, "maghrib");
        assert_near(times.sunset, "16:43", 3, "sunset");
        assert_near(times.isha, "18:10", 3, "isha");
        assert_near(times.midnight.expect("midnight"), "00:15", 5, "midnight");
    }

    #[test]
    fn hanafi_asr_is_later_than_shafi() {
        let tz: Tz = "America/Toronto".parse().expect("tz");
        let shafi = calculate(
            date(2026, 12, 20),
            43.7615,
            -79.4111,
            tz,
            CalculationMethod::Isna,
            Madhab::Shafi,
        );
        let hanafi = calculate(
            date(2026, 12, 20),
            43.7615,
            -79.4111,
            tz,
            CalculationMethod::Isna,
            Madhab::Hanafi,
        );
        assert!(hanafi.asr > shafi.asr);
        assert_eq!(hanafi.dhuhr, shafi.dhuhr);
    }

    #[test]
    fn umm_al_qura_isha_is_ninety_minutes_after_maghrib() {
        let tz: Tz = "America/Toronto".parse().expect("tz");
        let times = calculate(
            date(2026, 12, 20),
            43.7615,
            -79.4111,
            tz,
            CalculationMethod::UmmAlQura,
            Madhab::Shafi,
        );
        assert_eq!(minutes(times.isha) - minutes(times.maghrib), 90);
    }

    #[test]
    fn ordering_holds_for_mid_latitude_and_southern_hemisphere() {
        let tz: Tz = "Australia/Sydney".parse().expect("tz");
        let times = calculate(
            date(2026, 12, 20),
            -33.8688,
            151.2093,
            tz,
            CalculationMethod::MuslimWorldLeague,
            Madhab::Shafi,
        );
        let order = [
            times.fajr,
            times.sunrise,
            times.dhuhr,
            times.asr,
            times.maghrib,
            times.isha,
        ];
        assert!(
            order.windows(2).all(|pair| pair[0] < pair[1]),
            "order {order:?}"
        );
        assert_near(times.dhuhr, "12:53", 6, "sydney dhuhr");
    }

    #[test]
    fn high_latitude_london_summer_stays_finite_and_ordered() {
        let tz: Tz = "Europe/London".parse().expect("tz");
        let times = calculate(
            date(2026, 6, 21),
            51.5074,
            -0.1278,
            tz,
            CalculationMethod::MuslimWorldLeague,
            Madhab::Shafi,
        );
        assert!(times.fajr < times.sunrise);
        assert!(times.sunrise < times.dhuhr);
        assert!(times.dhuhr < times.asr);
        assert!(times.asr < times.maghrib);
        assert!(times.isha != times.maghrib);
    }

    #[test]
    fn night_thirds_follow_sunset_offsets() {
        let tz: Tz = "America/Toronto".parse().expect("tz");
        let times = calculate(
            date(2026, 12, 20),
            43.7615,
            -79.4111,
            tz,
            CalculationMethod::Isna,
            Madhab::Shafi,
        );
        let night = 1440 - (minutes(times.sunset) - minutes(times.sunrise));
        let first = times.first_third.expect("first third");
        let last = times.last_third.expect("last third");
        let after_sunset =
            |time: TimeOfDay| (minutes(time) - minutes(times.sunset)).rem_euclid(1440);
        assert!((after_sunset(first) - night / 3).abs() <= 1);
        assert!((after_sunset(last) - 2 * night / 3).abs() <= 1);
    }
}
