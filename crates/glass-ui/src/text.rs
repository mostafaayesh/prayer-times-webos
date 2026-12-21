//! Text: bundled OFL fonts rasterised with `fontdue`, plus a glyph cache that packs
//! coverage bitmaps into a single-channel atlas.
//!
//! The atlas texture lives on the GPU (see [`crate::render::Renderer`]). This module
//! decides where each glyph goes and returns the pixels that must be uploaded.

use std::collections::HashMap;

use fontdue::{Font, FontSettings};

const FONT_REGULAR: &[u8] = include_bytes!("../assets/fonts/Barlow-Regular.ttf");
const FONT_MEDIUM: &[u8] = include_bytes!("../assets/fonts/Barlow-Medium.ttf");
const FONT_SEMIBOLD: &[u8] = include_bytes!("../assets/fonts/Barlow-SemiBold.ttf");
const FONT_BOLD: &[u8] = include_bytes!("../assets/fonts/Barlow-Bold.ttf");
const FONT_ARABIC: &[u8] = include_bytes!("../assets/fonts/Amiri-Regular.ttf");

/// Index of the Arabic fallback face inside [`Fonts`].
const FACE_ARABIC: usize = 4;

/// Font weight; each one maps to a bundled Barlow face.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Weight {
    /// Barlow Regular (400).
    #[default]
    Regular,
    /// Barlow Medium (500).
    Medium,
    /// Barlow SemiBold (600).
    SemiBold,
    /// Barlow Bold (700).
    Bold,
}

/// Size, weight and spacing of a run of text, in design pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TextStyle {
    /// Em size in design pixels.
    pub size: f32,
    /// Font weight.
    pub weight: Weight,
    /// Extra advance added after every glyph, in design pixels (letter-spacing).
    pub tracking: f32,
    /// Give digits one shared advance so changing numbers do not shift the text.
    pub tabular: bool,
}

impl TextStyle {
    /// Style with the given size and weight, no tracking and proportional digits.
    pub const fn new(size: f32, weight: Weight) -> Self {
        Self {
            size,
            weight,
            tracking: 0.0,
            tabular: false,
        }
    }

    /// The same style with `tracking` design pixels of letter-spacing.
    pub const fn with_tracking(self, tracking: f32) -> Self {
        Self { tracking, ..self }
    }

    /// The same style with tabular (fixed-advance) digits.
    pub const fn with_tabular_digits(self) -> Self {
        Self {
            tabular: true,
            ..self
        }
    }
}

/// One glyph placed on the baseline of a laid-out run.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlacedGlyph {
    /// Index of the bundled face that draws the glyph.
    pub face: usize,
    /// Glyph index within that face.
    pub index: u16,
    /// Pen position from the start of the run.
    pub x: f32,
}

/// Result of laying out a string.
#[derive(Clone, Debug, PartialEq)]
pub struct Layout {
    /// Glyphs in reading order.
    pub glyphs: Vec<PlacedGlyph>,
    /// Total advance width in design pixels.
    pub width: f32,
}

/// A rasterised glyph coverage bitmap, one byte per pixel, top row first.
#[derive(Clone, Debug, PartialEq)]
pub struct Bitmap {
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// Horizontal offset of the bitmap's left edge from the pen.
    pub left: f32,
    /// Distance from the baseline up to the bitmap's top edge.
    pub top: f32,
    /// Coverage values, `width * height` bytes.
    pub pixels: Vec<u8>,
}

/// The bundled faces: Barlow Regular, Medium, SemiBold and Bold, plus Amiri for Arabic.
pub struct Fonts {
    faces: Vec<Font>,
}

impl Fonts {
    /// Parse every bundled font.
    pub fn load() -> Result<Self, String> {
        let sources = [
            FONT_REGULAR,
            FONT_MEDIUM,
            FONT_SEMIBOLD,
            FONT_BOLD,
            FONT_ARABIC,
        ];
        let faces = sources
            .iter()
            .map(|bytes| {
                Font::from_bytes(*bytes, FontSettings::default())
                    .map_err(|err| format!("font parse failed: {err}"))
            })
            .collect::<Result<Vec<_>, _>>()?;
        Ok(Self { faces })
    }

    /// Face and glyph index for `c`. Characters missing from the Barlow face fall
    /// back to Amiri; if neither has them, the Barlow `.notdef` glyph is returned.
    pub fn glyph_face(&self, weight: Weight, c: char) -> (usize, u16) {
        let primary = weight_face(weight);
        let index = self.faces[primary].lookup_glyph_index(c);
        if index != 0 {
            return (primary, index);
        }
        let arabic = self.faces[FACE_ARABIC].lookup_glyph_index(c);
        if arabic != 0 {
            (FACE_ARABIC, arabic)
        } else {
            (primary, 0)
        }
    }

    /// Lay out `text` on one baseline, applying per-face kerning, the style's
    /// tracking and, when enabled, tabular digits.
    pub fn layout(&self, text: &str, style: &TextStyle) -> Layout {
        let mut glyphs = Vec::with_capacity(text.len());
        let mut pen = 0.0_f32;
        let mut previous: Option<(usize, u16)> = None;
        let digit_cell = style
            .tabular
            .then(|| self.digit_advance(style))
            .unwrap_or(0.0);
        for c in text.chars() {
            let (face, index) = self.glyph_face(style.weight, c);
            if let Some((_, prev_index)) = previous.filter(|(f, _)| *f == face) {
                pen += self.faces[face]
                    .horizontal_kern_indexed(prev_index, index, style.size)
                    .unwrap_or(0.0);
            }
            let advance = self.faces[face]
                .metrics_indexed(index, style.size)
                .advance_width;
            let (x, step) = if style.tabular && c.is_ascii_digit() {
                (pen + (digit_cell - advance) * 0.5, digit_cell)
            } else {
                (pen, advance)
            };
            glyphs.push(PlacedGlyph { face, index, x });
            pen += step + style.tracking;
            previous = Some((face, index));
        }
        if !glyphs.is_empty() {
            pen -= style.tracking;
        }
        Layout { glyphs, width: pen }
    }

    /// Advance of a digit cell for tabular figures: the advance of `0`.
    fn digit_advance(&self, style: &TextStyle) -> f32 {
        let (face, index) = self.glyph_face(style.weight, '0');
        self.faces[face]
            .metrics_indexed(index, style.size)
            .advance_width
    }

    /// Distance from the top of a line to its baseline.
    pub fn ascent(&self, style: &TextStyle) -> f32 {
        self.faces[weight_face(style.weight)]
            .horizontal_line_metrics(style.size)
            .map_or(style.size * 0.8, |m| m.ascent)
    }

    /// Height of one line of text.
    pub fn line_height(&self, style: &TextStyle) -> f32 {
        self.faces[weight_face(style.weight)]
            .horizontal_line_metrics(style.size)
            .map_or(style.size * 1.2, |m| m.new_line_size)
    }

    /// Advance width and line height of `text`.
    pub fn measure(&self, text: &str, style: &TextStyle) -> (f32, f32) {
        (self.layout(text, style).width, self.line_height(style))
    }

    /// Rasterise one glyph at `px` pixels per em.
    pub fn rasterize(&self, face: usize, index: u16, px: f32) -> Bitmap {
        let (metrics, pixels) = self.faces[face].rasterize_indexed(index, px);
        Bitmap {
            width: metrics.width as u32,
            height: metrics.height as u32,
            left: metrics.xmin as f32,
            top: (metrics.ymin + metrics.height as i32) as f32,
            pixels,
        }
    }
}

fn weight_face(weight: Weight) -> usize {
    match weight {
        Weight::Regular => 0,
        Weight::Medium => 1,
        Weight::SemiBold => 2,
        Weight::Bold => 3,
    }
}

/// Placement of a glyph inside the atlas, with its bearing from the pen.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Glyph {
    /// Atlas column of the bitmap's left edge.
    pub x: u32,
    /// Atlas row of the bitmap's top edge.
    pub y: u32,
    /// Bitmap width; `0` for glyphs with no ink (such as spaces).
    pub w: u32,
    /// Bitmap height; `0` for glyphs with no ink.
    pub h: u32,
    /// Horizontal offset of the bitmap from the pen.
    pub left: f32,
    /// Distance from the baseline up to the bitmap's top edge.
    pub top: f32,
}

/// Pixels that must be copied into the atlas texture at `(x, y)`.
#[derive(Clone, Debug, PartialEq)]
pub struct Upload {
    /// Atlas column.
    pub x: u32,
    /// Atlas row.
    pub y: u32,
    /// Width in pixels.
    pub w: u32,
    /// Height in pixels.
    pub h: u32,
    /// Coverage values, `w * h` bytes.
    pub pixels: Vec<u8>,
}

/// Glyph cache backed by a shelf-packed atlas of `size x size` pixels.
///
/// When the atlas fills up, it is cleared and glyphs are re-rasterised on demand.
/// Glyphs already drawn in the current frame keep their old coordinates, so a
/// reset can briefly show the wrong glyph for text drawn before it.
pub struct GlyphCache {
    size: u32,
    packer: ShelfPacker,
    glyphs: HashMap<(usize, u16, u32), Glyph>,
}

impl GlyphCache {
    /// Empty cache for an atlas of `size x size` pixels.
    pub fn new(size: u32) -> Self {
        Self {
            size,
            packer: ShelfPacker::new(size, size),
            glyphs: HashMap::new(),
        }
    }

    /// Atlas edge length in pixels.
    pub fn size(&self) -> u32 {
        self.size
    }

    /// Placement of a glyph, rasterising and packing it on first use. The returned
    /// [`Upload`] is `Some` only when the caller must copy new pixels to the atlas.
    pub fn get(
        &mut self,
        fonts: &Fonts,
        face: usize,
        index: u16,
        px: f32,
    ) -> Result<(Glyph, Option<Upload>), String> {
        let key = (face, index, (px * 16.0).round() as u32);
        if let Some(glyph) = self.glyphs.get(&key) {
            return Ok((*glyph, None));
        }
        let bitmap = fonts.rasterize(face, index, px);
        let (w, h) = (bitmap.width, bitmap.height);
        if w == 0 || h == 0 {
            let glyph = Glyph {
                x: 0,
                y: 0,
                w: 0,
                h: 0,
                left: bitmap.left,
                top: bitmap.top,
            };
            self.glyphs.insert(key, glyph);
            return Ok((glyph, None));
        }
        let (x, y) = match self.packer.alloc(w + 1, h + 1) {
            Some(at) => at,
            None => {
                self.reset();
                self.packer
                    .alloc(w + 1, h + 1)
                    .ok_or_else(|| "glyph larger than the atlas".to_string())?
            }
        };
        let glyph = Glyph {
            x,
            y,
            w,
            h,
            left: bitmap.left,
            top: bitmap.top,
        };
        self.glyphs.insert(key, glyph);
        Ok((
            glyph,
            Some(Upload {
                x,
                y,
                w,
                h,
                pixels: bitmap.pixels,
            }),
        ))
    }

    fn reset(&mut self) {
        self.glyphs.clear();
        self.packer = ShelfPacker::new(self.size, self.size);
    }
}

/// Left-to-right, top-to-bottom shelf packer.
#[derive(Clone, Debug, PartialEq)]
pub struct ShelfPacker {
    width: u32,
    height: u32,
    x: u32,
    y: u32,
    row: u32,
}

impl ShelfPacker {
    /// Packer for a `width x height` area.
    pub fn new(width: u32, height: u32) -> Self {
        Self {
            width,
            height,
            x: 0,
            y: 0,
            row: 0,
        }
    }

    /// Reserve a `w x h` block and return its top-left corner, or `None` when full.
    pub fn alloc(&mut self, w: u32, h: u32) -> Option<(u32, u32)> {
        if w > self.width || h > self.height {
            return None;
        }
        if self.x + w > self.width {
            self.x = 0;
            self.y += self.row;
            self.row = 0;
        }
        if self.y + h > self.height {
            return None;
        }
        let at = (self.x, self.y);
        self.x += w;
        self.row = self.row.max(h);
        Some(at)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fonts() -> Fonts {
        Fonts::load().expect("bundled fonts parse")
    }

    #[test]
    fn bundled_fonts_are_truetype() {
        for bytes in [
            FONT_REGULAR,
            FONT_MEDIUM,
            FONT_SEMIBOLD,
            FONT_BOLD,
            FONT_ARABIC,
        ] {
            assert_eq!(&bytes[..4], &[0x00, 0x01, 0x00, 0x00]);
        }
    }

    #[test]
    fn fonts_load_and_measure() {
        let fonts = fonts();
        let style = TextStyle::new(32.0, Weight::Regular);
        let (empty, _) = fonts.measure("", &style);
        let (short, height) = fonts.measure("Fajr", &style);
        let (long, _) = fonts.measure("Fajr Dhuhr Asr", &style);
        assert_eq!(empty, 0.0);
        assert!(short > 0.0 && height > 0.0);
        assert!(long > short);
        assert!(fonts.ascent(&style) > 0.0);
    }

    #[test]
    fn layout_places_glyphs_in_order() {
        let fonts = fonts();
        let style = TextStyle::new(24.0, Weight::Medium);
        let layout = fonts.layout("abc", &style);
        assert_eq!(layout.glyphs.len(), 3);
        assert_eq!(layout.glyphs[0].x, 0.0);
        assert!(layout.glyphs[1].x > layout.glyphs[0].x);
        assert!(layout.width > layout.glyphs[2].x);
    }

    #[test]
    fn tracking_widens_each_gap_but_not_the_end() {
        let fonts = fonts();
        let plain = TextStyle::new(20.0, Weight::Medium);
        let spaced = plain.with_tracking(4.0);
        let (base, _) = fonts.measure("ATHAN", &plain);
        let (wide, _) = fonts.measure("ATHAN", &spaced);
        assert!((wide - base - 4.0 * 4.0).abs() < 0.01);
    }

    #[test]
    fn tabular_digits_share_one_advance() {
        let fonts = fonts();
        let style = TextStyle::new(112.0, Weight::SemiBold).with_tabular_digits();
        let (ones, _) = fonts.measure("1111", &style);
        let (eights, _) = fonts.measure("8888", &style);
        assert!((ones - eights).abs() < 0.01);
        let prop = TextStyle::new(112.0, Weight::SemiBold);
        assert!(fonts.measure("8", &prop).0 > 0.0);
    }

    #[test]
    fn arabic_falls_back_to_amiri() {
        let fonts = fonts();
        let (face, index) = fonts.glyph_face(Weight::Regular, '\u{0627}');
        assert_eq!(face, FACE_ARABIC);
        assert_ne!(index, 0);
        let (latin_face, _) = fonts.glyph_face(Weight::Bold, 'A');
        assert_eq!(latin_face, 3);
    }

    #[test]
    fn rasterised_glyph_has_matching_pixel_count() {
        let fonts = fonts();
        let (face, index) = fonts.glyph_face(Weight::Regular, 'A');
        let bitmap = fonts.rasterize(face, index, 32.0);
        assert!(bitmap.width > 0 && bitmap.height > 0);
        assert_eq!(bitmap.pixels.len(), (bitmap.width * bitmap.height) as usize);
    }

    #[test]
    fn cache_reuses_glyphs_and_uploads_once() {
        let fonts = fonts();
        let mut cache = GlyphCache::new(256);
        let (face, index) = fonts.glyph_face(Weight::Regular, 'F');
        let (first, upload) = cache.get(&fonts, face, index, 32.0).expect("glyph");
        assert!(upload.is_some());
        let (second, again) = cache.get(&fonts, face, index, 32.0).expect("glyph");
        assert!(again.is_none());
        assert_eq!(first, second);
    }

    #[test]
    fn cache_resets_when_full() {
        let fonts = fonts();
        let mut cache = GlyphCache::new(64);
        let (face, index) = fonts.glyph_face(Weight::Regular, 'W');
        let mut uploads = 0;
        for px in [40.0, 41.0, 42.0, 43.0, 44.0, 45.0] {
            if cache
                .get(&fonts, face, index, px)
                .expect("glyph")
                .1
                .is_some()
            {
                uploads += 1;
            }
        }
        assert_eq!(uploads, 6);
    }

    #[test]
    fn shelf_packer_wraps_rows_and_reports_full() {
        let mut packer = ShelfPacker::new(10, 10);
        assert_eq!(packer.alloc(6, 4), Some((0, 0)));
        assert_eq!(packer.alloc(6, 3), Some((0, 4)));
        assert_eq!(packer.alloc(4, 2), Some((6, 4)));
        assert_eq!(packer.alloc(11, 1), None);
        assert_eq!(packer.alloc(10, 10), None);
    }
}
