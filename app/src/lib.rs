//! Prayer Times — native LG webOS TV app: today's prayer times and the masjid's
//! iqamah times, rendered with the liquid-glass `glass-ui` component library on
//! `webos-wayland` (direct Wayland + EGL/GLES2, no SDL).

mod compat;
mod ui;

use std::fs;
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;
use std::time::{Duration, Instant};

use chrono::{DateTime, Utc};
use chrono_tz::Tz;
use glass_ui::input::{FocusList, ListAction, NavKey};
use glass_ui::motion::Sheen;
use glass_ui::render::Renderer;
use prayer_core::config::{
    self, CalculationMethod, IqamahConfig, Madhab, PrayerTimesConfig, Settings, DEFAULT_TIMEZONE,
    PRAYERS_URL, PRAYER_TIMES_URL,
};
use prayer_core::model::{next_prayer, DaySchedule, NextPrayer};
use prayer_core::source::{load_cache, CurlFetcher, Service, Snapshot};
use prayer_core::time::{format_age, now_in, parse_timezone};
use webos_wayland::{
    Connection, GlContext, InputPanelState, KeyState, RemoteKey, TextEvent, TextInput, WindowEvent,
    WindowOptions,
};

/// The app id when `APPID` is not set (matches pkg/appinfo.json).
const DEFAULT_APP_ID: &str = "ca.ayesh.prayertimes";
/// Design surface size, the glass-ui coordinate space.
const SURFACE: (i32, i32) = (1920, 1080);
/// Refresh the sources every 15 minutes.
const REFRESH_SECS: u64 = 900;
/// Target frame interval for the animated background (20 fps); input marks dirty.
const FRAME: Duration = Duration::from_millis(50);
/// Toast lifetime in seconds.
const TOAST_SECS: f32 = 3.0;

/// Screens of the app.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Screen {
    /// Today's prayer board.
    Home,
    /// Sources, calculation and adjustments.
    Settings,
    /// Data sources and licenses.
    About,
}

/// The rows of the Settings screen, in order.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Row {
    PrayerSource,
    Method,
    Madhab,
    IqamahSource,
    PrayerUrl,
    IqamahUrl,
    StoreId,
    Timezone,
    Fajr,
    Dhuhr,
    Asr,
    Maghrib,
    Isha,
    TimeFormat,
    Refresh,
    About,
}

/// Every Settings row, top to bottom.
pub(crate) const ROWS: [Row; 16] = [
    Row::PrayerSource,
    Row::Method,
    Row::Madhab,
    Row::IqamahSource,
    Row::PrayerUrl,
    Row::IqamahUrl,
    Row::StoreId,
    Row::Timezone,
    Row::Fajr,
    Row::Dhuhr,
    Row::Asr,
    Row::Maghrib,
    Row::Isha,
    Row::TimeFormat,
    Row::Refresh,
    Row::About,
];

impl Row {
    /// Left-hand label.
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::PrayerSource => "Prayer times source",
            Self::Method => "Calculation method",
            Self::Madhab => "Madhab (Asr)",
            Self::IqamahSource => "Iqamah source",
            Self::PrayerUrl => "Prayer times URL",
            Self::IqamahUrl => "Iqamah URL",
            Self::StoreId => "Iqamah store id",
            Self::Timezone => "Timezone",
            Self::Fajr => "Fajr adjustment",
            Self::Dhuhr => "Dhuhr adjustment",
            Self::Asr => "Asr adjustment",
            Self::Maghrib => "Maghrib adjustment",
            Self::Isha => "Isha adjustment",
            Self::TimeFormat => "Time format",
            Self::Refresh => "Refresh now",
            Self::About => "About",
        }
    }

    /// Whether activating the row starts text editing.
    fn is_text(self) -> bool {
        matches!(
            self,
            Self::PrayerUrl | Self::IqamahUrl | Self::StoreId | Self::Timezone
        )
    }

    /// Whether changing/deactivating the row changes what the sources return.
    fn is_source(self) -> bool {
        matches!(
            self,
            Self::PrayerSource
                | Self::Method
                | Self::Madhab
                | Self::IqamahSource
                | Self::PrayerUrl
                | Self::IqamahUrl
                | Self::StoreId
                | Self::Timezone
        )
    }
}

/// In-progress text edit (on-screen keyboard plus hardware keys).
struct Editor {
    row: Row,
    buffer: String,
    preedit: String,
}

/// Application state shared by the input loop and the renderer.
pub struct App {
    pub(crate) settings: Settings,
    pub(crate) snapshot: Option<Snapshot>,
    pub(crate) schedule: Option<DaySchedule>,
    pub(crate) screen: Screen,
    pub(crate) list: FocusList,
    pub(crate) toast: Option<(String, f32)>,
    pub(crate) updating: bool,
    pub(crate) load_error: Option<String>,
    editor: Option<Editor>,
    text_input: Option<TextInput>,
    sheen: Sheen,
    config_path: PathBuf,
    cache_dir: PathBuf,
    tx: Sender<Result<Snapshot, String>>,
    rx: Receiver<Result<Snapshot, String>>,
    last_refresh: Instant,
}

impl App {
    /// Which prayer the countdown targets, given the local time.
    pub(crate) fn next(&self, now: DateTime<Tz>) -> Option<NextPrayer> {
        let schedule = self.schedule.as_ref()?;
        next_prayer(now, schedule, None)
    }

    /// The right-hand value of a Settings row and whether it reads as muted.
    pub(crate) fn row_value(&self, row: Row) -> (String, bool) {
        let s = &self.settings;
        match row {
            Row::PrayerSource => (
                match s.prayer_times {
                    PrayerTimesConfig::AbuHuraira => "Abu Huraira Center".to_owned(),
                    PrayerTimesConfig::Custom { .. } => "Custom URL".to_owned(),
                    PrayerTimesConfig::Local { .. } => "Local calculation".to_owned(),
                },
                false,
            ),
            Row::Method => {
                let method = match &s.prayer_times {
                    PrayerTimesConfig::Local { method, .. } => *method,
                    _ => CalculationMethod::default(),
                };
                (
                    method_name(method).to_owned(),
                    !matches!(s.prayer_times, PrayerTimesConfig::Local { .. }),
                )
            }
            Row::Madhab => {
                let madhab = match &s.prayer_times {
                    PrayerTimesConfig::Local { madhab, .. } => *madhab,
                    _ => Madhab::default(),
                };
                (
                    madhab_name(madhab).to_owned(),
                    !matches!(s.prayer_times, PrayerTimesConfig::Local { .. }),
                )
            }
            Row::IqamahSource => (
                match s.iqamah {
                    IqamahConfig::AbuHuraira => "Abu Huraira Center".to_owned(),
                    IqamahConfig::Custom { .. } => "Custom URL".to_owned(),
                },
                false,
            ),
            Row::PrayerUrl => match &s.prayer_times {
                PrayerTimesConfig::Custom { url } => (url.clone(), false),
                PrayerTimesConfig::AbuHuraira => (PRAYER_TIMES_URL.to_owned(), true),
                PrayerTimesConfig::Local { .. } => ("Calculated locally".to_owned(), true),
            },
            Row::IqamahUrl => match &s.iqamah {
                IqamahConfig::Custom { url } => (url.clone(), false),
                IqamahConfig::AbuHuraira => (PRAYERS_URL.to_owned(), true),
            },
            Row::StoreId => (s.store_id.clone(), false),
            Row::Timezone => (s.timezone.clone(), false),
            Row::Fajr => (adjustment(s.adjustments.fajr), false),
            Row::Dhuhr => (adjustment(s.adjustments.dhuhr), false),
            Row::Asr => (adjustment(s.adjustments.asr), false),
            Row::Maghrib => (adjustment(s.adjustments.maghrib), false),
            Row::Isha => (adjustment(s.adjustments.isha), false),
            Row::TimeFormat => (
                if s.use_24h { "24-hour" } else { "12-hour" }.to_owned(),
                false,
            ),
            Row::Refresh => {
                if self.updating {
                    ("Updating…".to_owned(), true)
                } else if let Some(snapshot) = &self.snapshot {
                    (
                        format!("Updated {}", format_age(snapshot.fetched_at, Utc::now())),
                        true,
                    )
                } else {
                    ("Not loaded".to_owned(), true)
                }
            }
            Row::About => ("Data sources & licenses".to_owned(), true),
        }
    }

    /// The text an editor starts from.
    fn edit_start(&self, row: Row) -> String {
        match row {
            Row::PrayerUrl => match &self.settings.prayer_times {
                PrayerTimesConfig::Custom { url } => url.clone(),
                _ => PRAYER_TIMES_URL.to_owned(),
            },
            Row::IqamahUrl => match &self.settings.iqamah {
                IqamahConfig::Custom { url } => url.clone(),
                _ => PRAYERS_URL.to_owned(),
            },
            Row::StoreId => self.settings.store_id.clone(),
            Row::Timezone => self.settings.timezone.clone(),
            _ => String::new(),
        }
    }

    /// Rebuilds the display schedule from the current snapshot and settings.
    fn rebuild_schedule(&mut self) {
        self.schedule = self
            .snapshot
            .as_ref()
            .map(|snapshot| snapshot.schedule(&self.settings.adjustments));
    }

    fn notify(&mut self, message: impl Into<String>) {
        self.toast = Some((message.into(), 0.0));
    }

    fn save_settings(&mut self) {
        if let Err(error) = self.settings.save(&self.config_path) {
            self.notify(format!("Could not save settings: {error}"));
        }
    }

    fn request_refresh(&mut self) {
        if self.updating {
            return;
        }
        self.updating = true;
        let settings = self.settings.clone();
        let cache_dir = self.cache_dir.clone();
        let tx = self.tx.clone();
        thread::spawn(move || {
            let service = Service::new(CurlFetcher, cache_dir);
            let result = service
                .refresh(&settings)
                .map_err(|error| error.to_string());
            let _ = tx.send(result);
        });
    }

    /// Applies a new snapshot and reschedules the periodic refresh.
    fn apply_snapshot(&mut self, snapshot: Snapshot) {
        let stale = snapshot.stale;
        self.snapshot = Some(snapshot);
        self.load_error = None;
        self.updating = false;
        self.last_refresh = Instant::now();
        self.rebuild_schedule();
        self.notify(if stale {
            "Offline — showing cached times"
        } else {
            "Prayer times updated"
        });
    }

    /// Drains background refresh results; returns true when the display changed.
    fn poll_refresh(&mut self) -> bool {
        let mut changed = false;
        while let Ok(result) = self.rx.try_recv() {
            changed = true;
            match result {
                Ok(snapshot) => self.apply_snapshot(snapshot),
                Err(error) => {
                    self.updating = false;
                    self.last_refresh = Instant::now();
                    self.notify(format!("Refresh failed: {error}"));
                    if self.snapshot.is_none() {
                        self.load_error = Some(error);
                    }
                }
            }
        }
        changed
    }

    /// Cycles the value of a settings row by `delta` (-1 or +1).
    fn cycle_row(&mut self, row: Row, delta: i32) {
        let s = &mut self.settings;
        match row {
            Row::PrayerSource => {
                let order = [0, 1, 2];
                let current = match s.prayer_times {
                    PrayerTimesConfig::AbuHuraira => 0,
                    PrayerTimesConfig::Custom { .. } => 1,
                    PrayerTimesConfig::Local { .. } => 2,
                };
                let next = step(&order, current, delta);
                s.prayer_times = match next {
                    0 => PrayerTimesConfig::AbuHuraira,
                    1 => PrayerTimesConfig::Custom {
                        url: PRAYER_TIMES_URL.to_owned(),
                    },
                    _ => PrayerTimesConfig::Local {
                        method: CalculationMethod::default(),
                        madhab: Madhab::default(),
                    },
                };
            }
            Row::Method => {
                let current = match &s.prayer_times {
                    PrayerTimesConfig::Local { method, .. } => *method,
                    _ => CalculationMethod::default(),
                };
                let order = [
                    CalculationMethod::MuslimWorldLeague,
                    CalculationMethod::Isna,
                    CalculationMethod::Egyptian,
                    CalculationMethod::UmmAlQura,
                    CalculationMethod::Karachi,
                ];
                let next = step_enum(&order, current, delta);
                match &mut s.prayer_times {
                    PrayerTimesConfig::Local { method, .. } => *method = next,
                    _ => {
                        s.prayer_times = PrayerTimesConfig::Local {
                            method: next,
                            madhab: Madhab::default(),
                        }
                    }
                }
            }
            Row::Madhab => {
                let current = match &s.prayer_times {
                    PrayerTimesConfig::Local { madhab, .. } => *madhab,
                    _ => Madhab::default(),
                };
                let next = match current {
                    Madhab::Shafi => Madhab::Hanafi,
                    Madhab::Hanafi => Madhab::Shafi,
                };
                match &mut s.prayer_times {
                    PrayerTimesConfig::Local { madhab, .. } => *madhab = next,
                    _ => {
                        s.prayer_times = PrayerTimesConfig::Local {
                            method: CalculationMethod::default(),
                            madhab: next,
                        }
                    }
                }
            }
            Row::IqamahSource => {
                let order = [0, 1];
                let current = match s.iqamah {
                    IqamahConfig::AbuHuraira => 0,
                    IqamahConfig::Custom { .. } => 1,
                };
                let next = step(&order, current, delta);
                s.iqamah = match next {
                    0 => IqamahConfig::AbuHuraira,
                    _ => IqamahConfig::Custom {
                        url: PRAYERS_URL.to_owned(),
                    },
                };
            }
            Row::Fajr => s.adjustments.fajr = clamp_adjustment(s.adjustments.fajr, delta),
            Row::Dhuhr => s.adjustments.dhuhr = clamp_adjustment(s.adjustments.dhuhr, delta),
            Row::Asr => s.adjustments.asr = clamp_adjustment(s.adjustments.asr, delta),
            Row::Maghrib => s.adjustments.maghrib = clamp_adjustment(s.adjustments.maghrib, delta),
            Row::Isha => s.adjustments.isha = clamp_adjustment(s.adjustments.isha, delta),
            Row::TimeFormat => s.use_24h = !s.use_24h,
            _ => {}
        }
    }

    /// Saves the settings after a change and refreshes when the data sources changed.
    fn commit_row_change(&mut self, row: Row) {
        self.save_settings();
        self.rebuild_schedule();
        if row.is_source() {
            self.request_refresh();
        }
    }

    fn start_editor(&mut self, row: Row) {
        let buffer = self.edit_start(row);
        self.editor = Some(Editor {
            row,
            buffer: buffer.clone(),
            preedit: String::new(),
        });
        if let Some(text_input) = &self.text_input {
            let cursor = buffer.len() as u32;
            let _ = text_input.show();
            let _ = text_input.set_surrounding_text(&buffer, cursor, cursor);
        }
    }

    fn finish_editor(&mut self, commit: bool) {
        let Some(editor) = self.editor.take() else {
            return;
        };
        if let Some(text_input) = &self.text_input {
            let _ = text_input.hide();
        }
        if !commit {
            return;
        }
        let value = editor.buffer.trim().to_owned();
        if value.is_empty() {
            self.notify("Not changed: empty value");
            return;
        }
        match editor.row {
            Row::PrayerUrl => {
                if !is_url(&value) {
                    self.notify("URL must start with http:// or https://");
                    return;
                }
                self.settings.prayer_times = PrayerTimesConfig::Custom { url: value };
            }
            Row::IqamahUrl => {
                if !is_url(&value) {
                    self.notify("URL must start with http:// or https://");
                    return;
                }
                self.settings.iqamah = IqamahConfig::Custom { url: value };
            }
            Row::StoreId => self.settings.store_id = value,
            Row::Timezone => {
                if parse_timezone(&value).is_none() {
                    self.notify(format!("Unknown timezone: {value}"));
                    return;
                }
                self.settings.timezone = value;
            }
            _ => return,
        }
        self.save_settings();
        self.rebuild_schedule();
        self.request_refresh();
        self.notify("Saved — refreshing");
    }

    /// The launcher tags the Back button with LG's access-policy evdev code
    /// instead of `KEY_BACK` once `_WEBOS_ACCESS_POLICY_KEYS_BACK` is claimed
    /// (412 = 0x19C).
    fn normalize_key(key: RemoteKey) -> RemoteKey {
        match key {
            RemoteKey::Unknown(412) => RemoteKey::Back,
            other => other,
        }
    }

    /// Routes a remote key press. Returns true when the app should exit.
    fn handle_key(&mut self, key: RemoteKey) -> bool {
        let key = Self::normalize_key(key);
        if self.editor.is_some() {
            match key {
                RemoteKey::Back => self.finish_editor(true),
                RemoteKey::Backspace => {
                    if let Some(editor) = &mut self.editor {
                        editor.buffer.pop();
                    }
                }
                RemoteKey::Digit(digit) => {
                    if let Some(editor) = &mut self.editor {
                        editor.buffer.push(char::from(b'0' + digit.min(9)));
                    }
                }
                _ => {}
            }
            return false;
        }
        let nav = NavKey::from_remote(key);
        match self.screen {
            Screen::Home => match nav {
                NavKey::Up | NavKey::Ok => self.screen = Screen::Settings,
                NavKey::Back => return true,
                _ => {}
            },
            Screen::Settings => self.handle_settings_key(nav),
            Screen::About => match nav {
                NavKey::Back | NavKey::Ok => self.screen = Screen::Settings,
                _ => {}
            },
        }
        false
    }

    fn handle_settings_key(&mut self, nav: NavKey) {
        if self.editor.is_some() {
            return;
        }
        let current = ROWS[self.list.index()];
        match nav {
            NavKey::Up | NavKey::Down => {
                if let ListAction::Moved = self.list.handle(nav) {
                    self.sheen.trigger();
                }
            }
            NavKey::Left | NavKey::Right => {
                if !current.is_text() && !matches!(current, Row::Refresh | Row::About) {
                    let delta = if nav == NavKey::Right { 1 } else { -1 };
                    self.cycle_row(current, delta);
                    self.commit_row_change(current);
                }
            }
            NavKey::Ok => match current {
                Row::About => self.screen = Screen::About,
                Row::Refresh => self.request_refresh(),
                row if row.is_text() => self.start_editor(row),
                row if matches!(row, Row::PrayerSource | Row::IqamahSource) => {
                    self.cycle_row(row, 1);
                    self.commit_row_change(row);
                }
                _ => {}
            },
            NavKey::Back => self.screen = Screen::Home,
            NavKey::Other => {}
        }
    }

    /// Feeds text_model events (OSK commit/preedit/panel state) into the editor.
    fn handle_text_events(&mut self, connection: &mut Connection) {
        let events = connection.take_text_events();
        if events.is_empty() {
            return;
        }
        if self.editor.is_none() {
            return;
        }
        for event in events {
            match event {
                TextEvent::Commit(text) => {
                    if let Some(editor) = &mut self.editor {
                        editor.buffer.push_str(&text);
                        editor.preedit.clear();
                    }
                }
                TextEvent::Preedit(text) => {
                    if let Some(editor) = &mut self.editor {
                        editor.preedit = text;
                    }
                }
                TextEvent::InputPanel(InputPanelState::Hidden) => {
                    self.finish_editor(true);
                }
                _ => {}
            }
        }
    }

    /// Current editor overlay content, when editing.
    pub(crate) fn editor_view(&self) -> Option<(Row, String, String)> {
        self.editor
            .as_ref()
            .map(|editor| (editor.row, editor.buffer.clone(), editor.preedit.clone()))
    }
}

fn step(order: &[i32], current: i32, delta: i32) -> i32 {
    let index = order.iter().position(|&v| v == current).unwrap_or(0) as i32;
    let next = (index + delta).rem_euclid(order.len() as i32) as usize;
    order[next]
}

fn step_enum<T: Copy + PartialEq>(order: &[T], current: T, delta: i32) -> T {
    let index = order.iter().position(|&v| v == current).unwrap_or(0) as i32;
    let next = (index + delta).rem_euclid(order.len() as i32) as usize;
    order[next]
}

fn clamp_adjustment(current: i32, delta: i32) -> i32 {
    (current + delta).clamp(-60, 60)
}

fn adjustment(minutes: i32) -> String {
    format!("{minutes:+} min")
}

fn is_url(value: &str) -> bool {
    (value.starts_with("https://") && value.len() > 8)
        || (value.starts_with("http://") && value.len() > 7)
}

fn method_name(method: CalculationMethod) -> &'static str {
    match method {
        CalculationMethod::MuslimWorldLeague => "Muslim World League",
        CalculationMethod::Isna => "ISNA",
        CalculationMethod::Egyptian => "Egyptian Authority",
        CalculationMethod::UmmAlQura => "Umm al-Qura",
        CalculationMethod::Karachi => "Karachi",
    }
}

fn madhab_name(madhab: Madhab) -> &'static str {
    match madhab {
        Madhab::Shafi => "Shafi",
        Madhab::Hanafi => "Hanafi",
    }
}

/// Appends one diagnostic line to `$PRAYER_TIMES_TRACE` (default `/tmp/prayer-times.log`).
fn trace(message: &str) {
    use std::io::Write;
    let path =
        std::env::var("PRAYER_TIMES_TRACE").unwrap_or_else(|_| "/tmp/prayer-times.log".to_owned());
    if let Ok(mut file) = fs::OpenOptions::new().create(true).append(true).open(path) {
        let _ = writeln!(file, "{message}");
    }
}

/// The launcher may omit the Wayland environment; default to the TV's compositor socket.
fn prepare_env() {
    let runtime_ok = std::env::var_os("XDG_RUNTIME_DIR")
        .filter(|value| !value.is_empty())
        .is_some_and(|value| std::path::Path::new(&value).is_dir());
    if !runtime_ok && std::path::Path::new("/tmp/xdg").is_dir() {
        std::env::set_var("XDG_RUNTIME_DIR", "/tmp/xdg");
    }
    if std::env::var_os("WAYLAND_DISPLAY").is_none_or(|value| value.is_empty()) {
        std::env::set_var("WAYLAND_DISPLAY", "wayland-0");
    }
}

fn probe_writable(path: &std::path::Path) -> bool {
    if fs::create_dir_all(path).is_err() {
        return false;
    }
    let probe = path.join(".prayer-times-write-test");
    match fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .open(&probe)
    {
        Ok(_) => {
            let _ = fs::remove_file(&probe);
            true
        }
        Err(_) => false,
    }
}

/// The writable directory for settings and cache: `$PRAYER_TIMES_HOME`, else the
/// directory of the executable when writable, else the TV's world-writable
/// `/media/developer` area (the installed app directory is root-owned 0755 and
/// rejects writes with EACCES), else `/tmp`.
fn app_home() -> PathBuf {
    if let Some(home) = std::env::var_os("PRAYER_TIMES_HOME") {
        return PathBuf::from(home);
    }
    let exe_home = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(PathBuf::from))
        .unwrap_or_else(|| PathBuf::from("."));
    if probe_writable(&exe_home) {
        return exe_home;
    }
    const TV_HOME: &str = "/media/developer/ca.ayesh.prayertimes";
    let tv_home = PathBuf::from(TV_HOME);
    if probe_writable(&tv_home) {
        return tv_home;
    }
    PathBuf::from("/tmp/prayer-times-webos")
}

fn load_settings(path: &std::path::Path) -> Settings {
    match Settings::load(path) {
        Ok(settings) => settings,
        Err(error) => {
            eprintln!("prayer-times: {error}; using defaults");
            Settings::default()
        }
    }
}

/// Builds displayable state from a settings file and a snapshot (offscreen preview tool).
pub fn preview_app(settings: Settings, snapshot: Snapshot, screen: Screen, focus: usize) -> App {
    let schedule = snapshot.schedule(&settings.adjustments);
    let (tx, rx) = mpsc::channel();
    let mut list = FocusList::vertical(ROWS.len());
    list.set_index(focus.min(ROWS.len() - 1));
    App {
        snapshot: Some(snapshot),
        schedule: Some(schedule),
        settings,
        screen,
        list,
        toast: None,
        updating: false,
        load_error: None,
        editor: None,
        text_input: None,
        sheen: Sheen::default(),
        config_path: PathBuf::new(),
        cache_dir: PathBuf::new(),
        tx,
        rx,
        last_refresh: Instant::now(),
    }
}

/// Draws one preview frame (the offscreen tool calls `finish_frame` inside).
pub fn draw_preview(renderer: &mut Renderer, app: &App, time_secs: f32, now: DateTime<Tz>) {
    ui::draw(renderer, app, time_secs, now);
    renderer.finish_frame();
}

/// Runs the app on the television until it closes.
pub fn run() -> Result<(), String> {
    prepare_env();
    let home = app_home();
    let config_path = config::config_path(&home);
    let cache_dir = config::cache_dir(&home);
    let _ = fs::create_dir_all(&home);
    let _ = fs::create_dir_all(&cache_dir);
    trace(&format!(
        "home={} settings={} cache={}",
        home.display(),
        config_path.display(),
        cache_dir.display()
    ));
    let settings = load_settings(&config_path);
    let snapshot = load_cache(&cache_dir).ok();

    let app_id = std::env::var("APPID")
        .ok()
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| DEFAULT_APP_ID.to_owned());
    let mut connection = Connection::connect().map_err(|error| format!("connect: {error}"))?;
    connection
        .roundtrip()
        .map_err(|error| format!("roundtrip: {error}"))?;
    let window = connection
        .create_window(
            WindowOptions::new(app_id)
                .title("Prayer Times")
                .fullscreen(true)
                // Without this the compositor consumes Back itself and minimizes/exits the app
                // instead of delivering KEY_BACK to us (SDL-webOS sets the same property).
                .property("_WEBOS_ACCESS_POLICY_KEYS_BACK", "true"),
        )
        .map_err(|error| format!("create window: {error}"))?;
    connection
        .roundtrip()
        .map_err(|error| format!("window roundtrip: {error}"))?;
    let (width, height) = connection
        .outputs()
        .iter()
        .find_map(|output| output.current_mode())
        .map(|mode| (mode.width, mode.height))
        .unwrap_or(SURFACE);
    let gl = GlContext::new(&connection, &window, width, height)
        .map_err(|error| format!("EGL/GLES: {error}"))?;
    let _ = gl.set_swap_interval(1);
    let mut renderer =
        Renderer::new(&gl, SURFACE.0, SURFACE.1).map_err(|error| format!("renderer: {error}"))?;

    let text_input = connection.create_text_input(&window).ok();
    let (tx, rx) = mpsc::channel();
    let mut app = App {
        snapshot,
        schedule: None,
        settings,
        screen: Screen::Home,
        list: FocusList::vertical(ROWS.len()),
        toast: None,
        updating: false,
        load_error: None,
        editor: None,
        text_input,
        sheen: Sheen::default(),
        config_path,
        cache_dir,
        tx,
        rx,
        last_refresh: Instant::now(),
    };
    app.rebuild_schedule();
    app.request_refresh();

    let start = Instant::now();
    let mut last_draw = Instant::now() - FRAME;
    let mut last_tick = Instant::now();

    loop {
        let mut dirty = false;
        let mut quit = false;
        while let Some(event) = connection
            .poll_event()
            .map_err(|error| format!("poll events: {error}"))?
        {
            trace(&format!("window event {event:?}"));
            match event {
                WindowEvent::Close => quit = true,
                WindowEvent::StateChanged(state) => eprintln!("window state: {state}"),
                WindowEvent::StateAboutToChange(state) => {
                    eprintln!("window state about to change: {state}");
                }
                WindowEvent::PositionChanged { x, y } => eprintln!("window position: {x},{y}"),
                WindowEvent::Exposed(rects) => eprintln!("exposed: {rects:?}"),
            }
        }
        if quit {
            trace("quit: window close event");
            break;
        }

        for event in connection.take_key_events() {
            trace(&format!(
                "key raw={} key={:?} state={:?}",
                event.raw, event.key, event.state
            ));
            if event.state != KeyState::Pressed {
                continue;
            }
            let key = event.key;
            if app.editor.is_some() {
                app.handle_key(key);
                dirty = true;
                continue;
            }
            if app.handle_key(key) {
                trace(&format!("quit: key {key:?} on {:?}", app.screen));
                quit = true;
                break;
            }
            trace(&format!("after {key:?}: screen {:?}", app.screen));
            dirty = true;
        }
        if quit {
            break;
        }
        app.handle_text_events(&mut connection);
        if app.poll_refresh() {
            dirty = true;
        }
        if !app.updating && app.last_refresh.elapsed() >= Duration::from_secs(REFRESH_SECS) {
            app.request_refresh();
            dirty = true;
        }

        let now = Instant::now();
        let dt = now.duration_since(last_tick).as_secs_f32();
        last_tick = now;
        app.sheen.advance(dt);
        if let Some((_, age)) = &mut app.toast {
            *age += dt;
            if *age >= TOAST_SECS {
                app.toast = None;
            }
            dirty = true;
        }
        if dirty || now.duration_since(last_draw) >= FRAME {
            last_draw = now;
            let tz = parse_timezone(&app.settings.timezone)
                .or_else(|| parse_timezone(DEFAULT_TIMEZONE))
                .unwrap_or(chrono_tz::UTC);
            let time_secs = start.elapsed().as_secs_f32();
            let local_now = now_in(tz);
            ui::draw(&mut renderer, &app, time_secs, local_now);
            renderer.finish_frame();
            gl.swap_buffers()
                .map_err(|error| format!("swap buffers: {error}"))?;
        }
        thread::sleep(Duration::from_millis(4));
    }
    drop(app);
    drop(renderer);
    drop(gl);
    drop(window);
    drop(connection);
    Ok(())
}
