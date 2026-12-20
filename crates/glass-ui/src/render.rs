//! GLES2 renderer for the liquid-glass look.
//!
//! Every GL entry point is resolved at start-up through
//! [`GlContext::proc_address`], so the binary links no `libGLESv2`. Draws are
//! issued immediately in call order, which gives layering for free: draw the
//! backdrop, then panels, then the text that sits on them.
//!
//! The shaders are GLSL ES 1.00 (`#version 100`):
//! - one SDF program for fills, strokes and soft shadows,
//! - one panel program for glass (fill, border, top highlight, sheen, spotlight),
//! - one fullscreen program for the navy/aurora backdrop,
//! - one text program that samples the alpha-only glyph atlas.
//!
//! The renderer assumes the GL context is current on the calling thread.

use std::f32::consts::TAU;
use std::ffi::{c_void, CString};
use std::mem;
use std::ptr;

use webos_wayland::GlContext;

use crate::geometry::Rect;
use crate::text::{Fonts, Glyph, GlyphCache, TextStyle, Upload};
use crate::theme::{Color, Shadow, Theme, AURORA_PERIODS, SPOTLIGHT_RADIUS};

/// Logical width of the design space.
pub const DESIGN_WIDTH: f32 = 1920.0;
/// Logical height of the design space.
pub const DESIGN_HEIGHT: f32 = 1080.0;

const ATLAS_SIZE: u32 = 1024;
const UV_NONE: [f32; 4] = [0.0; 4];

const GL_TRIANGLES: u32 = 0x0004;
const GL_ARRAY_BUFFER: u32 = 0x8892;
const GL_STREAM_DRAW: u32 = 0x88E0;
const GL_FLOAT: u32 = 0x1406;
const GL_UNSIGNED_BYTE: u32 = 0x1401;
const GL_VERTEX_SHADER: u32 = 0x8B31;
const GL_FRAGMENT_SHADER: u32 = 0x8B30;
const GL_COMPILE_STATUS: u32 = 0x8B81;
const GL_LINK_STATUS: u32 = 0x8B82;
const GL_TEXTURE_2D: u32 = 0x0DE1;
const GL_TEXTURE0: u32 = 0x84C0;
const GL_TEXTURE_MIN_FILTER: u32 = 0x2801;
const GL_TEXTURE_MAG_FILTER: u32 = 0x2800;
const GL_TEXTURE_WRAP_S: u32 = 0x2802;
const GL_TEXTURE_WRAP_T: u32 = 0x2803;
const GL_LINEAR: i32 = 0x2601;
const GL_CLAMP_TO_EDGE: i32 = 0x812F;
const GL_ALPHA: u32 = 0x1906;
const GL_UNPACK_ALIGNMENT: u32 = 0x0CF5;
const GL_BLEND: u32 = 0x0BE2;
const GL_SRC_ALPHA: u32 = 0x0302;
const GL_ONE_MINUS_SRC_ALPHA: u32 = 0x0303;
const GL_COLOR_BUFFER_BIT: u32 = 0x4000;

pub(crate) type Vertex = [f32; 4];

type GlU32 = unsafe extern "C" fn(u32);
type GlU32x2 = unsafe extern "C" fn(u32, u32);
type GlCreateShader = unsafe extern "C" fn(u32) -> u32;
type GlCreateProgram = unsafe extern "C" fn() -> u32;
type GlShaderSource = unsafe extern "C" fn(u32, i32, *const *const u8, *const i32);
type GlGetIv = unsafe extern "C" fn(u32, u32, *mut i32);
type GlInfoLog = unsafe extern "C" fn(u32, i32, *mut i32, *mut u8);
type GlBindAttribLocation = unsafe extern "C" fn(u32, u32, *const u8);
type GlGetUniformLocation = unsafe extern "C" fn(u32, *const u8) -> i32;
type GlUniform1i = unsafe extern "C" fn(i32, i32);
type GlUniform1f = unsafe extern "C" fn(i32, f32);
type GlUniform2f = unsafe extern "C" fn(i32, f32, f32);
type GlUniform3f = unsafe extern "C" fn(i32, f32, f32, f32);
type GlUniform4f = unsafe extern "C" fn(i32, f32, f32, f32, f32);
type GlGenIds = unsafe extern "C" fn(i32, *mut u32);
type GlBufferData = unsafe extern "C" fn(u32, isize, *const c_void, u32);
type GlVertexAttribPointer = unsafe extern "C" fn(u32, i32, u32, u8, i32, *const c_void);
type GlTexImage2D = unsafe extern "C" fn(u32, i32, i32, i32, i32, i32, u32, u32, *const c_void);
type GlTexParameteri = unsafe extern "C" fn(u32, u32, i32);
type GlPixelStorei = unsafe extern "C" fn(u32, i32);
type GlViewport = unsafe extern "C" fn(i32, i32, i32, i32);
type GlClearColor = unsafe extern "C" fn(f32, f32, f32, f32);
type GlDrawArrays = unsafe extern "C" fn(u32, i32, i32);

macro_rules! gl_table {
    ($($field:ident: $ty:ty = $sym:literal,)*) => {
        struct Gl {
            $($field: $ty,)*
        }

        impl Gl {
            fn load(
                loader: &dyn Fn(&str) -> Result<*mut c_void, String>,
            ) -> Result<Self, String> {
                Ok(Self {
                    $($field: load_proc(loader, $sym)?,)*
                })
            }
        }
    };
}

gl_table! {
    create_shader: GlCreateShader = "glCreateShader",
    shader_source: GlShaderSource = "glShaderSource",
    compile_shader: GlU32 = "glCompileShader",
    get_shaderiv: GlGetIv = "glGetShaderiv",
    get_shader_info_log: GlInfoLog = "glGetShaderInfoLog",
    create_program: GlCreateProgram = "glCreateProgram",
    attach_shader: GlU32x2 = "glAttachShader",
    bind_attrib_location: GlBindAttribLocation = "glBindAttribLocation",
    link_program: GlU32 = "glLinkProgram",
    get_programiv: GlGetIv = "glGetProgramiv",
    get_program_info_log: GlInfoLog = "glGetProgramInfoLog",
    use_program: GlU32 = "glUseProgram",
    get_uniform_location: GlGetUniformLocation = "glGetUniformLocation",
    uniform1i: GlUniform1i = "glUniform1i",
    uniform1f: GlUniform1f = "glUniform1f",
    uniform2f: GlUniform2f = "glUniform2f",
    uniform3f: GlUniform3f = "glUniform3f",
    uniform4f: GlUniform4f = "glUniform4f",
    gen_buffers: GlGenIds = "glGenBuffers",
    bind_buffer: GlU32x2 = "glBindBuffer",
    buffer_data: GlBufferData = "glBufferData",
    vertex_attrib_pointer: GlVertexAttribPointer = "glVertexAttribPointer",
    enable_vertex_attrib_array: GlU32 = "glEnableVertexAttribArray",
    gen_textures: GlGenIds = "glGenTextures",
    bind_texture: GlU32x2 = "glBindTexture",
    tex_image_2d: GlTexImage2D = "glTexImage2D",
    tex_sub_image_2d: GlTexImage2D = "glTexSubImage2D",
    tex_parameteri: GlTexParameteri = "glTexParameteri",
    active_texture: GlU32 = "glActiveTexture",
    pixel_storei: GlPixelStorei = "glPixelStorei",
    enable: GlU32 = "glEnable",
    blend_func: GlU32x2 = "glBlendFunc",
    viewport: GlViewport = "glViewport",
    clear_color: GlClearColor = "glClearColor",
    clear: GlU32 = "glClear",
    draw_arrays: GlDrawArrays = "glDrawArrays",
}

fn load_proc<T: Copy>(
    loader: &dyn Fn(&str) -> Result<*mut c_void, String>,
    name: &str,
) -> Result<T, String> {
    let pointer = loader(name).map_err(|err| format!("{name}: {err}"))?;
    if mem::size_of::<T>() != mem::size_of::<*mut c_void>() {
        return Err(format!("{name}: function pointer size mismatch"));
    }
    // SAFETY: `T` is a GL entry point type with pointer size, and `pointer` is the
    // address EGL returned for `name`.
    Ok(unsafe { mem::transmute_copy::<*mut c_void, T>(&pointer) })
}

/// Fill, stroke and fragment colour for one primitive: rect, radius, color, stroke
/// width (0 = fill), blur (0 = hard edge).
const VERTEX_SHADER: &str = r#"#version 100
attribute vec2 a_pos;
attribute vec2 a_uv;
uniform vec2 u_design;
varying vec2 v_pos;
varying vec2 v_uv;
void main() {
    v_pos = a_pos;
    v_uv = a_uv;
    vec2 ndc = a_pos / u_design * 2.0 - 1.0;
    gl_Position = vec4(ndc.x, -ndc.y, 0.0, 1.0);
}
"#;

const FRAGMENT_PRELUDE: &str = r#"#version 100
#ifdef GL_FRAGMENT_PRECISION_HIGH
precision highp float;
#else
precision mediump float;
#endif
"#;

const SDF_FRAGMENT: &str = r#"
uniform vec4 u_rect;
uniform float u_radius;
uniform vec4 u_color;
uniform float u_stroke;
uniform float u_blur;
uniform float u_alpha;
varying vec2 v_pos;

float sd_round_box(vec2 p, vec2 half_size, float r) {
    vec2 q = abs(p) - half_size + vec2(r);
    return min(max(q.x, q.y), 0.0) + length(max(q, vec2(0.0))) - r;
}

void main() {
    vec2 half_size = u_rect.zw * 0.5;
    vec2 center = u_rect.xy + half_size;
    float d = sd_round_box(v_pos - center, half_size, u_radius);
    float cover;
    if (u_blur > 0.0) {
        cover = clamp(d + 0.5, 0.0, 1.0) * (1.0 - smoothstep(0.0, u_blur, d));
    } else if (u_stroke > 0.0) {
        cover = clamp(0.5 - (abs(d + u_stroke * 0.5) - u_stroke * 0.5), 0.0, 1.0);
    } else {
        cover = clamp(0.5 - d, 0.0, 1.0);
    }
    gl_FragColor = vec4(u_color.rgb, u_color.a * cover * u_alpha);
}
"#;

const PANEL_FRAGMENT: &str = r#"
uniform vec4 u_rect;
uniform float u_radius;
uniform vec4 u_fill;
uniform vec4 u_border;
uniform float u_highlight;
uniform float u_sheen;
uniform vec3 u_spot;
uniform float u_alpha;
varying vec2 v_pos;

float sd_round_box(vec2 p, vec2 half_size, float r) {
    vec2 q = abs(p) - half_size + vec2(r);
    return min(max(q.x, q.y), 0.0) + length(max(q, vec2(0.0))) - r;
}

vec4 over(vec4 dst, vec4 src) {
    float a = src.a + dst.a * (1.0 - src.a);
    vec3 c = (src.rgb * src.a + dst.rgb * dst.a * (1.0 - src.a)) / max(a, 0.0001);
    return vec4(c, a);
}

void main() {
    vec2 half_size = u_rect.zw * 0.5;
    vec2 center = u_rect.xy + half_size;
    vec2 p = v_pos;
    float d = sd_round_box(p - center, half_size, u_radius);
    float cover = clamp(0.5 - d, 0.0, 1.0);
    if (cover <= 0.0) {
        discard;
    }
    float edge = 1.0 - smoothstep(0.0, 1.0, abs(d + 0.5) - 0.5);
    vec4 col = over(u_fill, vec4(u_border.rgb, u_border.a * edge));
    float top = 1.0 - smoothstep(0.0, 1.5, p.y - u_rect.y);
    col = over(col, vec4(1.0, 1.0, 1.0, u_highlight * top));
    if (u_sheen > 0.0) {
        float s = (p.x - u_rect.x) / u_rect.z * 0.6 + (p.y - u_rect.y) / u_rect.w * 0.4;
        float c = mix(-0.35, 1.35, u_sheen);
        float band = 1.0 - smoothstep(0.0, 0.15, abs(s - c));
        col = over(col, vec4(1.0, 1.0, 1.0, 0.09 * band));
    }
    if (u_spot.z > 0.0) {
        float g = 1.0 - smoothstep(0.0, u_spot.z, length(p - u_spot.xy));
        col = over(col, vec4(1.0, 1.0, 1.0, 0.09 * g));
    }
    gl_FragColor = vec4(col.rgb, col.a * cover * u_alpha);
}
"#;

const BACKGROUND_FRAGMENT: &str = r#"
uniform vec2 u_design;
uniform float u_time;
uniform vec4 u_navy;
uniform vec4 u_canvas;
uniform vec4 u_cyan;
uniform vec4 u_amber;
uniform vec4 u_violet;
uniform vec3 u_speed;
varying vec2 v_pos;

float blob(vec2 p, vec2 c, float radius) {
    float w = 1.0 - smoothstep(0.0, radius, length(p - c));
    return w * w;
}

void main() {
    vec2 p = v_pos;
    vec2 uv = p / u_design;
    float top_glow = 1.0 - smoothstep(0.0, 0.85, length((uv - vec2(0.5, 0.0)) * vec2(1.0, 1.3)));
    vec3 col = mix(u_canvas.rgb, u_navy.rgb, top_glow);
    vec2 cyan_c = vec2(420.0, 300.0) + vec2(180.0, 70.0) * vec2(sin(u_time * u_speed.x), cos(u_time * u_speed.x * 0.7));
    vec2 amber_c = vec2(1500.0, 720.0) + vec2(160.0, 90.0) * vec2(cos(u_time * u_speed.y), sin(u_time * u_speed.y * 1.3));
    vec2 violet_c = vec2(1000.0, 200.0) + vec2(200.0, 60.0) * vec2(sin(u_time * u_speed.z * 0.9), cos(u_time * u_speed.z));
    col = mix(col, u_cyan.rgb, blob(p, cyan_c, 760.0) * u_cyan.a);
    col = mix(col, u_amber.rgb, blob(p, amber_c, 700.0) * u_amber.a);
    col = mix(col, u_violet.rgb, blob(p, violet_c, 820.0) * u_violet.a);
    gl_FragColor = vec4(col, 1.0);
}
"#;

const TEXT_FRAGMENT: &str = r#"
uniform vec2 u_design;
uniform sampler2D u_atlas;
uniform vec4 u_color;
uniform float u_alpha;
varying vec2 v_uv;

void main() {
    float a = texture2D(u_atlas, v_uv).a;
    gl_FragColor = vec4(u_color.rgb, u_color.a * a * u_alpha);
}
"#;

fn fragment_source(body: &str) -> String {
    format!("{FRAGMENT_PRELUDE}{body}")
}

/// Which glass material a panel uses.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum GlassVariant {
    /// Light glass (`.glass`).
    #[default]
    Glass,
    /// Dark, denser glass (`.glass-deep`).
    Deep,
}

/// Per-panel options for [`Renderer::panel`].
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PanelStyle {
    /// Glass or deep glass.
    pub variant: GlassVariant,
    /// Sheen sweep progress in `0..=1`; `0` draws no sheen.
    pub sheen: f32,
    /// Spotlight centre in rect-local `0..=1` coordinates, or `None`.
    pub spotlight: Option<(f32, f32)>,
}

struct Program {
    id: u32,
    uniforms: Vec<(&'static str, i32)>,
}

impl Program {
    fn loc(&self, name: &str) -> i32 {
        self.uniforms
            .iter()
            .find(|entry| entry.0 == name)
            .map_or(-1, |entry| entry.1)
    }
}

/// GLES2 2D renderer. Create one per GL context and call it from the frame loop.
pub struct Renderer {
    gl: Gl,
    fonts: Fonts,
    cache: GlyphCache,
    theme: Theme,
    width: i32,
    height: i32,
    opacity: f32,
    buffer: u32,
    atlas: u32,
    background: Program,
    sdf: Program,
    panel: Program,
    text: Program,
}

impl Renderer {
    /// Load GL entry points, compile the shaders, and create the glyph atlas.
    ///
    /// `width` and `height` are the drawable size in pixels; the design space is
    /// always [`DESIGN_WIDTH`] x [`DESIGN_HEIGHT`].
    pub fn new(gl: &GlContext<'_>, width: i32, height: i32) -> Result<Self, String> {
        Self::new_with(
            &|name| gl.proc_address(name).map_err(|error| error.to_string()),
            width,
            height,
        )
    }

    /// Like [`Renderer::new`], but resolves GL entry points through any loader (for
    /// example an offscreen EGL context in a host preview tool).
    pub fn new_with(
        loader: &dyn Fn(&str) -> Result<*mut c_void, String>,
        width: i32,
        height: i32,
    ) -> Result<Self, String> {
        let table = Gl::load(loader)?;
        let fonts = Fonts::load()?;
        let vertex = compile(&table, GL_VERTEX_SHADER, VERTEX_SHADER)?;
        let background = link(
            &table,
            vertex,
            &fragment_source(BACKGROUND_FRAGMENT),
            &[
                "u_design", "u_time", "u_navy", "u_canvas", "u_cyan", "u_amber", "u_violet",
                "u_speed",
            ],
        )?;
        let sdf = link(
            &table,
            vertex,
            &fragment_source(SDF_FRAGMENT),
            &[
                "u_design", "u_rect", "u_radius", "u_color", "u_stroke", "u_blur", "u_alpha",
            ],
        )?;
        let panel = link(
            &table,
            vertex,
            &fragment_source(PANEL_FRAGMENT),
            &[
                "u_design",
                "u_rect",
                "u_radius",
                "u_fill",
                "u_border",
                "u_highlight",
                "u_sheen",
                "u_spot",
                "u_alpha",
            ],
        )?;
        let text = link(
            &table,
            vertex,
            &fragment_source(TEXT_FRAGMENT),
            &["u_design", "u_atlas", "u_color", "u_alpha"],
        )?;

        let mut buffer = 0;
        let mut atlas = 0;
        // SAFETY: the context is current (the caller owns it) and every pointer passed
        // here is a valid out-parameter or a null upload for an uninitialised texture.
        unsafe {
            (table.gen_buffers)(1, &mut buffer);
            (table.enable_vertex_attrib_array)(0);
            (table.enable_vertex_attrib_array)(1);
            (table.gen_textures)(1, &mut atlas);
            (table.bind_texture)(GL_TEXTURE_2D, atlas);
            (table.tex_parameteri)(GL_TEXTURE_2D, GL_TEXTURE_MIN_FILTER, GL_LINEAR);
            (table.tex_parameteri)(GL_TEXTURE_2D, GL_TEXTURE_MAG_FILTER, GL_LINEAR);
            (table.tex_parameteri)(GL_TEXTURE_2D, GL_TEXTURE_WRAP_S, GL_CLAMP_TO_EDGE);
            (table.tex_parameteri)(GL_TEXTURE_2D, GL_TEXTURE_WRAP_T, GL_CLAMP_TO_EDGE);
            (table.pixel_storei)(GL_UNPACK_ALIGNMENT, 1);
            (table.tex_image_2d)(
                GL_TEXTURE_2D,
                0,
                GL_ALPHA as i32,
                ATLAS_SIZE as i32,
                ATLAS_SIZE as i32,
                0,
                GL_ALPHA,
                GL_UNSIGNED_BYTE,
                ptr::null(),
            );
            (table.enable)(GL_BLEND);
            (table.blend_func)(GL_SRC_ALPHA, GL_ONE_MINUS_SRC_ALPHA);
        }

        Ok(Self {
            gl: table,
            fonts,
            cache: GlyphCache::new(ATLAS_SIZE),
            theme: Theme::default(),
            width,
            height,
            opacity: 1.0,
            buffer,
            atlas,
            background,
            sdf,
            panel,
            text,
        })
    }

    /// Change the drawable size in pixels.
    pub fn resize(&mut self, width: i32, height: i32) {
        self.width = width;
        self.height = height;
    }

    /// The theme used for panels and the backdrop.
    pub fn theme(&self) -> &Theme {
        &self.theme
    }

    /// Replace the theme used for panels and the backdrop.
    pub fn set_theme(&mut self, theme: Theme) {
        self.theme = theme;
    }

    /// Global opacity multiplied into every subsequent draw (`0..=1`).
    pub fn opacity(&self) -> f32 {
        self.opacity
    }

    /// Set the global opacity for subsequent draws.
    pub fn set_opacity(&mut self, opacity: f32) {
        self.opacity = opacity.clamp(0.0, 1.0);
    }

    /// Clear the frame and draw the animated navy and aurora backdrop.
    /// `time_secs` drives the slow drift of the three aurora blobs.
    pub fn begin_frame(&mut self, time_secs: f32) {
        self.opacity = 1.0;
        let canvas = self.theme.canvas;
        // SAFETY: plain GL state calls on the current context.
        unsafe {
            (self.gl.viewport)(0, 0, self.width, self.height);
            (self.gl.clear_color)(canvas.r, canvas.g, canvas.b, 1.0);
            (self.gl.clear)(GL_COLOR_BUFFER_BIT);
        }
        let theme = self.theme;
        let speed = AURORA_PERIODS.map(|period| TAU / period);
        let prog = &self.background;
        self.begin(prog);
        self.set_f(prog, "u_time", time_secs);
        self.set_v4(prog, "u_navy", theme.navy.to_array());
        self.set_v4(prog, "u_canvas", theme.canvas.to_array());
        self.set_v4(prog, "u_cyan", theme.aurora_cyan.to_array());
        self.set_v4(prog, "u_amber", theme.aurora_amber.to_array());
        self.set_v4(prog, "u_violet", theme.aurora_violet.to_array());
        self.set_v3(prog, "u_speed", speed);
        self.submit(&quad(
            Rect::new(0.0, 0.0, DESIGN_WIDTH, DESIGN_HEIGHT),
            UV_NONE,
        ));
    }

    /// Draw a glass panel: soft shadow, translucent fill, 1 px border, inset top
    /// highlight, optional sheen and spotlight.
    pub fn panel(&mut self, rect: Rect, radius: f32, style: PanelStyle) {
        let tokens = match style.variant {
            GlassVariant::Glass => self.theme.glass,
            GlassVariant::Deep => self.theme.glass_deep,
        };
        let Shadow {
            offset_y,
            blur,
            color,
        } = tokens.shadow;
        if blur > 0.0 && color.a > 0.0 {
            let shape = Rect::new(rect.x, rect.y + offset_y, rect.w, rect.h);
            self.sdf_shape(shape, radius, color, 0.0, blur);
        }
        let (sx, sy, sr) = match style.spotlight {
            Some((fx, fy)) => (rect.x + fx * rect.w, rect.y + fy * rect.h, SPOTLIGHT_RADIUS),
            None => (0.0, 0.0, 0.0),
        };
        let prog = &self.panel;
        self.begin(prog);
        self.set_v4(prog, "u_rect", [rect.x, rect.y, rect.w, rect.h]);
        self.set_f(prog, "u_radius", clamp_radius(rect, radius));
        self.set_v4(prog, "u_fill", tokens.fill.to_array());
        self.set_v4(prog, "u_border", tokens.border.to_array());
        self.set_f(prog, "u_highlight", tokens.highlight.a);
        self.set_f(prog, "u_sheen", style.sheen.clamp(0.0, 1.0));
        self.set_v3(prog, "u_spot", [sx, sy, sr]);
        self.set_f(prog, "u_alpha", self.opacity);
        self.submit(&quad(rect.inflate(1.0), UV_NONE));
    }

    /// Fill a rectangle with a solid colour.
    pub fn fill_rect(&mut self, rect: Rect, color: Color) {
        self.sdf_shape(rect, 0.0, color, 0.0, 0.0);
    }

    /// Fill a rounded rectangle with a solid colour.
    pub fn fill_rounded(&mut self, rect: Rect, radius: f32, color: Color) {
        self.sdf_shape(rect, radius, color, 0.0, 0.0);
    }

    /// Stroke a rounded rectangle. The stroke is centred on the rectangle's edge.
    pub fn stroke_rounded(&mut self, rect: Rect, radius: f32, width: f32, color: Color) {
        let half = width * 0.5;
        let shape = rect.inflate(half);
        self.sdf_shape(shape, radius + half, color, width, 0.0);
    }

    /// Draw `text` with its top-left at `(x, y)`. Returns the advance width.
    pub fn text(&mut self, x: f32, y: f32, text: &str, style: &TextStyle, color: Color) -> f32 {
        let layout = self.fonts.layout(text, style);
        let baseline = (y + self.fonts.ascent(style)).round();
        let mut verts = Vec::with_capacity(layout.glyphs.len() * 6);
        for placed in &layout.glyphs {
            let Some(glyph) = self.glyph(placed.face, placed.index, style.size) else {
                continue;
            };
            if glyph.w == 0 || glyph.h == 0 {
                continue;
            }
            let gx = (x + placed.x).round() + glyph.left;
            let gy = baseline - glyph.top;
            let rect = Rect::new(gx, gy, glyph.w as f32, glyph.h as f32);
            verts.extend_from_slice(&quad(rect, atlas_uv(glyph)));
        }
        if !verts.is_empty() {
            let prog = &self.text;
            self.begin(prog);
            self.set_i(prog, "u_atlas", 0);
            self.set_v4(prog, "u_color", color.to_array());
            self.set_f(prog, "u_alpha", self.opacity);
            // SAFETY: binds the atlas on unit 0 on the current context.
            unsafe {
                (self.gl.active_texture)(GL_TEXTURE0);
                (self.gl.bind_texture)(GL_TEXTURE_2D, self.atlas);
            }
            self.submit(&verts);
        }
        layout.width
    }

    /// Draw `text` centred in `rect`, both horizontally and vertically.
    pub fn text_centered(&mut self, rect: Rect, text: &str, style: &TextStyle, color: Color) {
        let (w, h) = self.measure_text(text, style);
        self.text(
            rect.x + (rect.w - w) * 0.5,
            rect.y + (rect.h - h) * 0.5,
            text,
            style,
            color,
        );
    }

    /// Draw `text` right-aligned to `rect`'s right edge and centred vertically.
    pub fn text_right(&mut self, rect: Rect, text: &str, style: &TextStyle, color: Color) {
        let (w, h) = self.measure_text(text, style);
        self.text(
            rect.right() - w,
            rect.y + (rect.h - h) * 0.5,
            text,
            style,
            color,
        );
    }

    /// Advance width and line height of `text` at `style`.
    pub fn measure_text(&self, text: &str, style: &TextStyle) -> (f32, f32) {
        self.fonts.measure(text, style)
    }

    /// End the frame. Draws are issued immediately, so there is no pending geometry
    /// to flush; call `GlContext::swap_buffers` afterwards. Resets the global opacity.
    pub fn finish_frame(&mut self) {
        self.opacity = 1.0;
    }

    fn sdf_shape(&self, shape: Rect, radius: f32, color: Color, stroke: f32, blur: f32) {
        let margin = if blur > 0.0 { blur } else { 1.0 };
        let prog = &self.sdf;
        self.begin(prog);
        self.set_v4(prog, "u_rect", [shape.x, shape.y, shape.w, shape.h]);
        self.set_f(prog, "u_radius", clamp_radius(shape, radius));
        self.set_v4(prog, "u_color", color.to_array());
        self.set_f(prog, "u_stroke", stroke);
        self.set_f(prog, "u_blur", blur);
        self.set_f(prog, "u_alpha", self.opacity);
        self.submit(&quad(shape.inflate(margin), UV_NONE));
    }

    fn glyph(&mut self, face: usize, index: u16, size: f32) -> Option<Glyph> {
        match self.cache.get(&self.fonts, face, index, size) {
            Ok((glyph, upload)) => {
                if let Some(upload) = upload {
                    self.upload_glyph(&upload);
                }
                Some(glyph)
            }
            Err(_) => None,
        }
    }

    fn upload_glyph(&self, upload: &Upload) {
        // SAFETY: `pixels` holds `w * h` bytes and the rectangle lies inside the
        // atlas, which the cache allocated; the texture is bound to the current context.
        unsafe {
            (self.gl.pixel_storei)(GL_UNPACK_ALIGNMENT, 1);
            (self.gl.bind_texture)(GL_TEXTURE_2D, self.atlas);
            (self.gl.tex_sub_image_2d)(
                GL_TEXTURE_2D,
                0,
                upload.x as i32,
                upload.y as i32,
                upload.w as i32,
                upload.h as i32,
                GL_ALPHA,
                GL_UNSIGNED_BYTE,
                upload.pixels.as_ptr().cast(),
            );
        }
    }

    fn begin(&self, prog: &Program) {
        // SAFETY: `prog.id` is a program linked by this renderer.
        unsafe { (self.gl.use_program)(prog.id) };
        self.set_v2(prog, "u_design", [DESIGN_WIDTH, DESIGN_HEIGHT]);
    }

    fn submit(&self, verts: &[Vertex]) {
        let bytes = vertex_bytes(verts);
        // SAFETY: the buffer is bound before upload; attribute 0 is position and
        // attribute 1 is UV, both `vec2` floats at offsets 0 and 8 of a 16-byte stride.
        unsafe {
            (self.gl.bind_buffer)(GL_ARRAY_BUFFER, self.buffer);
            (self.gl.buffer_data)(
                GL_ARRAY_BUFFER,
                bytes.len() as isize,
                bytes.as_ptr().cast(),
                GL_STREAM_DRAW,
            );
            (self.gl.vertex_attrib_pointer)(0, 2, GL_FLOAT, 0, 16, ptr::null());
            (self.gl.vertex_attrib_pointer)(1, 2, GL_FLOAT, 0, 16, 8usize as *const c_void);
            (self.gl.draw_arrays)(GL_TRIANGLES, 0, verts.len() as i32);
        }
    }

    fn set_f(&self, prog: &Program, name: &str, v: f32) {
        // SAFETY: `prog` is the program bound by `begin`; a -1 location is ignored by GL.
        unsafe { (self.gl.uniform1f)(prog.loc(name), v) };
    }

    fn set_i(&self, prog: &Program, name: &str, v: i32) {
        // SAFETY: see `set_f`.
        unsafe { (self.gl.uniform1i)(prog.loc(name), v) };
    }

    fn set_v2(&self, prog: &Program, name: &str, v: [f32; 2]) {
        // SAFETY: see `set_f`.
        unsafe { (self.gl.uniform2f)(prog.loc(name), v[0], v[1]) };
    }

    fn set_v3(&self, prog: &Program, name: &str, v: [f32; 3]) {
        // SAFETY: see `set_f`.
        unsafe { (self.gl.uniform3f)(prog.loc(name), v[0], v[1], v[2]) };
    }

    fn set_v4(&self, prog: &Program, name: &str, v: [f32; 4]) {
        // SAFETY: see `set_f`.
        unsafe { (self.gl.uniform4f)(prog.loc(name), v[0], v[1], v[2], v[3]) };
    }
}

fn clamp_radius(rect: Rect, radius: f32) -> f32 {
    radius.clamp(0.0, rect.w.min(rect.h) * 0.5)
}

fn atlas_uv(glyph: Glyph) -> [f32; 4] {
    let size = ATLAS_SIZE as f32;
    [
        glyph.x as f32 / size,
        glyph.y as f32 / size,
        (glyph.x + glyph.w) as f32 / size,
        (glyph.y + glyph.h) as f32 / size,
    ]
}

/// Two triangles covering `rect`, with UVs interpolated from `uv`
/// (`[u0, v0, u1, v1]` for the top-left and bottom-right corners).
pub(crate) fn quad(rect: Rect, uv: [f32; 4]) -> [Vertex; 6] {
    let (x0, y0, x1, y1) = (rect.x, rect.y, rect.right(), rect.bottom());
    let [u0, v0, u1, v1] = uv;
    [
        [x0, y0, u0, v0],
        [x1, y0, u1, v0],
        [x1, y1, u1, v1],
        [x0, y0, u0, v0],
        [x1, y1, u1, v1],
        [x0, y1, u0, v1],
    ]
}

fn vertex_bytes(verts: &[Vertex]) -> &[u8] {
    // SAFETY: `Vertex` is `[f32; 4]`, so the slice is contiguous, padding-free floats.
    unsafe { std::slice::from_raw_parts(verts.as_ptr().cast::<u8>(), mem::size_of_val(verts)) }
}

fn info_log(log: GlInfoLog, id: u32) -> String {
    let mut buf = [0u8; 512];
    let mut written = 0i32;
    // SAFETY: `buf` is valid for `buf.len()` bytes and `written` is a valid out-parameter.
    unsafe { log(id, buf.len() as i32, &mut written, buf.as_mut_ptr()) };
    String::from_utf8_lossy(&buf[..written.max(0) as usize]).into_owned()
}

fn compile(gl: &Gl, kind: u32, source: &str) -> Result<u32, String> {
    let ptr = source.as_ptr();
    let len = source.len() as i32;
    let mut ok = 0;
    // SAFETY: `source` outlives the call and `len` is its byte length, so the
    // non-NUL-terminated source is read exactly once.
    unsafe {
        let shader = (gl.create_shader)(kind);
        (gl.shader_source)(shader, 1, &ptr, &len);
        (gl.compile_shader)(shader);
        (gl.get_shaderiv)(shader, GL_COMPILE_STATUS, &mut ok);
        if ok == 0 {
            return Err(format!(
                "shader compile failed: {}",
                info_log(gl.get_shader_info_log, shader)
            ));
        }
        Ok(shader)
    }
}

fn link(
    gl: &Gl,
    vertex: u32,
    fragment_source: &str,
    uniforms: &[&'static str],
) -> Result<Program, String> {
    let fragment = compile(gl, GL_FRAGMENT_SHADER, fragment_source)?;
    let mut ok = 0;
    // SAFETY: attribute names are NUL-terminated literals; uniform names are NUL-terminated
    // through `CString`; out-parameters are valid for the calls.
    unsafe {
        let id = (gl.create_program)();
        (gl.attach_shader)(id, vertex);
        (gl.attach_shader)(id, fragment);
        (gl.bind_attrib_location)(id, 0, c"a_pos".as_ptr().cast());
        (gl.bind_attrib_location)(id, 1, c"a_uv".as_ptr().cast());
        (gl.link_program)(id);
        (gl.get_programiv)(id, GL_LINK_STATUS, &mut ok);
        if ok == 0 {
            return Err(format!(
                "program link failed: {}",
                info_log(gl.get_program_info_log, id)
            ));
        }
        let mut located = Vec::with_capacity(uniforms.len());
        for name in uniforms {
            let c_name = CString::new(*name).map_err(|err| err.to_string())?;
            let location = (gl.get_uniform_location)(id, c_name.as_ptr().cast());
            located.push((*name, location));
        }
        Ok(Program {
            id,
            uniforms: located,
        })
    }
}
