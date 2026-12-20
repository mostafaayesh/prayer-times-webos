//! Reusable components composed from the [`Renderer`] primitives.
//!
//! Each helper takes the renderer, the [`Theme`] and design-space rectangles, so app
//! code only chooses what to show and where:
//!
//! - [`glass_card`]: a glass panel with optional focus ring, sheen and spotlight.
//! - [`focus_ring`]: the gold focus outline, faded by `focus_amount`.
//! - [`pill`]: a rounded label chip.
//! - [`setting_row`]: a labelled row with a right-aligned value.
//! - [`header`]: a screen title with an optional caption.
//! - [`toast`]: a short message in a deep glass panel, faded by opacity.

use crate::geometry::Rect;
use crate::render::{GlassVariant, PanelStyle, Renderer};
use crate::text::TextStyle;
use crate::theme::{
    Theme, FOCUS_RING_WIDTH, RADIUS_LG, RADIUS_MD, RADIUS_SM, SPACE_LG, SPACE_MD, SPACE_SM,
    TYPE_BODY, TYPE_CAPTION, TYPE_LABEL, TYPE_TITLE,
};

/// Glass card with the standard radius. When `focused`, a focus ring is drawn
/// around it. `sheen` is the sweep amount in `0..=1` (`0` = none) and `spotlight`
/// is a rect-local `0..=1` point, as in [`PanelStyle`].
pub fn glass_card(
    renderer: &mut Renderer,
    theme: &Theme,
    rect: Rect,
    focused: bool,
    sheen: f32,
    spotlight: Option<(f32, f32)>,
) {
    renderer.panel(
        rect,
        RADIUS_MD,
        PanelStyle {
            variant: GlassVariant::Glass,
            sheen,
            spotlight,
        },
    );
    focus_ring(
        renderer,
        theme,
        rect,
        RADIUS_MD,
        f32::from(u8::from(focused)),
    );
}

/// Gold focus ring around `rect`, drawn outside its edge. `focus_amount` in `0..=1`
/// scales the alpha, so callers can animate the ring in and out.
pub fn focus_ring(
    renderer: &mut Renderer,
    theme: &Theme,
    rect: Rect,
    radius: f32,
    focus_amount: f32,
) {
    let amount = focus_amount.clamp(0.0, 1.0);
    if amount <= 0.0 {
        return;
    }
    let grow = FOCUS_RING_WIDTH + 4.0;
    let color = theme.focus.with_alpha(theme.focus.a * amount);
    renderer.stroke_rounded(rect.inflate(grow), radius + grow, FOCUS_RING_WIDTH, color);
}

/// Rounded label chip. The fill is `color` at low alpha and the text is `color`.
pub fn pill(
    renderer: &mut Renderer,
    _theme: &Theme,
    rect: Rect,
    label: &str,
    style: &TextStyle,
    color: crate::theme::Color,
) {
    renderer.fill_rounded(rect, rect.h * 0.5, color.with_alpha(0.18));
    renderer.text_centered(rect, label, style, color);
}

/// Key hint: a small glass capsule with the key in gold and its action after it,
/// for example `Up/Down` then `Move`. Draws at `(x, y)` and returns the width.
pub fn key_hint(
    renderer: &mut Renderer,
    theme: &Theme,
    x: f32,
    y: f32,
    key: &str,
    action: &str,
) -> f32 {
    const HEIGHT: f32 = 36.0;
    let key_w = renderer.measure_text(key, &TYPE_CAPTION).0;
    let action_w = renderer.measure_text(action, &TYPE_CAPTION).0;
    let width = key_w + action_w + SPACE_LG * 2.0 + SPACE_SM;
    let rect = Rect::new(x, y, width, HEIGHT);
    renderer.panel(
        rect,
        HEIGHT * 0.5,
        PanelStyle {
            variant: GlassVariant::Glass,
            sheen: 0.0,
            spotlight: None,
        },
    );
    let key_rect = Rect::new(x + SPACE_LG * 0.5, y, key_w + SPACE_SM, HEIGHT);
    renderer.text_centered(key_rect, key, &TYPE_CAPTION, theme.accent_light);
    let action_rect = Rect::new(
        x + SPACE_LG * 0.5 + key_w + SPACE_SM,
        y,
        action_w + SPACE_SM,
        HEIGHT,
    );
    renderer.text_centered(action_rect, action, &TYPE_CAPTION, theme.text_muted);
    width
}

/// Row with `label` on the left and `value` right-aligned. A focused row is a glass
/// panel with a focus ring; an unfocused row is drawn as flat text.
pub fn setting_row(
    renderer: &mut Renderer,
    theme: &Theme,
    rect: Rect,
    label: &str,
    value: &str,
    focused: bool,
) {
    if focused {
        renderer.panel(
            rect,
            RADIUS_SM,
            PanelStyle {
                variant: GlassVariant::Glass,
                sheen: 0.0,
                spotlight: None,
            },
        );
        focus_ring(renderer, theme, rect, RADIUS_SM, 1.0);
    }
    let inner = rect.inset(SPACE_MD);
    let label_color = if focused {
        theme.text
    } else {
        theme.text_muted
    };
    renderer.text_centered(inner, label, &TYPE_BODY, label_color);
    renderer.text_right(inner, value, &TYPE_BODY, theme.text);
}

/// Screen title with an optional caption underneath. Returns the y coordinate just
/// below the header, for stacking content.
pub fn header(
    renderer: &mut Renderer,
    theme: &Theme,
    x: f32,
    y: f32,
    title: &str,
    caption: Option<&str>,
) -> f32 {
    renderer.text(x, y, title, &TYPE_TITLE, theme.text);
    let (_, title_h) = renderer.measure_text(title, &TYPE_TITLE);
    let mut bottom = y + title_h;
    if let Some(caption) = caption {
        let caption_y = bottom + SPACE_MD * 0.25;
        renderer.text(x, caption_y, caption, &TYPE_CAPTION, theme.text_muted);
        let (_, caption_h) = renderer.measure_text(caption, &TYPE_CAPTION);
        bottom = caption_y + caption_h;
    }
    bottom + SPACE_LG * 0.5
}

/// Short message in a deep glass panel. `opacity` (`0..=1`) multiplies every draw
/// inside the toast; the renderer's previous opacity is restored afterwards.
pub fn toast(renderer: &mut Renderer, theme: &Theme, rect: Rect, message: &str, opacity: f32) {
    let previous = renderer.opacity();
    let alpha = opacity.clamp(0.0, 1.0) * previous;
    renderer.set_opacity(alpha);
    renderer.panel(
        rect,
        RADIUS_LG,
        PanelStyle {
            variant: GlassVariant::Deep,
            sheen: 0.0,
            spotlight: None,
        },
    );
    renderer.text_centered(rect, message, &TYPE_LABEL, theme.text);
    renderer.set_opacity(previous);
}
