//! Liquid-glass component library and GLES2 renderer for native Rust webOS TV apps.
//!
//! The crate is app-agnostic. It provides:
//!
//! - [`theme`]: colour and spacing tokens mirrored from the liquid-glass design.
//! - [`text`]: bundled OFL fonts rasterised with `fontdue` into a glyph atlas.
//! - [`render`]: a single GLES2 renderer. Every GL entry point is resolved through
//!   `webos_wayland::GlContext::proc_address`; nothing links a GL library.
//! - [`input`]: remote-key navigation and a wrapping focus list.
//! - [`motion`]: easing curves, sheen and fade-up state, pulses.
//! - [`widgets`]: small reusable components composed from the renderer.
//!
//! Coordinates are logical pixels in a 1920x1080 design space with y pointing down.
//! The renderer maps that space onto the real drawable through the viewport.
//!
//! Typical loop:
//!
//! ```ignore
//! let mut ui = glass_ui::Renderer::new(&gl, 1920, 1080)?;
//! loop {
//!     ui.begin_frame(elapsed_secs);
//!     glass_ui::widgets::glass_card(&mut ui, &theme, rect, focused, sheen, None);
//!     ui.text(64.0, 48.0, "Fajr", &theme::TYPE_TITLE, theme.text);
//!     ui.finish_frame();
//!     gl.swap_buffers()?;
//! }
//! ```

#![warn(missing_docs)]

pub mod geometry;
pub mod input;
pub mod motion;
pub mod render;
pub mod text;
pub mod theme;
pub mod widgets;

pub use geometry::Rect;
pub use input::{FocusList, ListAction, NavKey};
pub use render::{GlassVariant, PanelStyle, Renderer};
pub use text::{TextStyle, Weight};
pub use theme::{Color, Theme};
