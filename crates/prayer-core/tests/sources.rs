//! Fixture-based tests of the public source and model API (no network).

use std::path::PathBuf;

use prayer_core::config::{IqamahConfig, Settings, PRAYERS_URL, PRAYER_TIMES_URL};
use prayer_core::source::{
    parse_org_timezone, parse_prayer_times, parse_prayers, FixtureFetcher, Service, SourceError,
};
use prayer_core::TimeOfDay;

const PRAYER_TIMES: &str = include_str!("fixtures/prayer-times-cached.json");
const PRAYERS: &str = include_str!("fixtures/prayers-cached.json");
const ORG: &str = include_str!("fixtures/org-settings.json");

fn tmp(name: &str) -> PathBuf {
    std::env::temp_dir().join(format!("prayer-core-it-{name}-{}", std::process::id()))
}

fn t(text: &str) -> TimeOfDay {
    TimeOfDay::parse_24h(text).expect("valid time")
}

#[test]
fn parses_prayer_times_fixture() {
    let parsed = parse_prayer_times(PRAYER_TIMES).expect("parse");
    assert_eq!(parsed.times.fajr, t("06:20"));
    assert_eq!(parsed.times.imsak, Some(t("06:10")));
    let hijri = parsed.hijri.expect("hijri present");
    assert_eq!(hijri.day, 11);
    assert_eq!(hijri.month_en, "Rajab");
    assert_eq!(hijri.designation, "AH");
}

#[test]
fn resolves_iqamah_fixture_against_calculated_times() {
    let table = parse_prayers(PRAYERS, "muslimoon").expect("store");
    let times = parse_prayer_times(PRAYER_TIMES).expect("times").times;
    let resolved = table.resolve_athans(&times);
    assert_eq!(resolved.maghrib.athan, Some(t("16:43")));
    assert_eq!(resolved.maghrib.iqamah, Some(t("16:53")));
    assert_eq!(resolved.fajr.iqamah, Some(t("06:45")));
    assert_eq!(resolved.isha.iqamah, Some(t("20:00")));
    assert_eq!(resolved.jummah2.iqamah, Some(t("14:05")));
    assert_eq!(resolved.khateeb, None);
}

#[test]
fn unknown_store_lists_available_ids() {
    match parse_prayers(PRAYERS, "nope") {
        Err(SourceError::UnknownStore { available, .. }) => {
            assert_eq!(available, vec!["muslimoon".to_owned()]);
        }
        other => panic!("unexpected {other:?}"),
    }
}

#[test]
fn org_settings_timezone_fixture() {
    assert_eq!(parse_org_timezone(ORG).as_deref(), Some("America/Toronto"));
}

#[test]
fn schedule_from_fixtures_has_jummah_and_entries() {
    let dir = tmp("schedule");
    let fetcher = FixtureFetcher::new([(PRAYER_TIMES_URL, PRAYER_TIMES), (PRAYERS_URL, PRAYERS)]);
    let snapshot = Service::new(fetcher, dir.clone())
        .refresh(&Settings::default())
        .expect("refresh");
    let schedule = snapshot.schedule(&Settings::default().adjustments);
    assert_eq!(schedule.entries.len(), 6);
    assert_eq!(schedule.jummah.first.iqamah, Some(t("13:00")));
    assert_eq!(
        schedule.hijri.as_ref().map(|hijri| hijri.month_en.as_str()),
        Some("Rajab")
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn refresh_writes_cache_then_serves_stale_on_failure() {
    let dir = tmp("refresh");
    let settings = Settings::default();
    let fetcher = FixtureFetcher::new([(PRAYER_TIMES_URL, PRAYER_TIMES), (PRAYERS_URL, PRAYERS)]);
    let fresh = Service::new(fetcher, dir.clone())
        .refresh(&settings)
        .expect("fresh");
    assert!(!fresh.stale);

    let offline = Service::new(FixtureFetcher::default(), dir.clone())
        .refresh(&settings)
        .expect("stale cache");
    assert!(offline.stale);
    assert_eq!(offline.prayer_times.times.isha, t("18:10"));

    let custom = Settings {
        iqamah: IqamahConfig::Custom {
            url: "https://example.org/iqamah".to_owned(),
        },
        ..Settings::default()
    };
    let still_offline = Service::new(FixtureFetcher::default(), dir.clone()).refresh(&custom);
    assert!(still_offline
        .map(|snapshot| snapshot.stale)
        .unwrap_or(false));
    let _ = std::fs::remove_dir_all(&dir);
}
