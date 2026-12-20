//! Screen drawing: the prayer board, Settings and About, on top of the
//! `glass-ui` liquid-glass renderer.

use chrono::{DateTime, Timelike, Utc};
use chrono_tz::Tz;
use glass_ui::geometry::Rect;
use glass_ui::render::{GlassVariant, PanelStyle, Renderer};
use glass_ui::text::TextStyle;
use glass_ui::theme::{
    Color, Theme, RADIUS_LG, RADIUS_MD, RADIUS_SM, TYPE_BODY, TYPE_CAPTION, TYPE_DISPLAY,
    TYPE_LABEL, TYPE_TITLE,
};
use glass_ui::widgets::{self, focus_ring, toast};
use glass_ui::Weight;
use prayer_core::config::{IqamahConfig, PrayerTimesConfig, Settings};
use prayer_core::model::{AthanIqamah, Prayer, TargetKind};
use prayer_core::time::{format_age, format_date, local_instant, TimeOfDay};

use crate::{App, Row, Screen, ROWS, TOAST_SECS};

const MARGIN: f32 = 72.0;
const WIDTH: f32 = 1920.0 - 2.0 * MARGIN;
const CARD_GAP: f32 = 24.0;

const TYPE_NAME: TextStyle = TextStyle::new(30.0, Weight::SemiBold);
const TYPE_TIME: TextStyle = TextStyle::new(30.0, Weight::Medium);
const TYPE_IQAMAH: TextStyle = TextStyle::new(42.0, Weight::SemiBold);
const TYPE_PRAYER_NAME: TextStyle = TextStyle::new(76.0, Weight::SemiBold);
const TYPE_COUNTDOWN: TextStyle = TextStyle::new(96.0, Weight::Bold);

/// Draws one frame of the current screen.
pub(crate) fn draw(r: &mut Renderer, app: &App, time_secs: f32, now: DateTime<Tz>) {
    r.begin_frame(time_secs);
    match app.screen {
        Screen::Home => draw_home(r, app, now, time_secs),
        Screen::Settings => draw_settings(r, app),
        Screen::About => draw_about(r),
    }
    draw_toast(r, app);
}

fn draw_toast(r: &mut Renderer, app: &App) {
    let Some((message, age)) = &app.toast else {
        return;
    };
    let opacity = if *age < 0.25 {
        *age / 0.25
    } else if *age > TOAST_SECS - 0.6 {
        ((TOAST_SECS - *age) / 0.6).clamp(0.0, 1.0)
    } else {
        1.0
    };
    let theme = *r.theme();
    toast(
        r,
        &theme,
        Rect::new(480.0, 992.0, 960.0, 56.0),
        message,
        opacity,
    );
}

fn draw_home(r: &mut Renderer, app: &App, now: DateTime<Tz>, time_secs: f32) {
    let theme = *r.theme();
    let use_24h = app.settings.use_24h;

    // Header: title + provider on the left, clock + date on the right.
    r.text(MARGIN, 38.0, "Prayer Times", &TYPE_TITLE, theme.text);
    r.text(
        MARGIN,
        96.0,
        &subtitle(&app.settings),
        &TYPE_CAPTION,
        theme.text_muted,
    );
    let right = Rect::new(MARGIN, 38.0, WIDTH, 40.0);
    r.text_right(right, &fmt_clock(now, use_24h), &TYPE_TITLE, theme.text);
    if let Some(schedule) = &app.schedule {
        let mut line = format_date(schedule.date);
        if let Some(hijri) = &schedule.hijri {
            line.push_str(&format!(
                "  ·  {} {} {} {}",
                hijri.day, hijri.month_en, hijri.year, hijri.designation
            ));
        }
        r.text_right(
            Rect::new(MARGIN, 96.0, WIDTH, 24.0),
            &line,
            &TYPE_CAPTION,
            theme.text_muted,
        );
    }

    let Some(schedule) = &app.schedule else {
        draw_loading(r, app, time_secs, &theme);
        return;
    };
    let next = app.next(now);

    // Next-prayer hero card.
    let hero = Rect::new(MARGIN, 158.0, WIDTH, 300.0);
    r.panel(
        hero,
        RADIUS_LG,
        PanelStyle {
            variant: GlassVariant::Deep,
            sheen: app.sheen.value(),
            spotlight: Some((0.78, 0.32)),
        },
    );
    let inner = hero.inset(52.0);
    if let Some(next) = &next {
        r.text(
            inner.x,
            inner.y + 2.0,
            "NEXT PRAYER",
            &TYPE_LABEL,
            theme.accent_light,
        );
        r.text(
            inner.x,
            inner.y + 32.0,
            next.prayer.name(),
            &TYPE_PRAYER_NAME,
            theme.text,
        );
        let entry = schedule.entry(next.prayer);
        let detail = match next.kind {
            TargetKind::Iqamah => {
                format!("Iqamah {}", fmt_time(entry.and_then(|e| e.iqamah), use_24h))
            }
            TargetKind::Athan => {
                format!("Adhan {}", fmt_time(entry.and_then(|e| e.athan), use_24h))
            }
        };
        let (_, name_h) = r.measure_text(next.prayer.name(), &TYPE_PRAYER_NAME);
        r.text(
            inner.x,
            inner.y + 40.0 + name_h,
            &detail,
            &TYPE_BODY,
            theme.text_muted,
        );

        let countdown = fmt_countdown(next.remaining);
        r.text_right(
            Rect::new(inner.x, inner.y + 10.0, inner.w, 118.0),
            &countdown,
            &TYPE_COUNTDOWN,
            theme.accent_light,
        );
        let caption = match next.kind {
            TargetKind::Iqamah => "until iqamah",
            TargetKind::Athan => "until adhan",
        };
        r.text_right(
            Rect::new(inner.x, inner.y + 132.0, inner.w, 30.0),
            caption,
            &TYPE_CAPTION,
            theme.text_muted,
        );

        if let Some(fraction) = progress_fraction(schedule, now, next.at) {
            let track = Rect::new(inner.x, hero.bottom() - 40.0, inner.w, 6.0);
            r.fill_rounded(track, 3.0, theme.text.with_alpha(0.10));
            if fraction > 0.005 {
                r.fill_rounded(
                    Rect::new(track.x, track.y, track.w * fraction, track.h),
                    3.0,
                    theme.accent,
                );
            }
        }
    } else {
        r.text_centered(
            Rect::new(hero.x, hero.y, hero.w, hero.h),
            "No upcoming prayer",
            &TYPE_BODY,
            theme.text_muted,
        );
    }

    // Six prayer cards: Fajr, Sunrise, Dhuhr, Asr, Maghrib, Isha.
    let count = schedule.entries.len() as f32;
    let card_w = (WIDTH - CARD_GAP * (count - 1.0)) / count;
    let card_y = 482.0;
    let card_h = 302.0;
    for (index, entry) in schedule.entries.iter().enumerate() {
        let rect = Rect::new(
            MARGIN + index as f32 * (card_w + CARD_GAP),
            card_y,
            card_w,
            card_h,
        );
        let highlight = next
            .as_ref()
            .is_some_and(|next| next.prayer == entry.prayer);
        r.panel(
            rect,
            RADIUS_MD,
            PanelStyle {
                variant: if highlight {
                    GlassVariant::Deep
                } else {
                    GlassVariant::Glass
                },
                sheen: 0.0,
                spotlight: if highlight { Some((0.5, 0.4)) } else { None },
            },
        );
        if highlight {
            r.stroke_rounded(
                rect.inflate(2.0),
                RADIUS_MD + 2.0,
                2.0,
                theme.accent.with_alpha(0.85),
            );
        }
        let name_color = if highlight {
            theme.accent_light
        } else {
            theme.text
        };
        r.text_centered(
            Rect::new(rect.x, rect.y + 18.0, rect.w, 46.0),
            entry.prayer.name(),
            &TYPE_NAME,
            name_color,
        );
        let athan_label = if entry.prayer == Prayer::Sunrise {
            "SHURUQ"
        } else {
            "ATHAN"
        };
        r.text_centered(
            Rect::new(rect.x, rect.y + 82.0, rect.w, 22.0),
            athan_label,
            &TYPE_CAPTION,
            theme.text_muted,
        );
        r.text_centered(
            Rect::new(rect.x, rect.y + 104.0, rect.w, 40.0),
            &fmt_time(entry.athan, use_24h),
            &TYPE_TIME,
            theme.text,
        );
        if let Some(iqamah) = entry.iqamah {
            r.text_centered(
                Rect::new(rect.x, rect.y + 168.0, rect.w, 22.0),
                "IQAMAH",
                &TYPE_CAPTION,
                theme.accent_light,
            );
            r.text_centered(
                Rect::new(rect.x, rect.y + 192.0, rect.w, 56.0),
                &iqamah.format(use_24h),
                &TYPE_IQAMAH,
                theme.accent_light,
            );
        }
    }

    // Jumu'ah strip.
    let jumuah = Rect::new(MARGIN, 808.0, WIDTH, 126.0);
    r.panel(
        jumuah,
        RADIUS_MD,
        PanelStyle {
            variant: GlassVariant::Glass,
            sheen: 0.0,
            spotlight: None,
        },
    );
    if schedule.is_friday() {
        r.stroke_rounded(
            jumuah.inflate(1.0),
            RADIUS_MD + 1.0,
            1.5,
            theme.accent.with_alpha(0.45),
        );
    }
    let jm = Rect::new(
        jumuah.x + 32.0,
        jumuah.y + 16.0,
        jumuah.w - 64.0,
        jumuah.h - 32.0,
    );
    r.text(jm.x, jm.y, "JUMU'AH", &TYPE_LABEL, theme.accent_light);
    let first = session_text(&schedule.jummah.first, use_24h);
    let second = session_text(&schedule.jummah.second, use_24h);
    r.text(
        jm.x,
        jm.y + 36.0,
        &format!("1st: {first}"),
        &TYPE_BODY,
        theme.text,
    );
    r.text(
        jm.x + 640.0,
        jm.y + 36.0,
        &format!("2nd: {second}"),
        &TYPE_BODY,
        theme.text,
    );
    if let Some(khateeb) = schedule.jummah.khateeb {
        r.text_right(
            Rect::new(jm.x, jm.y + 36.0, jm.w, 40.0),
            &format!("Khateeb {}", khateeb.format(use_24h)),
            &TYPE_BODY,
            theme.text_muted,
        );
    }

    // Footer: sources on the left, settings hint in the middle, freshness on the right.
    let footer_y = 948.0;
    r.text(
        MARGIN,
        footer_y,
        &source_line(&app.settings),
        &TYPE_CAPTION,
        theme.text_muted,
    );
    r.text_centered(
        Rect::new(MARGIN, footer_y, WIDTH, 24.0),
        "Press Up for Settings",
        &TYPE_CAPTION,
        theme.text_muted,
    );
    if let Some(snapshot) = &app.snapshot {
        let (status, color) = if app.updating {
            ("Updating…".to_owned(), theme.text_muted)
        } else if snapshot.stale {
            (
                format!("Cached · {}", format_age(snapshot.fetched_at, Utc::now())),
                theme.accent_light,
            )
        } else {
            (
                format!("Updated {}", format_age(snapshot.fetched_at, Utc::now())),
                theme.text_muted,
            )
        };
        r.text_right(
            Rect::new(MARGIN, footer_y, WIDTH, 24.0),
            &status,
            &TYPE_CAPTION,
            color,
        );
    }
}

fn draw_loading(r: &mut Renderer, app: &App, time_secs: f32, theme: &Theme) {
    let panel = Rect::new(420.0, 300.0, 1080.0, 440.0);
    r.panel(
        panel,
        RADIUS_LG,
        PanelStyle {
            variant: GlassVariant::Deep,
            sheen: 0.0,
            spotlight: Some((0.5, 0.3)),
        },
    );
    r.text_centered(
        Rect::new(panel.x, panel.y + 54.0, panel.w, 90.0),
        "Preparing prayer times",
        &TYPE_DISPLAY,
        theme.text,
    );
    let message = if let Some(error) = &app.load_error {
        format!("Could not load prayer times: {error}")
    } else if app.updating {
        "Fetching from the configured sources…".to_owned()
    } else {
        "No prayer times loaded yet.".to_owned()
    };
    r.text_centered(
        Rect::new(panel.x + 40.0, panel.y + 176.0, panel.w - 80.0, 70.0),
        &message,
        &TYPE_BODY,
        theme.text_muted,
    );
    let pulse = 0.65 + 0.35 * glass_ui::motion::pulse(time_secs, 0.5);
    r.text_centered(
        Rect::new(panel.x, panel.y + 330.0, panel.w, 34.0),
        "Press OK or Up to open Settings · Back to exit",
        &TYPE_CAPTION,
        theme.accent_light.with_alpha(pulse),
    );
}

fn draw_settings(r: &mut Renderer, app: &App) {
    let theme = *r.theme();
    widgets::header(
        r,
        &theme,
        MARGIN,
        38.0,
        "Settings",
        Some("Prayer times, iqamah sources and calculation"),
    );
    let y0 = 148.0;
    let row_h = 48.0;
    let step = 54.0;
    for (index, row) in ROWS.iter().enumerate() {
        let rect = Rect::new(MARGIN, y0 + index as f32 * step, WIDTH, row_h);
        let focused = index == app.list.index();
        if focused {
            r.panel(
                rect,
                RADIUS_SM,
                PanelStyle {
                    variant: GlassVariant::Glass,
                    sheen: app.sheen.value(),
                    spotlight: Some((0.5, 0.5)),
                },
            );
            focus_ring(r, &theme, rect, RADIUS_SM, 1.0);
        }
        let inner = Rect::new(rect.x + 24.0, rect.y, rect.w - 48.0, rect.h);
        let (value, muted) = app.row_value(*row);
        let label_color = if focused {
            theme.text
        } else {
            theme.text_muted
        };
        let value_color = if muted {
            theme.text_muted
        } else if focused {
            theme.accent_light
        } else {
            theme.text
        };
        text_left_v(r, inner, row.label(), &TYPE_BODY, label_color);
        r.text_right(inner, &value, &TYPE_BODY, value_color);
    }
    r.text_centered(
        Rect::new(MARGIN, 1024.0, WIDTH, 24.0),
        "Up/Down Move · Left/Right Change · OK Edit / Choose · Back Home",
        &TYPE_CAPTION,
        theme.text_muted,
    );
    if let Some((row, buffer, preedit)) = app.editor_view() {
        draw_editor(r, &theme, row, &buffer, &preedit);
    }
}

fn draw_editor(r: &mut Renderer, theme: &Theme, row: Row, buffer: &str, preedit: &str) {
    let rect = Rect::new(176.0, 700.0, 1568.0, 176.0);
    r.panel(
        rect,
        RADIUS_LG,
        PanelStyle {
            variant: GlassVariant::Deep,
            sheen: 0.0,
            spotlight: Some((0.5, 0.2)),
        },
    );
    let inner = rect.inset(28.0);
    r.text(
        inner.x,
        inner.y,
        &format!("EDIT · {}", row.label().to_uppercase()),
        &TYPE_CAPTION,
        theme.accent_light,
    );
    let field_rect = Rect::new(inner.x, inner.y + 42.0, inner.w, 46.0);
    r.fill_rounded(field_rect, 10.0, theme.text.with_alpha(0.07));
    let field_inner = Rect::new(
        field_rect.x + 16.0,
        field_rect.y,
        field_rect.w - 32.0,
        field_rect.h,
    );
    let shown = tail_fit(r, &format!("{buffer}|"), &TYPE_BODY, field_inner.w - 120.0);
    text_left_v(r, field_inner, &shown, &TYPE_BODY, theme.text);
    if !preedit.is_empty() {
        let (w, _) = r.measure_text(&shown, &TYPE_BODY);
        text_left_v(
            r,
            Rect::new(
                field_inner.x + w + 8.0,
                field_inner.y,
                (field_inner.w - w - 8.0).max(0.0),
                field_inner.h,
            ),
            preedit,
            &TYPE_BODY,
            theme.text_muted,
        );
    }
    r.text(
        inner.x,
        inner.y + 108.0,
        "Use the on-screen keyboard · Back saves · Edit settings.json offline",
        &TYPE_CAPTION,
        theme.text_muted,
    );
}

fn draw_about(r: &mut Renderer) {
    let theme = *r.theme();
    widgets::header(
        r,
        &theme,
        MARGIN,
        38.0,
        "About",
        Some(concat!(
            "Prayer Times ",
            env!("CARGO_PKG_VERSION"),
            " · native webOS TV app"
        )),
    );
    let panel = Rect::new(MARGIN, 160.0, WIDTH, 760.0);
    r.panel(
        panel,
        RADIUS_LG,
        PanelStyle {
            variant: GlassVariant::Deep,
            sheen: 0.0,
            spotlight: Some((0.25, 0.2)),
        },
    );
    let inner = panel.inset(48.0);
    let lines: [(&str, &str); 8] = [
        (
            "Prayer times",
            "abuhuraira.org/api/prayer-times-cached (Abu Huraira Center)",
        ),
        (
            "Iqamah",
            "abuhuraira.org/api/prayers-cached · store muslimoon",
        ),
        (
            "By default",
            "both are replaceable in Settings by custom URLs or local calculation",
        ),
        (
            "Platform",
            "webos-wayland — direct Wayland, EGL/GLES2, remote input and on-screen keyboard",
        ),
        (
            "Interface",
            "glass-ui — liquid-glass renderer, components and motion (pure Rust)",
        ),
        ("Fonts", "Poppins and Amiri — SIL Open Font License 1.1"),
        (
            "License",
            "MIT — data fetched at runtime from the sources above",
        ),
        (
            "Navigation",
            "Up/Down/Left/Right move and change · OK choose/edit · Back return",
        ),
    ];
    let mut y = inner.y + 8.0;
    for (label, text) in lines {
        r.text(inner.x, y + 4.0, label, &TYPE_LABEL, theme.accent_light);
        r.text(inner.x + 260.0, y, text, &TYPE_BODY, theme.text);
        y += 76.0;
    }
}

fn text_left_v(r: &mut Renderer, rect: Rect, text: &str, style: &TextStyle, color: Color) {
    let (_, h) = r.measure_text(text, style);
    r.text(rect.x, rect.y + (rect.h - h) * 0.5, text, style, color);
}

/// Keeps the tail of `text` that fits `max_w` (the editor scrolls left).
fn tail_fit(r: &Renderer, text: &str, style: &TextStyle, max_w: f32) -> String {
    if r.measure_text(text, style).0 <= max_w {
        return text.to_owned();
    }
    let chars: Vec<char> = text.chars().collect();
    for start in 1..chars.len() {
        let candidate: String = chars[start..].iter().collect();
        if r.measure_text(&candidate, style).0 <= max_w {
            return candidate;
        }
    }
    String::new()
}

fn fmt_time(time: Option<TimeOfDay>, use_24h: bool) -> String {
    time.map(|t| t.format(use_24h))
        .unwrap_or_else(|| "—".to_owned())
}

fn fmt_clock(now: DateTime<Tz>, use_24h: bool) -> String {
    if use_24h {
        format!("{:02}:{:02}", now.hour(), now.minute())
    } else {
        let hour = now.hour() % 12;
        let hour = if hour == 0 { 12 } else { hour };
        let suffix = if now.hour() < 12 { "AM" } else { "PM" };
        format!("{hour}:{:02} {suffix}", now.minute())
    }
}

fn fmt_countdown(remaining: chrono::TimeDelta) -> String {
    let seconds = remaining.num_seconds().max(0);
    format!(
        "{}:{:02}:{:02}",
        seconds / 3600,
        (seconds % 3600) / 60,
        seconds % 60
    )
}

fn session_text(session: &AthanIqamah, use_24h: bool) -> String {
    format!(
        "Adhan {}   Iqamah {}",
        fmt_time(session.athan, use_24h),
        fmt_time(session.iqamah, use_24h)
    )
}

/// Fraction of the interval between the previous prayer target and `next_at`.
fn progress_fraction(
    schedule: &prayer_core::DaySchedule,
    now: DateTime<Tz>,
    next_at: DateTime<Tz>,
) -> Option<f32> {
    let tz = next_at.timezone();
    let targets: Vec<DateTime<Tz>> = schedule
        .entries
        .iter()
        .filter(|entry| entry.prayer.is_daily())
        .filter_map(|entry| entry.iqamah.or(entry.athan))
        .filter_map(|time| local_instant(schedule.date, time, tz))
        .collect();
    let previous = targets.iter().copied().filter(|t| *t <= now).max()?;
    let span = (next_at - previous).num_milliseconds() as f32;
    if span <= 0.0 {
        return None;
    }
    let elapsed = (now - previous).num_milliseconds() as f32;
    Some((elapsed / span).clamp(0.0, 1.0))
}

fn subtitle(settings: &Settings) -> String {
    match (&settings.prayer_times, &settings.iqamah) {
        (PrayerTimesConfig::AbuHuraira, IqamahConfig::AbuHuraira) => {
            "Abu Huraira Center  ·  North York, Toronto".to_owned()
        }
        _ => "Configured sources  ·  press Up to change".to_owned(),
    }
}

fn source_line(settings: &Settings) -> String {
    let prayer = match &settings.prayer_times {
        PrayerTimesConfig::AbuHuraira => "Abu Huraira Center",
        PrayerTimesConfig::Custom { .. } => "custom URL",
        PrayerTimesConfig::Local { .. } => "local calculation",
    };
    let iqamah = match &settings.iqamah {
        IqamahConfig::AbuHuraira => "Abu Huraira Center",
        IqamahConfig::Custom { .. } => "custom URL",
    };
    format!(
        "Prayer times: {prayer}  ·  Iqamah: {iqamah}  ·  {}",
        settings.timezone
    )
}
