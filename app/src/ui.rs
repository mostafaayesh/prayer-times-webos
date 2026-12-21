//! Screen drawing: the prayer board, Settings and About, on top of the
//! `glass-ui` liquid-glass renderer.

use std::cell::RefCell;

use chrono::{DateTime, Timelike, Utc};
use chrono_tz::Tz;
use glass_ui::geometry::Rect;
use glass_ui::motion::{pulse, Glide};
use glass_ui::render::{GlassVariant, PanelStyle, Renderer, DESIGN_WIDTH};
use glass_ui::text::TextStyle;
use glass_ui::theme::{
    Color, Theme, RADIUS_LG, RADIUS_MD, RADIUS_SM, TYPE_BODY, TYPE_CAPTION, TYPE_DISPLAY,
    TYPE_EYEBROW, TYPE_LABEL, TYPE_TITLE,
};
use glass_ui::widgets::{self, key_hint, toast};
use glass_ui::Weight;
use prayer_core::config::{IqamahConfig, PrayerTimesConfig, Settings};
use prayer_core::model::{AthanIqamah, Prayer, TargetKind};
use prayer_core::time::{format_age, format_date, local_instant, TimeOfDay};

use crate::{App, Row, Screen, ROWS, TOAST_SECS};

const MARGIN: f32 = 72.0;
const WIDTH: f32 = 1920.0 - 2.0 * MARGIN;
const CARD_GAP: f32 = 24.0;

const LIST_TOP: f32 = 136.0;
const LIST_H: f32 = 852.0;
const ROW_TOP: f32 = 150.0;
const ROW_STEP: f32 = 52.0;
const ROW_H: f32 = 44.0;

const TYPE_NAME: TextStyle = TextStyle::new(34.0, Weight::SemiBold);
const TYPE_TIME: TextStyle = TextStyle::new(40.0, Weight::Medium).with_tabular_digits();
const TYPE_IQAMAH: TextStyle = TextStyle::new(46.0, Weight::SemiBold).with_tabular_digits();
const TYPE_PRAYER_NAME: TextStyle = TextStyle::new(84.0, Weight::SemiBold);
const TYPE_COUNTDOWN: TextStyle = TextStyle::new(112.0, Weight::SemiBold).with_tabular_digits();

thread_local! {
    /// Glide of the Settings focus pill, kept between frames.
    static FOCUS_PILL: RefCell<Option<Glide>> = const { RefCell::new(None) };
}

/// Draws one frame of the current screen.
pub(crate) fn draw(r: &mut Renderer, app: &App, time_secs: f32, now: DateTime<Tz>) {
    r.begin_frame(time_secs);
    match app.screen {
        Screen::Home => draw_home(r, app, now, time_secs),
        Screen::Settings => draw_settings(r, app, time_secs),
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

    // Header: brand mark and title on the left, clock and date on the right.
    brand_mark(r, &theme, MARGIN, 38.0);
    r.text_shine(
        MARGIN + 64.0,
        38.0,
        "Prayer Times",
        &TYPE_TITLE,
        theme.text,
        (glint_x(time_secs, 9.0, 0.0), 0.5),
    );
    r.text(
        MARGIN + 64.0,
        96.0,
        &subtitle(&app.settings),
        &TYPE_CAPTION,
        theme.text_muted,
    );
    r.text_right(
        Rect::new(MARGIN, 38.0, WIDTH, 40.0),
        &fmt_clock(now, use_24h),
        &TYPE_TITLE,
        theme.text,
    );
    if let Some(schedule) = &app.schedule {
        r.text_right(
            Rect::new(MARGIN, 96.0, WIDTH, 24.0),
            &format_date(schedule.date),
            &TYPE_CAPTION,
            theme.text_muted,
        );
        if let Some(hijri) = &schedule.hijri {
            let text = format!(
                "{} {} {} {}",
                hijri.day, hijri.month_en, hijri.year, hijri.designation
            );
            chip(r, &theme, MARGIN + WIDTH, 126.0, &text);
        }
    }

    let Some(schedule) = &app.schedule else {
        draw_loading(r, app, time_secs, &theme);
        return;
    };
    let next = app.next(now);

    // Next-prayer hero: eyebrow, huge name, gold countdown, glowing progress rail.
    let hero = Rect::new(MARGIN, 158.0, WIDTH, 300.0);
    r.panel(
        hero,
        RADIUS_LG,
        PanelStyle {
            variant: GlassVariant::Deep,
            sheen: app.sheen.value(),
            spotlight: Some((0.8, 0.25)),
        },
    );
    let inner = hero.inset(52.0);
    if let Some(next) = &next {
        let dot = Rect::new(inner.x, inner.y + 9.0, 10.0, 10.0);
        r.glow(dot.inflate(4.0), 7.0, theme.accent, 9.0);
        r.fill_rounded(dot, 5.0, theme.accent_light);
        r.text(
            inner.x + 22.0,
            inner.y + 4.0,
            "NEXT PRAYER",
            &TYPE_EYEBROW,
            theme.accent_light,
        );
        r.text_shine(
            inner.x,
            inner.y + 32.0,
            next.prayer.name(),
            &TYPE_PRAYER_NAME,
            theme.text,
            (glint_x(time_secs, 9.0, 3.0), 0.3),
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
        let (cw, ch) = r.measure_text(&countdown, &TYPE_COUNTDOWN);
        let cx = inner.right() - cw;
        let cy = inner.y + 10.0;
        let bloom = 0.05 + 0.02 * pulse(time_secs, 0.5);
        r.glow(
            Rect::new(cx - 24.0, cy + 10.0, cw + 48.0, ch - 20.0),
            40.0,
            theme.accent.with_alpha(bloom),
            36.0,
        );
        r.text_gradient(
            cx,
            cy,
            &countdown,
            &TYPE_COUNTDOWN,
            (theme.accent_light, theme.accent),
            (cy + ch * 0.15, cy + ch * 0.85),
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
                let fill = Rect::new(track.x, track.y, track.w * fraction, track.h);
                r.glow(fill.inflate(4.0), 5.0, theme.accent.with_alpha(0.25), 10.0);
                r.fill_rounded(fill, 3.0, theme.accent_light);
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

    // Six prayer tiles: Fajr, Sunrise, Dhuhr, Asr, Maghrib, Isha. The upcoming one
    // is a warm Focus glass that lifts above the row with a gold hairline rim.
    let count = schedule.entries.len() as f32;
    let card_w = (WIDTH - CARD_GAP * (count - 1.0)) / count;
    let card_y = 482.0;
    let card_h = 302.0;
    for (index, entry) in schedule.entries.iter().enumerate() {
        let highlight = next
            .as_ref()
            .is_some_and(|next| next.prayer == entry.prayer);
        let lift = if highlight { -6.0 } else { 0.0 };
        let rect = Rect::new(
            MARGIN + index as f32 * (card_w + CARD_GAP),
            card_y + lift,
            card_w,
            card_h,
        );
        if highlight {
            r.glow(
                rect.inflate(8.0),
                RADIUS_MD + 8.0,
                theme.accent.with_alpha(0.08),
                36.0,
            );
        }
        r.panel(
            rect,
            RADIUS_MD,
            PanelStyle {
                variant: if highlight {
                    GlassVariant::Focus
                } else {
                    GlassVariant::Glass
                },
                sheen: 0.0,
                spotlight: if highlight { Some((0.5, 0.3)) } else { None },
            },
        );
        let name_color = if highlight {
            theme.accent_light
        } else {
            theme.text
        };
        r.text_centered(
            Rect::new(rect.x, rect.y + 26.0, rect.w, 44.0),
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
            Rect::new(rect.x, rect.y + 92.0, rect.w, 22.0),
            athan_label,
            &TYPE_EYEBROW,
            theme.text_muted,
        );
        r.text_centered(
            Rect::new(rect.x, rect.y + 116.0, rect.w, 48.0),
            &fmt_time(entry.athan, use_24h),
            &TYPE_TIME,
            theme.text,
        );
        r.fill_rect(
            Rect::new(rect.x + 28.0, rect.y + 180.0, rect.w - 56.0, 1.0),
            theme.text.with_alpha(0.10),
        );
        if let Some(iqamah) = entry.iqamah {
            r.text_centered(
                Rect::new(rect.x, rect.y + 204.0, rect.w, 22.0),
                "IQAMAH",
                &TYPE_EYEBROW,
                theme.text_muted,
            );
            let value_color = if highlight {
                theme.accent_light
            } else {
                theme.text
            };
            r.text_centered(
                Rect::new(rect.x, rect.y + 228.0, rect.w, 56.0),
                &iqamah.format(use_24h),
                &TYPE_IQAMAH,
                value_color,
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
            theme.accent.with_alpha(0.4),
        );
    }
    let jm = Rect::new(
        jumuah.x + 32.0,
        jumuah.y + 22.0,
        jumuah.w - 64.0,
        jumuah.h - 40.0,
    );
    r.text(jm.x, jm.y, "JUMU'AH", &TYPE_EYEBROW, theme.accent_light);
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
    r.text_shine(
        panel.x + 92.0,
        panel.y + 54.0,
        "Preparing prayer times",
        &TYPE_DISPLAY,
        theme.text,
        (glint_x(time_secs, 9.0, 0.0), 0.4),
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
    let alpha = 0.65 + 0.35 * pulse(time_secs, 0.5);
    r.text_centered(
        Rect::new(panel.x, panel.y + 330.0, panel.w, 34.0),
        "Press OK or Up to open Settings · Back to exit",
        &TYPE_CAPTION,
        theme.accent_light.with_alpha(alpha),
    );
}

fn draw_settings(r: &mut Renderer, app: &App, time_secs: f32) {
    let theme = *r.theme();
    widgets::header(
        r,
        &theme,
        MARGIN,
        38.0,
        "Settings",
        Some("Prayer times, iqamah sources and calculation"),
    );
    r.panel(
        Rect::new(MARGIN, LIST_TOP, WIDTH, LIST_H),
        RADIUS_LG,
        PanelStyle {
            variant: GlassVariant::Deep,
            sheen: 0.0,
            spotlight: Some((0.5, 0.0)),
        },
    );

    // The focus pill glides between rows; the glide survives across frames.
    let target = row_y(app.list.index());
    let pill_y = FOCUS_PILL.with(|cell| {
        let mut slot = cell.borrow_mut();
        let glide = slot.get_or_insert(Glide::new(target));
        glide.retarget(target, time_secs);
        glide.value(time_secs)
    });
    let pill = Rect::new(MARGIN + 14.0, pill_y, WIDTH - 28.0, ROW_H);
    r.glow(
        pill.inflate(6.0),
        RADIUS_SM + 6.0,
        theme.accent.with_alpha(0.06),
        14.0,
    );
    r.panel(
        pill,
        RADIUS_SM,
        PanelStyle {
            variant: GlassVariant::Focus,
            sheen: app.sheen.value(),
            spotlight: Some((0.5, 0.5)),
        },
    );

    for (index, row) in ROWS.iter().enumerate() {
        let rect = Rect::new(MARGIN + 14.0, row_y(index), WIDTH - 28.0, ROW_H);
        let focused = index == app.list.index();
        let inner = Rect::new(rect.x + 28.0, rect.y, rect.w - 56.0, rect.h);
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

    let mut x = MARGIN;
    for (key, action) in [
        ("Up/Down", "Move"),
        ("Left/Right", "Change"),
        ("OK", "Choose"),
        ("Back", "Home"),
    ] {
        x += key_hint(r, &theme, x, 1010.0, key, action) + 14.0;
    }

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
        &TYPE_EYEBROW,
        theme.accent_light,
    );
    let field_rect = Rect::new(inner.x, inner.y + 42.0, inner.w, 46.0);
    r.panel(
        field_rect,
        RADIUS_SM,
        PanelStyle {
            variant: GlassVariant::Glass,
            sheen: 0.0,
            spotlight: None,
        },
    );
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
    let sections: [(&str, &[(&str, &str)]); 3] = [
        (
            "DATA",
            &[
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
            ],
        ),
        (
            "APP",
            &[
                (
                    "Platform",
                    "webos-wayland — direct Wayland, EGL/GLES2, remote input and on-screen keyboard",
                ),
                (
                    "Interface",
                    "glass-ui — liquid-glass renderer, blurred backdrop, components and motion",
                ),
                ("Fonts", "Barlow and Amiri — SIL Open Font License 1.1"),
                (
                    "License",
                    "MIT — data fetched at runtime from the sources above",
                ),
            ],
        ),
        (
            "CONTROLS",
            &[(
                "Navigation",
                "Up/Down/Left/Right move and change · OK choose/edit · Back return",
            )],
        ),
    ];
    let mut y = 150.0;
    for (title, lines) in sections {
        let height = 64.0 + lines.len() as f32 * 52.0 + 24.0;
        let panel = Rect::new(MARGIN, y, WIDTH, height);
        r.panel(
            panel,
            RADIUS_MD,
            PanelStyle {
                variant: GlassVariant::Glass,
                sheen: 0.0,
                spotlight: None,
            },
        );
        let inner = panel.inset(40.0);
        r.text(inner.x, inner.y, title, &TYPE_EYEBROW, theme.accent_light);
        let mut row_y = inner.y + 40.0;
        for (label, text) in lines {
            r.text(inner.x, row_y + 4.0, label, &TYPE_LABEL, theme.text_muted);
            r.text(inner.x + 260.0, row_y, text, &TYPE_BODY, theme.text);
            row_y += 52.0;
        }
        y += height + 22.0;
    }
}

/// Gold ring emblem in a glass tile, the app's brand mark.
fn brand_mark(r: &mut Renderer, theme: &Theme, x: f32, y: f32) {
    let rect = Rect::new(x, y, 46.0, 46.0);
    r.panel(
        rect,
        14.0,
        PanelStyle {
            variant: GlassVariant::Glass,
            sheen: 0.0,
            spotlight: None,
        },
    );
    let ring = rect.inset(11.0);
    r.stroke_rounded(ring, ring.w * 0.5, 2.5, theme.accent_light);
    r.fill_rounded(
        Rect::new(rect.x + 19.0, rect.y + 19.0, 8.0, 8.0),
        4.0,
        theme.accent_light,
    );
}

/// Small glass capsule with `text`, right-aligned to `right`.
fn chip(r: &mut Renderer, theme: &Theme, right: f32, y: f32, text: &str) {
    let (w, _) = r.measure_text(text, &TYPE_CAPTION);
    let rect = Rect::new(right - w - 32.0, y, w + 32.0, 28.0);
    r.panel(
        rect,
        14.0,
        PanelStyle {
            variant: GlassVariant::Glass,
            sheen: 0.0,
            spotlight: None,
        },
    );
    r.text_centered(rect, text, &TYPE_CAPTION, theme.text_muted);
}

/// Horizontal position of a glint that sweeps across the screen once per `period`
/// seconds and then rests, so headings shine in turn. Returns a far off-screen
/// position while resting, which draws no glint.
fn glint_x(time_secs: f32, period: f32, phase: f32) -> f32 {
    const SWEEP: f32 = 0.22;
    let p = ((time_secs + phase) % period) / period;
    if p > SWEEP {
        return -4000.0;
    }
    -300.0 + (p / SWEEP) * (DESIGN_WIDTH + 600.0)
}

fn row_y(index: usize) -> f32 {
    ROW_TOP + index as f32 * ROW_STEP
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
