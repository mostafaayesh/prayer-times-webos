//! Design tokens for the OLED obsidian look: a pure black canvas, smoked glass
//! surfaces, warm white text and one restrained gold accent (see
//! `docs/ARCHITECTURE.md`).

use crate::text::{TextStyle, Weight};

/// Linear RGBA colour; channels are in `0.0..=1.0`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Color {
    /// Red channel.
    pub r: f32,
    /// Green channel.
    pub g: f32,
    /// Blue channel.
    pub b: f32,
    /// Alpha channel.
    pub a: f32,
}

impl Color {
    /// Opaque colour from a `0xRRGGBB` value.
    pub const fn hex(rgb: u32) -> Self {
        Self::rgb8(
            ((rgb >> 16) & 0xff) as u8,
            ((rgb >> 8) & 0xff) as u8,
            (rgb & 0xff) as u8,
        )
    }

    /// Opaque colour from 8-bit channels.
    pub const fn rgb8(r: u8, g: u8, b: u8) -> Self {
        Self {
            r: r as f32 / 255.0,
            g: g as f32 / 255.0,
            b: b as f32 / 255.0,
            a: 1.0,
        }
    }

    /// Colour from float channels.
    pub const fn rgba(r: f32, g: f32, b: f32, a: f32) -> Self {
        Self { r, g, b, a }
    }

    /// The same colour with alpha `a`.
    pub const fn with_alpha(self, a: f32) -> Self {
        Self { a, ..self }
    }

    /// Linear interpolation towards `other`; `t` is clamped to `0..=1`.
    pub fn lerp(self, other: Self, t: f32) -> Self {
        let t = t.clamp(0.0, 1.0);
        Self {
            r: self.r + (other.r - self.r) * t,
            g: self.g + (other.g - self.g) * t,
            b: self.b + (other.b - self.b) * t,
            a: self.a + (other.a - self.a) * t,
        }
    }

    /// Channels as `[r, g, b, a]`.
    pub const fn to_array(self) -> [f32; 4] {
        [self.r, self.g, self.b, self.a]
    }
}

/// Small corner radius for rows and chips, in design pixels.
pub const RADIUS_SM: f32 = 12.0;
/// Default corner radius for cards, in design pixels.
pub const RADIUS_MD: f32 = 20.0;
/// Large corner radius for hero panels, in design pixels.
pub const RADIUS_LG: f32 = 28.0;

/// Extra-small spacing step.
pub const SPACE_XS: f32 = 4.0;
/// Small spacing step.
pub const SPACE_SM: f32 = 8.0;
/// Medium spacing step.
pub const SPACE_MD: f32 = 16.0;
/// Large spacing step.
pub const SPACE_LG: f32 = 24.0;
/// Extra-large spacing step.
pub const SPACE_XL: f32 = 40.0;

/// Width of the brand focus ring, in design pixels.
pub const FOCUS_RING_WIDTH: f32 = 2.0;
/// Radius of the pointer/focus spotlight highlight, in design pixels.
pub const SPOTLIGHT_RADIUS: f32 = 240.0;

/// Duration of the diagonal sheen sweep, in seconds.
pub const DURATION_SHEEN: f32 = 0.9;
/// Duration of the fade-up entrance, in seconds.
pub const DURATION_FADE_UP: f32 = 0.7;
/// Duration of the dialog entrance, in seconds.
pub const DURATION_DIALOG_IN: f32 = 0.35;
/// Background drift period, in seconds.
pub const DRIFT_SECS: f32 = 7.0;
/// Duration of a focus glide between two list positions, in seconds.
pub const DURATION_GLIDE: f32 = 0.42;
/// Control points `[x1, y1, x2, y2]` of the standard `cubic-bezier(.22,1,.36,1)` curve.
pub const EASE_STANDARD: [f32; 4] = [0.22, 1.0, 0.36, 1.0];

/// Display text: loading headline.
pub const TYPE_DISPLAY: TextStyle = TextStyle::new(72.0, Weight::SemiBold);
/// Screen titles.
pub const TYPE_TITLE: TextStyle = TextStyle::new(44.0, Weight::SemiBold);
/// Body text and setting values.
pub const TYPE_BODY: TextStyle = TextStyle::new(28.0, Weight::Regular);
/// Labels and pills.
pub const TYPE_LABEL: TextStyle = TextStyle::new(24.0, Weight::Medium);
/// Small uppercase eyebrows (section and card labels), letter-spaced for legibility.
pub const TYPE_EYEBROW: TextStyle = TextStyle::new(20.0, Weight::SemiBold).with_tracking(3.0);
/// Captions, footers and secondary metadata.
pub const TYPE_CAPTION: TextStyle = TextStyle::new(21.0, Weight::Regular);

/// Drop shadow of a glass surface.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shadow {
    /// Vertical offset in design pixels.
    pub offset_y: f32,
    /// Blur extent in design pixels; `0` disables the shadow.
    pub blur: f32,
    /// Shadow colour, including its alpha.
    pub color: Color,
}

/// Colours and shadow of one glass variant.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GlassTokens {
    /// Translucent fill.
    pub fill: Color,
    /// One-pixel border.
    pub border: Color,
    /// Inset top highlight.
    pub highlight: Color,
    /// Drop shadow.
    pub shadow: Shadow,
}

/// Colour tokens for the whole app.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Theme {
    /// Base canvas colour: pure black, so OLED pixels stay off.
    pub canvas: Color,
    /// Warm gold light that sits softly behind the hero, the only backdrop tint.
    pub ember: Color,
    /// Regular smoked glass surfaces (cards, rows, chips).
    pub glass: GlassTokens,
    /// Deep smoked glass surfaces (hero, lists, toasts).
    pub glass_deep: GlassTokens,
    /// Warm-dark glass with a gold rim, for the upcoming card and the selected row.
    pub glass_focus: GlassTokens,
    /// Diagonal sheen colour.
    pub sheen: Color,
    /// Radial spotlight colour.
    pub spotlight: Color,
    /// Focus ring colour (light gold).
    pub focus: Color,
    /// Brand accent (gold), used sparingly.
    pub accent: Color,
    /// Lighter brand accent.
    pub accent_light: Color,
    /// Near-black ink, used on accent fills.
    pub ink: Color,
    /// Primary text: warm white.
    pub text: Color,
    /// Secondary text.
    pub text_muted: Color,
}

impl Default for Theme {
    fn default() -> Self {
        let black = Color::hex(0x000000);
        let white = Color::hex(0xf5f2ea);
        let gold = Color::hex(0xd8b56a);
        let shadow = |offset_y, blur, alpha| Shadow {
            offset_y,
            blur,
            color: black.with_alpha(alpha),
        };
        Self {
            canvas: black,
            ember: gold.with_alpha(0.075),
            glass: GlassTokens {
                fill: Color::hex(0x101012).with_alpha(0.58),
                border: white.with_alpha(0.15),
                highlight: white.with_alpha(0.30),
                shadow: shadow(6.0, 20.0, 0.45),
            },
            glass_deep: GlassTokens {
                fill: Color::hex(0x060607).with_alpha(0.72),
                border: white.with_alpha(0.13),
                highlight: white.with_alpha(0.22),
                shadow: shadow(10.0, 32.0, 0.50),
            },
            glass_focus: GlassTokens {
                fill: Color::hex(0x17120a).with_alpha(0.62),
                border: Color::hex(0xefd08a).with_alpha(0.85),
                highlight: Color::hex(0xefd08a).with_alpha(0.30),
                shadow: shadow(0.0, 0.0, 0.0),
            },
            sheen: white.with_alpha(0.05),
            spotlight: white.with_alpha(0.05),
            focus: Color::hex(0xefd08a),
            accent: gold,
            accent_light: Color::hex(0xefd08a),
            ink: Color::hex(0x0b0b0c),
            text: white,
            text_muted: white.with_alpha(0.56),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-3
    }

    #[test]
    fn hex_decodes_channels() {
        let c = Color::hex(0xd4a843);
        assert!(close(c.r, 212.0 / 255.0));
        assert!(close(c.g, 168.0 / 255.0));
        assert!(close(c.b, 67.0 / 255.0));
        assert!(close(c.a, 1.0));
    }

    #[test]
    fn with_alpha_keeps_rgb() {
        let c = Color::hex(0xffffff).with_alpha(0.06);
        assert_eq!((c.r, c.g, c.b), (1.0, 1.0, 1.0));
        assert!(close(c.a, 0.06));
    }

    #[test]
    fn lerp_clamps_and_interpolates() {
        let a = Color::rgba(0.0, 0.0, 0.0, 0.0);
        let b = Color::rgba(1.0, 0.5, 0.25, 1.0);
        let mid = a.lerp(b, 0.5);
        assert!(close(mid.r, 0.5) && close(mid.g, 0.25) && close(mid.a, 0.5));
        assert_eq!(a.lerp(b, -3.0), a);
        assert_eq!(a.lerp(b, 9.0), b);
    }

    #[test]
    fn to_array_orders_channels() {
        assert_eq!(
            Color::rgba(0.1, 0.2, 0.3, 0.4).to_array(),
            [0.1, 0.2, 0.3, 0.4]
        );
    }

    #[test]
    fn default_theme_matches_tokens() {
        let t = Theme::default();
        assert!(close(t.glass.fill.a, 0.58));
        assert!(close(t.glass.border.a, 0.15));
        assert!(close(t.glass_deep.fill.a, 0.72));
        assert!(close(t.glass_deep.shadow.blur, 32.0));
        assert_eq!(t.canvas, Color::hex(0x000000));
        assert_eq!(t.focus, Color::hex(0xefd08a));
    }

    #[test]
    fn spacing_scale_is_monotonic() {
        let steps = [SPACE_XS, SPACE_SM, SPACE_MD, SPACE_LG, SPACE_XL];
        assert!(steps.windows(2).all(|w| w[0] < w[1]));
    }
}
