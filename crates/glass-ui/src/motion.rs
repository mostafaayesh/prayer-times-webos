//! Motion helpers: easing curves, the diagonal sheen sweep, the fade-up entrance
//! and a sine pulse. All state is advanced explicitly with `advance(dt)`; nothing
//! reads a clock.

use std::f32::consts::TAU;

use crate::theme::{DURATION_FADE_UP, DURATION_GLIDE, DURATION_SHEEN, EASE_STANDARD};

/// Exponential ease-out: fast start, long settle. `0` at `t <= 0`, `1` at `t >= 1`.
pub fn ease_out_expo(t: f32) -> f32 {
    if t <= 0.0 {
        0.0
    } else if t >= 1.0 {
        1.0
    } else {
        1.0 - 2.0_f32.powf(-10.0 * t)
    }
}

/// Value of the CSS cubic-bezier curve `points = [x1, y1, x2, y2]` at input `t`.
///
/// The curve runs from `(0, 0)` to `(1, 1)`. The parameter is found by bisection on
/// x, which is exact to float precision for curves with `x1, x2` in `0..=1`.
pub fn cubic_bezier(points: [f32; 4], t: f32) -> f32 {
    let [x1, y1, x2, y2] = points;
    let t = t.clamp(0.0, 1.0);
    if t <= 0.0 || t >= 1.0 {
        return t;
    }
    let curve = |s: f32, a: f32, b: f32| {
        let u = 1.0 - s;
        3.0 * u * u * s * a + 3.0 * u * s * s * b + s * s * s
    };
    let (mut lo, mut hi) = (0.0_f32, 1.0_f32);
    for _ in 0..32 {
        let mid = (lo + hi) * 0.5;
        if curve(mid, x1, x2) < t {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    curve((lo + hi) * 0.5, y1, y2)
}

/// The theme's standard `cubic-bezier(.22,1,.36,1)` ease.
pub fn ease_standard(t: f32) -> f32 {
    cubic_bezier(EASE_STANDARD, t)
}

/// One-shot diagonal sheen sweep over a panel, lasting [`DURATION_SHEEN`] seconds.
///
/// [`Sheen::value`] feeds [`crate::render::PanelStyle::sheen`]; it is `0` while idle,
/// so an idle panel draws no sheen.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Sheen {
    progress: f32,
    running: bool,
}

impl Sheen {
    /// Start a sweep from the beginning.
    pub fn trigger(&mut self) {
        self.progress = 0.0;
        self.running = true;
    }

    /// Advance the sweep by `dt` seconds. Stops at the end of the sweep.
    pub fn advance(&mut self, dt: f32) {
        if !self.running {
            return;
        }
        self.progress += dt / DURATION_SHEEN;
        if self.progress >= 1.0 {
            self.progress = 1.0;
            self.running = false;
        }
    }

    /// Linear sweep progress in `0..=1`.
    pub fn progress(&self) -> f32 {
        self.progress
    }

    /// Whether a sweep is in progress.
    pub fn is_running(&self) -> bool {
        self.running
    }

    /// Eased sheen amount for [`crate::render::PanelStyle::sheen`]: `0` when idle.
    pub fn value(&self) -> f32 {
        if self.running {
            ease_standard(self.progress)
        } else {
            0.0
        }
    }
}

/// Entrance animation: opacity rises and content slides up over
/// [`DURATION_FADE_UP`] seconds.
///
/// A fresh value is hidden (`opacity() == 0`) until [`FadeUp::trigger`] is called.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FadeUp {
    progress: f32,
}

impl FadeUp {
    /// Start the entrance from the beginning.
    pub fn trigger(&mut self) {
        self.progress = 0.0;
    }

    /// Advance by `dt` seconds, clamped at the end of the entrance.
    pub fn advance(&mut self, dt: f32) {
        self.progress = (self.progress + dt / DURATION_FADE_UP).min(1.0);
    }

    /// Linear progress in `0..=1`.
    pub fn progress(&self) -> f32 {
        self.progress
    }

    /// Whether the entrance has finished.
    pub fn is_done(&self) -> bool {
        self.progress >= 1.0
    }

    /// Eased opacity in `0..=1`.
    pub fn opacity(&self) -> f32 {
        ease_standard(self.progress)
    }

    /// Remaining vertical offset in design pixels: `distance` at the start, `0` at the end.
    pub fn offset(&self, distance: f32) -> f32 {
        (1.0 - ease_standard(self.progress)) * distance
    }
}

/// Sine pulse in `0..=1` with frequency `hz` cycles per second.
pub fn pulse(time_secs: f32, hz: f32) -> f32 {
    0.5 + 0.5 * (TAU * hz * time_secs).sin()
}

/// A value that glides to a new target over [`DURATION_GLIDE`] seconds, eased with
/// the standard curve. It is driven by an absolute clock, so it needs no per-frame
/// state: call [`Glide::retarget`] when the target changes and [`Glide::value`]
/// every frame. Used for the liquid focus pill that slides between rows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Glide {
    from: f32,
    to: f32,
    start: f32,
}

impl Glide {
    /// A glide that rests at `value`.
    pub const fn new(value: f32) -> Self {
        Self {
            from: value,
            to: value,
            start: 0.0,
        }
    }

    /// Value at absolute time `now_secs`.
    pub fn value(&self, now_secs: f32) -> f32 {
        let t = ((now_secs - self.start) / DURATION_GLIDE).clamp(0.0, 1.0);
        self.from + (self.to - self.from) * ease_standard(t)
    }

    /// Start gliding towards `to` from wherever the glide is at `now_secs`.
    /// Retargeting to the current target is a no-op, so it is safe every frame.
    pub fn retarget(&mut self, to: f32, now_secs: f32) {
        if (to - self.to).abs() < 1e-4 {
            return;
        }
        self.from = self.value(now_secs);
        self.to = to;
        self.start = now_secs;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-3
    }

    #[test]
    fn expo_endpoints_and_monotonic() {
        assert_eq!(ease_out_expo(0.0), 0.0);
        assert_eq!(ease_out_expo(1.0), 1.0);
        assert!(ease_out_expo(0.25) > 0.5);
        assert!(ease_out_expo(0.5) < ease_out_expo(0.6));
    }

    #[test]
    fn standard_bezier_endpoints_and_midpoint() {
        assert_eq!(ease_standard(0.0), 0.0);
        assert_eq!(ease_standard(1.0), 1.0);
        let mid = ease_standard(0.5);
        assert!(mid > 0.5 && mid < 1.0, "fast ease-out midpoint, got {mid}");
        assert!(close(cubic_bezier([0.0, 0.0, 1.0, 1.0], 0.3), 0.3));
    }

    #[test]
    fn sheen_runs_once_and_resets_to_zero() {
        let mut sheen = Sheen::default();
        assert_eq!(sheen.value(), 0.0);
        sheen.trigger();
        sheen.advance(DURATION_SHEEN / 2.0);
        assert!(sheen.is_running() && sheen.value() > 0.0);
        sheen.advance(DURATION_SHEEN);
        assert!(!sheen.is_running());
        assert_eq!(sheen.progress(), 1.0);
        assert_eq!(sheen.value(), 0.0);
    }

    #[test]
    fn fade_up_rises_and_settles() {
        let mut fade = FadeUp::default();
        assert_eq!(fade.opacity(), 0.0);
        assert_eq!(fade.offset(24.0), 24.0);
        fade.trigger();
        fade.advance(DURATION_FADE_UP);
        assert!(fade.is_done());
        assert!(close(fade.opacity(), 1.0));
        assert!(close(fade.offset(24.0), 0.0));
    }

    #[test]
    fn glide_rests_then_eases_to_target() {
        let mut glide = Glide::new(10.0);
        assert_eq!(glide.value(5.0), 10.0);
        glide.retarget(50.0, 5.0);
        assert_eq!(glide.value(5.0), 10.0);
        let mid = glide.value(5.0 + DURATION_GLIDE / 2.0);
        assert!(mid > 10.0 && mid < 50.0, "mid-glide value {mid}");
        assert!(close(glide.value(5.0 + DURATION_GLIDE), 50.0));
        glide.retarget(50.0, 9.0);
        assert!(close(glide.value(9.0), 50.0));
    }

    #[test]
    fn pulse_stays_in_unit_range() {
        for step in 0..100 {
            let v = pulse(step as f32 * 0.037, 1.5);
            assert!((0.0..=1.0).contains(&v));
        }
        assert!(close(pulse(0.0, 2.0), 0.5));
    }
}
