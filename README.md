# prayer-times-webos

Native Rust prayer-times app for LG webOS TVs, built on
[`webos-wayland`](https://github.com/mostafaayesh/webos-wayland) (direct Wayland,
EGL/GLES2, remote input, OSK — no SDL). Pure Rust end to end, with a
OLED-first liquid-glass interface (black canvas, smoked glass, gold accent) modelled on the glass surfaces, sheen
and spotlight of [ayesh-solid](../ayesh-solid).

## What it shows

- Today's prayer times (Fajr, Sunrise, Dhuhr, Asr, Maghrib, Isha) with the next
  prayer and a live countdown.
- The masjid's **iqamah times** and Jumu'ah schedule, read from
  [abuhuraira.org](https://abuhuraira.org) by default.
- The Hijri date from the same source.

## Configurable sources

Nothing is hard-wired to one provider:

- **Iqamah source** — `Abu Huraira Center` (default: `GET /api/prayers-cached`,
  store `muslimoon`) or a custom URL returning the same JSON shape; a local
  iqamah-offset mode is planned.
- **Prayer-time source** — `Abu Huraira Center` (default:
  `GET /api/prayer-times-cached`) or a custom URL with the same shape, plus a
  local astronomical calculation (method, madhab, per-prayer minute
  adjustments).
- Timezone, 12h/24h format and per-prayer adjustments are in the Settings
  screen; everything persists to `settings.json` and an explicit config file
  path can override the location.

## Workspace

| Path | Crate | Role |
| --- | --- | --- |
| `crates/glass-ui` | `glass-ui` | Reusable liquid-glass component library: GLES2 renderer, text atlas, theme tokens, ember/sheen/spotlight, widgets and remote-key navigation |
| `crates/prayer-core` | `prayer-core` | Prayer/iqamah models, configurable sources, HTTP + cache, schedule/countdown logic, local calculation |
| `app` | `prayer-times` | The webOS TV app: screens, input, refresh loop, IPK metadata |

Architecture, component-library decision and interfaces: [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md).
Data source schemas: [docs/DATA-SOURCES.md](docs/DATA-SOURCES.md).

## Build and preview

```sh
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
```

On a Linux desktop with Mesa (EGL + GLES2), the `preview` binary renders any
screen offscreen into a PNG with the same renderer and live `prayer-core`
snapshot the TV uses — no display server needed:

```sh
cargo run -p prayer-times --bin preview -- --screen home --out home.png --at "2026-12-20 15:20"
cargo run -p prayer-times --bin preview -- --screen settings --focus 4 --out settings.png
cargo run -p prayer-times --bin preview -- --screen about --out about.png
```

The TV target is `armv7-unknown-linux-gnueabi` with the webosbrew NDK, built on
GitHub Actions `ubuntu-24.04-arm` (the NDK has no x86_64 Linux asset):
`cargo build --release --target armv7-unknown-linux-gnueabi -p prayer-times --bin prayer-times`
then `cargo run -p xtask -- ipk` writes
`target/ipk/ca.ayesh.prayertimes_<version>_arm.ipk`.

## Status

- `glass-ui`: multi-pass liquid-glass renderer (blurred backdrop FBO, edge
  refraction, specular rims, grain; warm ember, dust motes), gradient/shine
  text, gliding focus pill, Barlow fonts and atlas,
  widgets, focus nav — host-tested and validated through the offscreen preview.
- `prayer-core`: models, configurable sources, cache, local calculation, countdown — 48 tests green.
- `prayer-times` app: liquid-glass Home, Settings (sources, methods, custom URLs, adjustments, timezone, format), About; armv7 IPK built by CI. On-TV verification of the v2 renderer and on-screen-keyboard editing is pending.

## Configuring sources

Settings persist to `settings.json` in the writable app home: on the TV that is
`/media/developer/ca.ayesh.prayertimes/settings.json` (the install directory is
root-owned and not writable by the app), on a desktop the executable's
directory, overridable with `$PRAYER_TIMES_HOME` / `$PRAYER_TIMES_CONFIG`. The
same file can be edited over SSH. The Settings
screen cycles Prayer times source (`Abu Huraira Center` / `Custom URL` /
`Local calculation`), calculation method, madhab, iqamah source, store id,
timezone, per-prayer minute adjustments and 12/24-hour format. Custom URLs and
text fields open the webOS on-screen keyboard (hardware digits/backspace also
work as a fallback).

License: MIT. Bundled fonts are SIL OFL 1.1 (see `docs/PROVENANCE.md`).
