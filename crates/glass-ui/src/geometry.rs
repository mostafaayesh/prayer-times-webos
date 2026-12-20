//! Axis-aligned rectangles in design pixels, plus the rounded-rectangle signed
//! distance that the GLSL shaders evaluate (mirrored here so it can be tested).

/// Axis-aligned rectangle in design pixels; `y` grows downwards.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    /// Left edge.
    pub x: f32,
    /// Top edge.
    pub y: f32,
    /// Width.
    pub w: f32,
    /// Height.
    pub h: f32,
}

impl Rect {
    /// Rectangle from its top-left corner and size.
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }

    /// Right edge (`x + w`).
    pub fn right(self) -> f32 {
        self.x + self.w
    }

    /// Bottom edge (`y + h`).
    pub fn bottom(self) -> f32 {
        self.y + self.h
    }

    /// Centre point.
    pub fn center(self) -> (f32, f32) {
        (self.x + self.w * 0.5, self.y + self.h * 0.5)
    }

    /// Rectangle grown by `d` on every side; a negative `d` shrinks it.
    pub fn inflate(self, d: f32) -> Self {
        Self::new(self.x - d, self.y - d, self.w + 2.0 * d, self.h + 2.0 * d)
    }

    /// Rectangle shrunk by `d` on every side.
    pub fn inset(self, d: f32) -> Self {
        self.inflate(-d)
    }

    /// Whether the point lies inside the rectangle, edges included.
    pub fn contains(self, px: f32, py: f32) -> bool {
        (self.x..=self.right()).contains(&px) && (self.y..=self.bottom()).contains(&py)
    }
}

/// Signed distance from `(px, py)` to the rounded rectangle `rect` with corner
/// `radius`: negative inside, zero on the edge. Matches the `sd_round_box` used by
/// the renderer's fragment shaders.
pub fn rounded_rect_distance(px: f32, py: f32, rect: Rect, radius: f32) -> f32 {
    let (cx, cy) = rect.center();
    let qx = (px - cx).abs() - (rect.w * 0.5 - radius);
    let qy = (py - cy).abs() - (rect.h * 0.5 - radius);
    let outside = (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt();
    qx.max(qy).min(0.0) + outside - radius
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-4
    }

    #[test]
    fn edges_and_containment() {
        let r = Rect::new(10.0, 20.0, 100.0, 50.0);
        assert!(close(r.right(), 110.0));
        assert!(close(r.bottom(), 70.0));
        assert!(r.contains(10.0, 20.0));
        assert!(r.contains(110.0, 70.0));
        assert!(!r.contains(9.9, 30.0));
    }

    #[test]
    fn inflate_and_inset_are_symmetric() {
        let r = Rect::new(0.0, 0.0, 10.0, 10.0);
        let grown = r.inflate(2.0);
        assert!(close(grown.x, -2.0) && close(grown.w, 14.0));
        assert_eq!(grown.inset(2.0), r);
    }

    #[test]
    fn rounded_distance_is_negative_inside_and_zero_on_edge() {
        let r = Rect::new(0.0, 0.0, 100.0, 60.0);
        assert!(rounded_rect_distance(50.0, 30.0, r, 10.0) < 0.0);
        assert!(close(rounded_rect_distance(50.0, 0.0, r, 10.0), 0.0));
        assert!(close(rounded_rect_distance(120.0, 30.0, r, 10.0), 20.0));
    }

    #[test]
    fn rounded_corner_is_cut_off() {
        let r = Rect::new(0.0, 0.0, 100.0, 100.0);
        // The sharp corner point lies outside a rounded corner of radius 20.
        assert!(rounded_rect_distance(0.5, 0.5, r, 20.0) > 0.0);
        assert!(rounded_rect_distance(20.0, 20.0, r, 20.0) <= 0.0);
    }
}
