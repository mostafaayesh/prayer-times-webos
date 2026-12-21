# Architecture

## Product

A webOS TV app that displays prayer times and the local masjid's iqamah times,
with a setting for where each comes from. First provider:
[abuhuraira.org](https://abuhuraira.org) (Abu Huraira Center, North York,
Toronto).

Screens:

1. **Home** — header with masjid name, Hijri + Gregorian date and timezone;
   "Next prayer" hero glass card with countdown; a row of five prayer cards
   (Fajr, Dhuhr, Asr, Maghrib, Isha) each showing the athan (computed) time and
   the iqamah time; Jumu'ah card (1st/2nd athan + iqamah, khateeb); footer with
   source name, last refresh and stale/offline state.
2. **Settings** — selectable rows driven by the remote:
   - Prayer times source: `Abu Huraira Center` / `Local calculation` / `Custom URL`
   - Calculation method (local): Muslim World League, ISNA, Egyptian, Umm al-Qura, Karachi
   - Madhab (local): Shafi / Hanafi
   - Iqamah source: `Abu Huraira Center` / `Custom URL`
   - Custom URLs (text fields; on-screen keyboard via `webos_wayland::TextInput`)
   - Per-prayer adjustments: Fajr, Dhuhr, Asr, Maghrib, Isha (± minutes)
   - Time format: 12-hour / 24-hour
   - Store id (iqamah): default `muslimoon`
   All values persist in `settings.json`.
3. **About** — data sources, licenses.

## Platform

- `webos-wayland` (pinned full rev in `Cargo.toml`): `Connection` + fullscreen
  `Window`, `GlContext` (EGL + GLES2 over `wl_egl_window`), `RemoteKey` events,
  `TextInput` (OSK), frame callbacks for pacing.
- No SDL, no C shim, no JS. The app links no GL library: every GL entry point is
  resolved through `GlContext::proc_address` (dlopen `libEGL` inside
  `webos-wayland`); only glibc is linked.
- The TV NDK's glibc 2.12 lacks `getauxval`; the app carries the same
  `/proc/self/auxv` fallback as webos-wayland's examples.
- App id `ca.ayesh.prayertimes`, installed under
  `/media/developer/apps/usr/palm/applications/ca.ayesh.prayertimes`.
- Wayland environment: the launcher may omit `XDG_RUNTIME_DIR` /
  `WAYLAND_DISPLAY`; the app defaults them to `/tmp/xdg` + `wayland-0` (the same
  fix as nuvio-rs).

## Component library decision

**We build our own**: `crates/glass-ui`, a reusable, app-agnostic crate (no
prayer-specific concepts) for native Rust webOS TV interfaces.

Why not an existing library (checked against what this TV exposes — GLES 2.0 on
Mali, no `xdg-shell`, no Vulkan, no X11):

- `egui` / `iced` / `gpui` need winit/`xdg-shell` or wgpu/GLES3; none has a
  `wl_webos_shell` backend and none runs on GLES2-only.
- `slint-webos` / `gpui-webos` sit on SDL-webOS and carry their own runtime;
  they do not use `webos-wayland` and would replace the whole platform stack.
- `nuvio_gfx` is the vendored Nuvio engine's renderer (GPL, internal API) —
  wrong coupling for a reusable crate.

`glass-ui` stays small and dependency-light because the platform is exactly
one renderer target: a single GLES2 2D renderer (rounded rectangles, gradients,
glass panels, glyph atlas text, ember background, sheen/spotlight) plus a
retained-mode component layer and remote-key focus model. Fonts:
`fontdue` rasterisation into a texture atlas; bundled OFL fonts.

## Liquid-glass theme (from `../ayesh-solid/src/App.css`)

OLED obsidian theme. The base is `#000000` so OLED pixels stay off over most
of the screen; surfaces are neutral smoked glass, text is warm white, and gold
is the only accent. Tokens are defined in `crates/glass-ui/src/theme.rs`:

| Token | Value |
| --- | --- |
| Canvas | `#000000`, pure black |
| Ember | warm gold `#d8b56a` at 7.5% alpha, one soft glow behind the hero; breathes slowly |
| `.glass` | fill `#101012` at 58%, 1 px border white 15%, inset top highlight white 30%, shadow offset 6 px, blur 20 px, black 45% |
| `.glass-deep` | fill `#060607` at 72%, border white 13%, inset highlight white 22%, shadow offset 10 px, blur 32 px, black 50% |
| Focus glass | warm-dark `#17120a` at 62%, gold `#efd08a` hairline rim at 85%, no drop shadow |
| Sheen / spotlight | white 5% / 5%, kept for the focus pill |
| Focus ring | `#efd08a` (light gold) |
| Accent | gold `#d8b56a`, light gold `#efd08a`, near-black ink `#0b0b0c` |
| Text | warm white `#f5f2ea`; muted at 56% |

## `glass-ui` contract

Coordinate space is the 1920×1080 TV surface (logical pixels; the renderer
scales to the real drawable if different). Public items documented; crate is
strict clippy (`-D warnings`) and has `#![warn(missing_docs)]`.

- `theme`: `Color { r,g,b,a }` (helpers `hex`, `alpha`, `lerp`), `Theme` with
  the tokens above, spacing/radius type scale (`RADIUS_SM/MD/LG`, text styles).
- `render::Renderer`:
  - `new(gl: &webos_wayland::GlContext, width: i32, height: i32) -> Result<Self, String>`
  - `resize(&mut self, width, height)`
  - `begin_frame(&mut self, time_secs: f32)` — clears and draws the animated
    black canvas with a warm ember.
  - `panel(&mut self, rect, radius, style: PanelStyle)` — glass/deep glass
    panels: translucent fill, border, top inset highlight, soft shadow, optional
    sheen offset and spotlight position.
  - `fill_rect / fill_rounded(&mut self, rect, radius, color)` — primitive
    fills (SDF rounded quad shader).
  - `text(&mut self, x, y, text, style: &TextStyle, color) -> f32` (returns
    advance width), `text_in(&mut self, rect, align, ...)`,
    `measure_text(&self, text, style) -> (f32, f32)`.
  - `finish_frame(&mut self)` (draws batched geometry; the app calls
    `GlContext::swap_buffers`).
  - All GL function pointers loaded via `gl.proc_address(name)`.
- `text`: fontdue atlas with bundled fonts (Barlow Regular/Medium/SemiBold/
  Bold, Amiri Regular for Arabic), `TextStyle { size, weight, tracking, tabular }`
  (`tracking` is letter-spacing; `tabular` gives digits a fixed advance).
- `input`: `NavKey { Up, Down, Left, Right, Ok, Back, Other }`,
  `NavKey::from_remote(webos_wayland::RemoteKey)`, and `FocusList` (index +
  len, `handle(NavKey) -> ListAction { Moved, Activated, Cancelled, None }`,
  wraps at ends; Left/Right also move horizontally in rows).
- `widgets`: reusable drawing components (`glass_card`, `focus_ring`,
  `pill`, `icon_button`, `header`, `setting_row`, `value_stepper`, `toast`).
- `motion`: `ease_out_expo`, `Ease`, `Sheen` (0→1 progress over 0.9 s),
  `pulse`.

## glass-ui render pipeline

`crates/glass-ui/src/render.rs` draws every frame in immediate mode, in four
stages:

1. **Backdrop blur.** The animated background shader renders into a 480x270
   RGBA8 framebuffer. Two rounds of separable 5-tap Gaussian ping-pong passes
   (FBOs A/B) blur it. The framebuffer procedures are loaded separately
   (`glGenFramebuffers`, `glBindFramebuffer`, `glFramebufferTexture2D`,
   `glCheckFramebufferStatus`, `glDeleteFramebuffers`). If any is missing or the
   framebuffer is incomplete, the renderer logs once and disables the blur:
   panels then use a flat base colour.
2. **Sharp background.** The same shader draws to the default framebuffer as a
   pure black canvas with one dim warm ember behind the hero, very faint dust
   motes and fine grain. There are no coloured bands or rays, so large areas
   stay black.
3. **Glass panels.** Each `panel` samples the blurred texture at its screen
   position. It applies a rounded-rect SDF, edge lensing (the backdrop UV is
   bent along the SDF normal within about 44 px of the rim), a whisper of warm
   edge tint instead of rainbow dispersion, a top-left specular stroke, a dim
   bottom-right rim, a gradient border, a smoked tint, hash grain and optional
   sheen and spotlight. Each frame keeps destination alpha at 1 (separate blend
   for colour and alpha), so translucent shadows cannot make the frame
   see-through. `GlassVariant` selects Glass, Deep or Focus (warm-dark glass with
   a gold hairline rim).
4. **Text.** Fontdue glyphs are drawn from the atlas. `text_gradient` and
   `text_shine` add a vertical gradient and a moving glint.

Motion helpers: `motion::Glide` (eased position that survives frames, used for
the Settings focus pill), `Sheen`, `FadeUp`, `pulse`. Every GL entry point is
resolved through the `Renderer::new_with` loader. The shaders are GLSL ES 1.00
(no `texelFetch`, no integer ops, no float render targets).

The visual language borrows ideas from React Bits (reactbits.dev, MIT):
Glass Surface / Fluid Glass (blurred, refracting backdrop with rim lensing),
Particles for the background (dust motes), and Glare Hover / Shiny Text for the
sheen; all effects are reimplemented natively
in GLSL as no web/JS code is shipped.

## `prayer-core` contract

- `model`: `PrayerTimes` (fajr, sunrise, dhuhr, asr, sunset, maghrib, isha,
  imsak, midnight, first_third, last_third as `"HH:MM"` 24h strings plus
  helpers), `HijriDate`, `IqamahTable` (all abuhuraira fields: athan/iqamah per
  prayer, maghrib "+N mins"/"Sunset" resolution, jummah 1/2), `DaySchedule`
  (resolved times for a date, next-prayer query given `now`), `Prayer` enum.
- `config`: `Settings` (serde JSON) with `PrayerSource` (`AbuHuraira` |
  `Custom { url }` | `Local { method, madhab }`), `IqamahSource`
  (`AbuHuraira` | `Custom { url }` | `FixedOffsets`), `store_id`,
  `adjustments: [i32; 5]`, `use_24h: bool`, `timezone: String`; defaults match
  abuhuraira; `Settings::load(path)` / `save(path)`; tolerant of partial/
  missing files; validation.
- `calc`: local astronomical prayer-time calculation (method angles + madhab +
  high-latitude handling), tested against the abuhuraira timings for Toronto
  as sanity references (tolerance documented).
- `source`: `Fetcher` trait (`get(&self, url) -> Result<String, SourceError>`),
  `CurlFetcher` (runs the TV's `/usr/bin/curl`; no TLS stack in the binary),
  `FixtureFetcher`; parsers for `prayers-cached` (array, select by store id),
  `prayer-times-cached` (timings + hijri), `org-settings` (timezone fallback);
  `Service::refresh(&Settings, &dyn Fetcher, cache_dir) -> Result<Snapshot,
  SourceError>`: fetch, parse, cache raw JSON to `cache_dir`, return snapshot;
  on fetch failure fall back to the cache marked `stale: true`.
- `time`: parse `"HH:MM"` and `"h:mm AM/PM"`, timezone-aware now via
  `chrono-tz`, countdown formatting (`1h 23m`, `<1m`), next-prayer selection
  (after Isha → next day Fajr; Jumu'ah on Friday for Dhuhr display).

## App flow

- `main`: `prepare_env`, `Connection::connect`, fullscreen `Window` (title
  "Prayer Times", app id from `APPID` or `ca.ayesh.prayertimes`), `GlContext`,
  load `Settings` + cached snapshot, spawn refresh (curled in background thread
  or on the loop with a simple worker), event loop: poll Wayland + remote keys,
  tick animations, draw current screen with `glass-ui`, swap on change (and
  on animation frames), sleep/pacing via frame callbacks.
- Refresh: at start (cached data shown immediately), every 15 minutes, and
  after settings changes.
- Remote: Up/Down/Left/Right move focus, Ok activates, Back returns from
  Settings/About or exits on Home. Home button is compositor-handled.

## Milestones

- **M0** scaffold, docs, CI. Done (`9406c61`, `9a43727`, `2530921`).
- **M1** `glass-ui` renderer + theme + components. Done (`bfb9cc5`, `55681ab`); 29 tests, shader/GLES2 validated offscreen via Mesa EGL (preview PNGs).
- **M2** `prayer-core` sources/config/calc/cache with fixture tests. Done (`ffdee8e`); 42 unit + 6 fixture tests.
- **M3** app Home + Settings + About wired to both crates; CI builds armv7 IPK. Done (`c93c771`, CI `50682342309` green in 3m + host), preview tool (`app/src/bin/preview.rs`) renders every screen offscreen.
- **M4** on-TV install (`ca.ayesh.prayertimes_0.1.0_arm.ipk`), OSK text editing verification, pointer/remote polish.

## Preview tool

`app/src/bin/preview.rs` (host-only, not built for armv7) opens an EGL pbuffer
through Mesa's surfaceless/llvmpipe stack, feeds the same `Renderer` with the
app's real drawing code and a live/cached `prayer-core` snapshot, and writes a
PNG. `Renderer::new_with(loader, w, h)` is the seam: `Renderer::new(&GlContext)`
delegates to it with `webos_wayland`'s `proc_address`. This validated the GLSL
ES 1.00 shaders, the glyph atlas and the layout off-device; the TV run remains
the final check.

## Runtime details

- `lib.rs` (shared with the preview tool) owns `App`/`run`; `main.rs` is the
  thin entry point. Settings and cache live in the writable app home chosen at
  start: `$PRAYER_TIMES_HOME`, else the executable's directory when writable
  (desktop/dev), else `/media/developer/ca.ayesh.prayertimes` on the TV (the
  install directory is root-owned 0755 while the app runs as a per-app uid, so
  writes there fail with EACCES), else `/tmp/prayer-times-webos`.
  `PRAYER_TIMES_CONFIG` selects another settings file.
- Remote input: the window claims `_WEBOS_ACCESS_POLICY_KEYS_BACK=true`, else
  the compositor consumes Back and minimizes/exits the app. With the claim the
  LG remote sends evdev 412 (0x19C); `webos-wayland` aliases it to
  `RemoteKey::Back`. Back returns Home from Settings/About and exits on Home.
- A diagnostics trace is appended to `$PRAYER_TIMES_TRACE`
  (default `/tmp/prayer-times.log`): key events, window state changes, the
  chosen home and settings path.
- A background thread runs `prayer-core`'s `Service::refresh` (system `curl`);
  cached snapshots show immediately at start, then a toast reports
  fresh/stale. Periodic refresh every 15 minutes; source settings changes and
  "Refresh now" trigger it on demand.
- Settings rows act on Left/Right (cycle sources/methods/madhab/adjustments/
  format) and OK (cycle source, open editor, refresh, About). The editor shows
  the text field and calls `webos_wayland::TextInput::{show, hide,
  set_surrounding_text}`; `TextEvent::Commit/Preedit` update the buffer,
  hardware digits/backspace/Back also work. This path is unverified on the TV;
  the `settings.json` file is the direct fallback.
- Fonts: Barlow Regular/Medium/SemiBold/Bold and Amiri Regular are bundled in
  `glass-ui` via `include_bytes!`, so the IPK ships no font files; the OFL
  license text is packaged under `licenses/`.
