# Provenance

- **Data**: abuhuraira.org public JSON endpoints (`/api/prayers-cached`,
  `/api/prayer-times-cached`, `/api/org-settings`), documented in
  [DATA-SOURCES.md](DATA-SOURCES.md). No affiliation; fetched at runtime.
- **Platform**: [webos-wayland](https://github.com/mostafaayesh/webos-wayland)
  at rev `37505f35fcd06ec4a0031534b0fcba8be1d2ac49` (git dependency).
- **Theme**: liquid-glass tokens (glass fill/border/inset shadow, sheen,
  spotlight, easing curves, motion timings) adapted from
  `../ayesh-solid/src/App.css` (Ayesh Photos, same author). The OLED obsidian
  palette (black canvas, warm ember, gold accent) is original to this app.
- **Fonts**: Barlow (Regular, Medium, SemiBold, Bold) from
  [Google Fonts](https://github.com/google/fonts/tree/main/ofl/barlow) and
  Amiri (Arabic), bundled under `crates/glass-ui/assets/fonts/`. Both are SIL
  Open Font License 1.1; the license texts are included alongside the files
  (`OFL-Barlow.txt`, `OFL-Amiri.txt`).
