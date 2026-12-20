# prayer-times-webos

Native Rust prayer-times app for LG webOS TVs, built on
[`webos-wayland`](https://github.com/mostafaayesh/webos-wayland) (direct Wayland,
EGL/GLES2, remote input, OSK — no SDL). Pure Rust end to end, with a
liquid-glass interface modelled on the glass surfaces, aurora backdrop, sheen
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
| `crates/glass-ui` | `glass-ui` | Reusable liquid-glass component library: GLES2 renderer, text atlas, theme tokens, aurora/sheen/spotlight, widgets and remote-key navigation |
| `crates/prayer-core` | `prayer-core` | Prayer/iqamah models, configurable sources, HTTP + cache, schedule/countdown logic, local calculation |
| `app` | `prayer-times` | The webOS TV app: screens, input, refresh loop, IPK metadata |

Architecture, component-library decision and interfaces: [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md).
Data source schemas: [docs/DATA-SOURCES.md](docs/DATA-SOURCES.md).

## Build

```sh
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
```

The TV target is `armv7-unknown-linux-gnueabi` with the webosbrew NDK, built on
GitHub Actions `ubuntu-24.04-arm` (the NDK has no x86_64 Linux asset).

License: MIT. Bundled fonts are SIL OFL 1.1 (see `docs/PROVENANCE.md`).
