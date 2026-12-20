//! GLES2 renderer for the liquid-glass look.
//!
//! Every GL entry point is resolved at start-up through
//! [`GlContext::proc_address`] (or the loader given to [`Renderer::new_with`]), so
//! the binary links no `libGLESv2`. Draws are issued immediately in call order,
//! which gives layering for free.
//!
//! Frame structure:
//! 1. The animated backdrop is rendered into a quarter-resolution framebuffer and
//!    blurred by two rounds of separable Gaussian ping-pong passes (GLES 2.0 core
//!    framebuffer objects, RGBA8 targets).
//! 2. The sharp backdrop is drawn to the default framebuffer.
//! 3. Glass panels sample the blurred backdrop through a rounded-rect SDF, bend it
//!    at the rim (lensing with chromatic dispersion), and add specular strokes,
//!    a tint, grain and an optional sheen and spotlight.
//!
//! If the framebuffer procedures are missing or the framebuffer is incomplete, the
//! blur is disabled once and panels fall back to a flat base colour.
//!
//! The shaders are GLSL ES 1.00 (`#version 100`): no `texelFetch`, no integer
//! operations, no float render targets.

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
/// Backdrop framebuffer size: a quarter of the design space.
const BACKDROP_W: i32 = 480;
const BACKDROP_H: i32 = 270;
/// Horizontal + vertical blur rounds; each round widens the kernel.
const BLUR_ROUNDS: usize = 2;
/// Tap spacing multiplier for the blur passes (in backdrop texels).
const BLUR_SPREAD: f32 = 3.0;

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
const GL_TEXTURE1: u32 = 0x84C1;
const GL_TEXTURE_MIN_FILTER: u32 = 0x2801;
const GL_TEXTURE_MAG_FILTER: u32 = 0x2800;
const GL_TEXTURE_WRAP_S: u32 = 0x2802;
const GL_TEXTURE_WRAP_T: u32 = 0x2803;
const GL_LINEAR: i32 = 0x2601;
const GL_CLAMP_TO_EDGE: i32 = 0x812F;
const GL_ALPHA: u32 = 0x1906;
const GL_RGBA: u32 = 0x1908;
const GL_UNPACK_ALIGNMENT: u32 = 0x0CF5;
const GL_BLEND: u32 = 0x0BE2;
const GL_SRC_ALPHA: u32 = 0x0302;
const GL_ONE_MINUS_SRC_ALPHA: u32 = 0x0303;
const GL_COLOR_BUFFER_BIT: u32 = 0x4000;
const GL_FRAMEBUFFER: u32 = 0x8D40;
const GL_COLOR_ATTACHMENT0: u32 = 0x8CE0;
const GL_FRAMEBUFFER_COMPLETE: u32 = 0x8CD5;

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
type GlDeleteIds = unsafe extern "C" fn(i32, *const u32);
type GlBufferData = unsafe extern "C" fn(u32, isize, *const c_void, u32);
type GlVertexAttribPointer = unsafe extern "C" fn(u32, i32, u32, u8, i32, *const c_void);
type GlTexImage2D = unsafe extern "C" fn(u32, i32, i32, i32, i32, i32, u32, u32, *const c_void);
type GlTexParameteri = unsafe extern "C" fn(u32, u32, i32);
type GlPixelStorei = unsafe extern "C" fn(u32, i32);
type GlViewport = unsafe extern "C" fn(i32, i32, i32, i32);
type GlClearColor = unsafe extern "C" fn(f32, f32, f32, f32);
type GlDrawArrays = unsafe extern "C" fn(u32, i32, i32);
type GlFramebufferTexture2D = unsafe extern "C" fn(u32, u32, u32, u32, i32);
type GlCheckFramebufferStatus = unsafe extern "C" fn(u32) -> u32;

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

/// Framebuffer-object entry points. Loaded separately so their absence disables
/// the backdrop blur instead of failing the whole renderer.
struct FboGl {
    gen_framebuffers: GlGenIds,
    delete_framebuffers: GlDeleteIds,
    bind_framebuffer: GlU32x2,
    framebuffer_texture_2d: GlFramebufferTexture2D,
    check_framebuffer_status: GlCheckFramebufferStatus,
}

impl FboGl {
    fn load(loader: &dyn Fn(&str) -> Result<*mut c_void, String>) -> Result<Self, String> {
        Ok(Self {
            gen_framebuffers: load_proc(loader, "glGenFramebuffers")?,
            delete_framebuffers: load_proc(loader, "glDeleteFramebuffers")?,
            bind_framebuffer: load_proc(loader, "glBindFramebuffer")?,
            framebuffer_texture_2d: load_proc(loader, "glFramebufferTexture2D")?,
            check_framebuffer_status: load_proc(loader, "glCheckFramebufferStatus")?,
        })
    }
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

const SHARED_GLSL: &str = r#"
float hash12(vec2 p) {
    vec3 p3 = fract(vec3(p.xyx) * 0.1031);
    p3 += dot(p3, p3.yzx + 33.33);
    return fract((p3.x + p3.y) * p3.z);
}

float sd_round_box(vec2 q, vec2 half_size, float r) {
    vec2 k = abs(q) - half_size + vec2(r);
    return min(max(k.x, k.y), 0.0) + length(max(k, vec2(0.0))) - r;
}
"#;

const SDF_FRAGMENT: &str = r#"
uniform vec4 u_rect;
uniform float u_radius;
uniform vec4 u_color;
uniform float u_stroke;
uniform float u_blur;
uniform float u_soft;
uniform float u_alpha;
varying vec2 v_pos;

void main() {
    vec2 half_size = u_rect.zw * 0.5;
    vec2 center = u_rect.xy + half_size;
    float d = sd_round_box(v_pos - center, half_size, u_radius);
    float cover;
    if (u_soft > 0.0) {
        cover = 1.0 - smoothstep(-u_soft, u_soft, d);
    } else if (u_blur > 0.0) {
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
uniform vec4 u_glass;
uniform vec3 u_base;
uniform float u_has_bd;
uniform sampler2D u_backdrop;
uniform vec2 u_design;
varying vec2 v_pos;

vec3 backdrop(vec2 p) {
    if (u_has_bd < 0.5) {
        return u_base;
    }
    return texture2D(u_backdrop, vec2(p.x / u_design.x, 1.0 - p.y / u_design.y)).rgb;
}

void main() {
    vec2 half_size = u_rect.zw * 0.5;
    vec2 center = u_rect.xy + half_size;
    vec2 q = v_pos - center;
    float d = sd_round_box(q, half_size, u_radius);
    float cover = clamp(0.5 - d, 0.0, 1.0);
    if (cover <= 0.0) {
        discard;
    }

    float gx = sd_round_box(q + vec2(1.0, 0.0), half_size, u_radius)
        - sd_round_box(q - vec2(1.0, 0.0), half_size, u_radius);
    float gy = sd_round_box(q + vec2(0.0, 1.0), half_size, u_radius)
        - sd_round_box(q - vec2(0.0, 1.0), half_size, u_radius);
    vec2 n = normalize(vec2(gx, gy) + vec2(0.0001));

    float inside = max(-d, 0.0);
    float rim = 1.0 - smoothstep(0.0, 44.0, inside);
    float lens = rim * rim * u_glass.x;
    vec2 disp = n * lens;
    vec3 bd = vec3(
        backdrop(v_pos + disp * 1.05).r,
        backdrop(v_pos + disp).g,
        backdrop(v_pos + disp * 0.95).b
    );

    float lum = dot(bd, vec3(0.2126, 0.7152, 0.0722));
    bd = mix(vec3(lum), bd, u_glass.y) * u_glass.z;
    vec3 col = mix(bd, u_fill.rgb, u_fill.a);

    vec2 light = vec2(-0.6, -0.8);
    float lit = dot(n, light);
    float catch_light = 0.5 + 0.5 * lit;
    float rim_band = 1.0 - smoothstep(0.0, 16.0, inside);
    col += vec3(1.0) * rim_band * (0.04 + 0.14 * catch_light) * u_glass.w;
    col *= 1.0 - 0.16 * rim_band * (1.0 - catch_light) * u_glass.w;
    vec3 prism = 0.5 + 0.5 * cos(6.2832 * (vec3(0.0, 0.33, 0.67) + lit * 0.4));
    col += prism * rim_band * 0.05 * u_glass.w;
    float stroke = (1.0 - smoothstep(0.0, 2.0, inside)) * pow(max(lit, 0.0), 2.0);
    col = mix(col, vec3(1.0), stroke * u_highlight);

    float edge = 1.0 - smoothstep(0.0, 1.0, abs(d + 0.5) - 0.5);
    col = mix(col, u_border.rgb, u_border.a * (0.35 + 0.65 * catch_light) * edge);

    if (u_sheen > 0.0) {
        float s = (v_pos.x - u_rect.x) / u_rect.z * 0.6 + (v_pos.y - u_rect.y) / u_rect.w * 0.4;
        float c = mix(-0.35, 1.35, u_sheen);
        float band = 1.0 - smoothstep(0.0, 0.16, abs(s - c));
        col = mix(col, vec3(1.0), 0.10 * band);
    }
    if (u_spot.z > 0.0) {
        float g = 1.0 - smoothstep(0.0, u_spot.z, length(v_pos - u_spot.xy));
        col = mix(col, vec3(1.0), 0.08 * g);
    }
    col += (hash12(gl_FragCoord.xy) - 0.5) * 0.035;
    gl_FragColor = vec4(clamp(col, 0.0, 1.0), cover * u_alpha);
}
"#;

const BACKGROUND_FRAGMENT: &str = r#"
uniform vec2 u_design;
uniform float u_time;
uniform float u_grain;
uniform vec4 u_navy;
uniform vec4 u_canvas;
uniform vec4 u_cyan;
uniform vec4 u_amber;
uniform vec4 u_violet;
uniform vec4 u_gold;
uniform vec3 u_speed;
varying vec2 v_pos;

vec2 hash22(vec2 p) {
    vec3 p3 = fract(vec3(p.xyx) * vec3(0.1031, 0.1030, 0.0973));
    p3 += dot(p3, p3.yzx + 33.33);
    return fract((p3.xx + p3.yz) * p3.zy);
}

float vnoise(vec2 p) {
    vec2 i = floor(p);
    vec2 f = fract(p);
    vec2 u = f * f * (3.0 - 2.0 * f);
    float a = hash12(i);
    float b = hash12(i + vec2(1.0, 0.0));
    float c = hash12(i + vec2(0.0, 1.0));
    float d = hash12(i + vec2(1.0, 1.0));
    return mix(mix(a, b, u.x), mix(c, d, u.x), u.y);
}

float fbm(vec2 p) {
    float v = 0.0;
    float a = 0.5;
    for (int i = 0; i < 3; i++) {
        v += a * vnoise(p);
        p = p * 2.03 + vec2(17.1, 9.2);
        a *= 0.5;
    }
    return v;
}

void main() {
    vec2 p = v_pos;
    vec2 uv = p / u_design;
    float t = u_time;

    float top = 1.0 - smoothstep(0.0, 0.95, length((uv - vec2(0.5, -0.1)) * vec2(0.85, 1.25)));
    vec3 col = mix(u_canvas.rgb, u_navy.rgb, top);

    vec2 q = p * vec2(1.0 / 760.0, 1.0 / 520.0);
    vec2 warp = vec2(
        fbm(q + vec2(0.0, t * 0.012 * u_speed.x)),
        fbm(q + vec2(4.7, 1.9) - vec2(t * 0.010 * u_speed.y, 0.0))
    );
    float n1 = fbm(q * 1.3 + 1.6 * warp + vec2(t * 0.008, 0.0));
    float n2 = fbm(q * 1.1 - 1.4 * warp + vec2(-t * 0.006, 3.1));
    float streak = 0.55 + 0.45 * vnoise(vec2(p.x / 190.0 + t * 0.03, p.y / 46.0));

    float side = smoothstep(-0.08, 0.28, uv.x) * (1.0 - smoothstep(0.78, 1.08, uv.x));
    float cy = 0.34 + (n1 - 0.5) * 0.65;
    float ribbon_c = exp(-pow((uv.y - cy) * 5.2, 2.0)) * streak;
    float vy = 0.62 + (n2 - 0.5) * 0.55;
    float ribbon_v = exp(-pow((uv.y - vy) * 4.6, 2.0)) * (0.6 + 0.4 * n2);
    col += u_cyan.rgb * ribbon_c * u_cyan.a * side * 2.4;
    col += u_violet.rgb * ribbon_v * u_violet.a * side * 2.2;
    float amber = exp(-pow(length((uv - vec2(0.82, 0.8)) * vec2(1.0, 1.6)) * 2.6, 2.0));
    col += u_amber.rgb * amber * u_amber.a * 1.8;

    vec2 rel = p - vec2(960.0, -160.0);
    float ang = atan(rel.x, rel.y);
    float beams = 0.5 + 0.5 * sin(ang * 11.0 + sin(t * 0.11) * 1.7);
    beams *= beams;
    beams *= 0.6 + 0.4 * (0.5 + 0.5 * sin(ang * 23.0 - t * 0.07));
    float fall = exp(-length(rel) / 1000.0) * (1.0 - smoothstep(0.55, 1.0, uv.y));
    col += u_gold.rgb * beams * fall * u_gold.a * 1.6;

    vec2 gp = mod(p, 64.0) - 32.0;
    float dots = 1.0 - smoothstep(0.9, 1.7, length(gp));
    float scan_y = mod(t * 42.0, 1300.0) - 110.0;
    float scan = exp(-pow((p.y - scan_y) / 90.0, 2.0));
    float grid_fade = 1.0 - smoothstep(0.2, 0.8, length((uv - vec2(0.5, 0.45)) * vec2(1.0, 1.3)));
    col += vec3(0.75, 0.85, 1.0) * dots * grid_fade * (0.03 + 0.05 * scan);

    vec2 sp = p + vec2(0.0, t * 5.0);
    vec2 cell = floor(sp / 160.0);
    vec2 h = hash22(cell);
    float has_star = step(0.45, hash12(cell + 19.7));
    vec2 sc = (cell + 0.2 + 0.6 * h) * 160.0;
    float tw = 0.5 + 0.5 * sin(t * (0.6 + 1.6 * h.x) + 6.2832 * h.y);
    float star = has_star * (1.0 - smoothstep(0.4, 1.8, length(sp - sc))) * (0.35 + 0.65 * tw);
    col += vec3(0.9, 0.94, 1.0) * star * 0.55;

    float vig = 1.0 - 0.5 * smoothstep(0.3, 1.1, length((uv - 0.5) * vec2(1.1, 1.0)));
    col *= vig;
    col += (hash12(gl_FragCoord.xy + fract(t) * 13.0) - 0.5) * 0.035 * u_grain;
    gl_FragColor = vec4(clamp(col, 0.0, 1.0), 1.0);
}
"#;

const BLUR_FRAGMENT: &str = r#"
uniform sampler2D u_src;
uniform vec2 u_res;
uniform vec2 u_dir;

void main() {
    vec2 uv = gl_FragCoord.xy / u_res;
    vec2 st = u_dir / u_res;
    vec3 c = texture2D(u_src, uv).rgb * 0.2270270;
    c += (texture2D(u_src, uv + st * 1.3846154).rgb + texture2D(u_src, uv - st * 1.3846154).rgb) * 0.3162162;
    c += (texture2D(u_src, uv + st * 3.2307692).rgb + texture2D(u_src, uv - st * 3.2307692).rgb) * 0.0702703;
    gl_FragColor = vec4(c, 1.0);
}
"#;

const TEXT_FRAGMENT: &str = r#"
uniform vec2 u_design;
uniform sampler2D u_atlas;
uniform vec4 u_color;
uniform vec4 u_color2;
uniform vec4 u_band;
uniform float u_alpha;
varying vec2 v_pos;
varying vec2 v_uv;

void main() {
    float a = texture2D(u_atlas, v_uv).a;
    float g = 0.0;
    if (u_band.y > u_band.x) {
        g = clamp((v_pos.y - u_band.x) / (u_band.y - u_band.x), 0.0, 1.0);
    }
    vec4 c = mix(u_color, u_color2, g);
    float shine = u_band.w * (1.0 - smoothstep(0.0, 140.0, abs(v_pos.x - u_band.z)));
    gl_FragColor = vec4(min(c.rgb + vec3(shine), vec3(1.0)), c.a * a * u_alpha);
}
"#;

fn fragment_source(body: &str) -> String {
    format!("{FRAGMENT_PRELUDE}{SHARED_GLSL}{body}")
}

/// Which glass material a panel uses.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum GlassVariant {
    /// Light frosted glass for cards and rows (`.glass`).
    #[default]
    Glass,
    /// Dark, dense glass for hero and modal surfaces (`.glass-deep`).
    Deep,
    /// The selected-row pill: warm glass with a gold rim and stronger lensing.
    Focus,
}

/// Per-panel options for [`Renderer::panel`].
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PanelStyle {
    /// Glass material.
    pub variant: GlassVariant,
    /// Sheen sweep progress in `0..=1`; `0` draws no sheen.
    pub sheen: f32,
    /// Spotlight centre in rect-local `0..=1` coordinates, or `None`.
    pub spotlight: Option<(f32, f32)>,
}

/// Optical settings of one glass material.
#[derive(Clone, Copy, Debug)]
struct Material {
    fill: Color,
    border: Color,
    highlight: f32,
    /// `[refraction px, saturation, lift, rim gain]`.
    optics: [f32; 4],
    shadow: Shadow,
}

fn material(variant: GlassVariant, theme: &Theme) -> Material {
    match variant {
        GlassVariant::Glass => Material {
            fill: theme.glass.fill,
            border: theme.glass.border,
            highlight: theme.glass.highlight.a,
            optics: [18.0, 1.25, 1.04, 1.0],
            shadow: theme.glass.shadow,
        },
        GlassVariant::Deep => Material {
            fill: theme.glass_deep.fill,
            border: theme.glass_deep.border,
            highlight: theme.glass_deep.highlight.a,
            optics: [26.0, 1.35, 1.0, 1.2],
            shadow: theme.glass_deep.shadow,
        },
        GlassVariant::Focus => Material {
            fill: theme.glass.fill.with_alpha(0.12),
            border: theme.focus.with_alpha(0.8),
            highlight: 0.9,
            optics: [22.0, 1.3, 1.12, 1.4],
            shadow: Shadow {
                offset_y: 10.0,
                blur: 36.0,
                color: Color::hex(0x000000).with_alpha(0.4),
            },
        },
    }
}

/// How an SDF quad is shaded.
#[derive(Clone, Copy)]
enum Mode {
    Fill,
    Stroke(f32),
    Blur(f32),
    Soft(f32),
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

/// Ping-pong framebuffers holding the blurred backdrop.
struct Backdrop {
    fbo: FboGl,
    frames: [u32; 2],
    textures: [u32; 2],
    blur: Program,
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
    backdrop: Option<Backdrop>,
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
                "u_design", "u_time", "u_grain", "u_navy", "u_canvas", "u_cyan", "u_amber",
                "u_violet", "u_gold", "u_speed",
            ],
        )?;
        let sdf = link(
            &table,
            vertex,
            &fragment_source(SDF_FRAGMENT),
            &[
                "u_design", "u_rect", "u_radius", "u_color", "u_stroke", "u_blur", "u_soft",
                "u_alpha",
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
                "u_glass",
                "u_base",
                "u_has_bd",
                "u_backdrop",
            ],
        )?;
        let text = link(
            &table,
            vertex,
            &fragment_source(TEXT_FRAGMENT),
            &[
                "u_design", "u_atlas", "u_color", "u_color2", "u_band", "u_alpha",
            ],
        )?;
        let backdrop = match build_backdrop(&table, loader, vertex) {
            Ok(backdrop) => Some(backdrop),
            Err(error) => {
                eprintln!("glass-ui: backdrop blur disabled, panels use flat glass: {error}");
                None
            }
        };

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
            backdrop,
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

    /// Whether the blurred backdrop is available. When `false`, glass panels use a
    /// flat base colour instead of sampling the blurred scene.
    pub fn has_backdrop(&self) -> bool {
        self.backdrop.is_some()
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

    /// Clear the frame, refresh the blurred backdrop and draw the sharp animated
    /// backdrop. `time_secs` drives the aurora, rays, scan band and stars.
    pub fn begin_frame(&mut self, time_secs: f32) {
        self.opacity = 1.0;
        if let Some(backdrop) = &self.backdrop {
            self.render_blurred_backdrop(backdrop, time_secs);
        }
        let canvas = self.theme.canvas;
        // SAFETY: plain GL state calls on the current context. The blur leaves the
        // default framebuffer bound, so the sharp backdrop lands on the screen.
        unsafe {
            (self.gl.viewport)(0, 0, self.width, self.height);
            (self.gl.clear_color)(canvas.r, canvas.g, canvas.b, 1.0);
            (self.gl.clear)(GL_COLOR_BUFFER_BIT);
        }
        self.draw_background(time_secs, 1.0);
    }

    /// Draw a glass panel: soft shadow, then a material that refracts and blurs the
    /// backdrop, with a bright top-left rim, gradient border, grain, optional sheen
    /// and spotlight.
    pub fn panel(&mut self, rect: Rect, radius: f32, style: PanelStyle) {
        let material = material(style.variant, &self.theme);
        let Shadow {
            offset_y,
            blur,
            color,
        } = material.shadow;
        if blur > 0.0 && color.a > 0.0 {
            let shape = Rect::new(rect.x, rect.y + offset_y, rect.w, rect.h);
            self.sdf_shape(shape, radius, color, Mode::Blur(blur));
        }
        let (sx, sy, sr) = match style.spotlight {
            Some((fx, fy)) => (rect.x + fx * rect.w, rect.y + fy * rect.h, SPOTLIGHT_RADIUS),
            None => (0.0, 0.0, 0.0),
        };
        let base = self.theme.canvas;
        let prog = &self.panel;
        self.begin(prog);
        self.set_v4(prog, "u_rect", [rect.x, rect.y, rect.w, rect.h]);
        self.set_f(prog, "u_radius", clamp_radius(rect, radius));
        self.set_v4(prog, "u_fill", material.fill.to_array());
        self.set_v4(prog, "u_border", material.border.to_array());
        self.set_f(prog, "u_highlight", material.highlight);
        self.set_f(prog, "u_sheen", style.sheen.clamp(0.0, 1.0));
        self.set_v3(prog, "u_spot", [sx, sy, sr]);
        self.set_f(prog, "u_alpha", self.opacity);
        self.set_v4(prog, "u_glass", material.optics);
        self.set_v3(prog, "u_base", [base.r, base.g, base.b]);
        self.set_f(
            prog,
            "u_has_bd",
            if self.backdrop.is_some() { 1.0 } else { 0.0 },
        );
        self.set_i(prog, "u_backdrop", 1);
        self.submit(&quad(rect.inflate(1.0), UV_NONE));
    }

    /// Fill a rectangle with a solid colour.
    pub fn fill_rect(&mut self, rect: Rect, color: Color) {
        self.sdf_shape(rect, 0.0, color, Mode::Fill);
    }

    /// Fill a rounded rectangle with a solid colour.
    pub fn fill_rounded(&mut self, rect: Rect, radius: f32, color: Color) {
        self.sdf_shape(rect, radius, color, Mode::Fill);
    }

    /// Stroke a rounded rectangle. The stroke is centred on the rectangle's edge.
    pub fn stroke_rounded(&mut self, rect: Rect, radius: f32, width: f32, color: Color) {
        let half = width * 0.5;
        let shape = rect.inflate(half);
        self.sdf_shape(shape, radius + half, color, Mode::Stroke(width));
    }

    /// Soft light behind `rect`: a filled rounded shape whose edge fades over `soft`
    /// design pixels. Used for focus glows and the countdown bloom.
    pub fn glow(&mut self, rect: Rect, radius: f32, color: Color, soft: f32) {
        self.sdf_shape(rect, radius, color, Mode::Soft(soft.max(1.0)));
    }

    /// Draw `text` with its top-left at `(x, y)`. Returns the advance width.
    pub fn text(&mut self, x: f32, y: f32, text: &str, style: &TextStyle, color: Color) -> f32 {
        self.draw_text(x, y, text, style, (color, color), [0.0; 4])
    }

    /// Like [`Renderer::text`], with the colour interpolated from `colors.0` at
    /// design `y = band.0` to `colors.1` at `y = band.1` (gradient text).
    pub fn text_gradient(
        &mut self,
        x: f32,
        y: f32,
        text: &str,
        style: &TextStyle,
        colors: (Color, Color),
        band: (f32, f32),
    ) -> f32 {
        self.draw_text(x, y, text, style, colors, [band.0, band.1, 0.0, 0.0])
    }

    /// Like [`Renderer::text`], with a white glint of `strength` (`0..=1`) centred at
    /// design `shine_x` (shiny text). Pass `strength = 0` to draw plain text.
    pub fn text_shine(
        &mut self,
        x: f32,
        y: f32,
        text: &str,
        style: &TextStyle,
        color: Color,
        shine: (f32, f32),
    ) -> f32 {
        self.draw_text(
            x,
            y,
            text,
            style,
            (color, color),
            [0.0, 0.0, shine.0, shine.1],
        )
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

    fn render_blurred_backdrop(&self, backdrop: &Backdrop, time_secs: f32) {
        // SAFETY: framebuffer and viewport calls on the current context; the
        // framebuffers and textures were created in `build_backdrop`.
        unsafe {
            (backdrop.fbo.bind_framebuffer)(GL_FRAMEBUFFER, backdrop.frames[0]);
            (self.gl.viewport)(0, 0, BACKDROP_W, BACKDROP_H);
        }
        self.draw_background(time_secs, 0.0);
        for _ in 0..BLUR_ROUNDS {
            self.blur_pass(backdrop, 0, 1, [BLUR_SPREAD, 0.0]);
            self.blur_pass(backdrop, 1, 0, [0.0, BLUR_SPREAD]);
        }
        // SAFETY: restores the default framebuffer and binds the blurred result on
        // unit 1 for the glass panel program.
        unsafe {
            (backdrop.fbo.bind_framebuffer)(GL_FRAMEBUFFER, 0);
            (self.gl.active_texture)(GL_TEXTURE1);
            (self.gl.bind_texture)(GL_TEXTURE_2D, backdrop.textures[0]);
            (self.gl.active_texture)(GL_TEXTURE0);
        }
    }

    fn blur_pass(&self, backdrop: &Backdrop, src: usize, dst: usize, dir: [f32; 2]) {
        // SAFETY: binds the destination framebuffer and the source texture on unit 0;
        // the two never alias because `src != dst`.
        unsafe {
            (backdrop.fbo.bind_framebuffer)(GL_FRAMEBUFFER, backdrop.frames[dst]);
            (self.gl.viewport)(0, 0, BACKDROP_W, BACKDROP_H);
            (self.gl.active_texture)(GL_TEXTURE0);
            (self.gl.bind_texture)(GL_TEXTURE_2D, backdrop.textures[src]);
        }
        let prog = &backdrop.blur;
        self.begin(prog);
        self.set_i(prog, "u_src", 0);
        self.set_v2(prog, "u_res", [BACKDROP_W as f32, BACKDROP_H as f32]);
        self.set_v2(prog, "u_dir", dir);
        self.submit(&quad(
            Rect::new(0.0, 0.0, DESIGN_WIDTH, DESIGN_HEIGHT),
            UV_NONE,
        ));
    }

    fn draw_background(&self, time_secs: f32, grain: f32) {
        let theme = self.theme;
        let speed = AURORA_PERIODS.map(|period| TAU / period);
        let prog = &self.background;
        self.begin(prog);
        self.set_f(prog, "u_time", time_secs);
        self.set_f(prog, "u_grain", grain);
        self.set_v4(prog, "u_navy", theme.navy.to_array());
        self.set_v4(prog, "u_canvas", theme.canvas.to_array());
        self.set_v4(prog, "u_cyan", theme.aurora_cyan.to_array());
        self.set_v4(prog, "u_amber", theme.aurora_amber.to_array());
        self.set_v4(prog, "u_violet", theme.aurora_violet.to_array());
        self.set_v4(prog, "u_gold", theme.focus.with_alpha(0.10).to_array());
        self.set_v3(prog, "u_speed", speed);
        self.submit(&quad(
            Rect::new(0.0, 0.0, DESIGN_WIDTH, DESIGN_HEIGHT),
            UV_NONE,
        ));
    }

    fn draw_text(
        &mut self,
        x: f32,
        y: f32,
        text: &str,
        style: &TextStyle,
        colors: (Color, Color),
        band: [f32; 4],
    ) -> f32 {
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
            self.set_v4(prog, "u_color", colors.0.to_array());
            self.set_v4(prog, "u_color2", colors.1.to_array());
            self.set_v4(prog, "u_band", band);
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

    fn sdf_shape(&self, shape: Rect, radius: f32, color: Color, mode: Mode) {
        let (stroke, blur, soft) = match mode {
            Mode::Fill => (0.0, 0.0, 0.0),
            Mode::Stroke(width) => (width, 0.0, 0.0),
            Mode::Blur(extent) => (0.0, extent, 0.0),
            Mode::Soft(extent) => (0.0, 0.0, extent),
        };
        let margin = blur.max(soft).max(1.0);
        let prog = &self.sdf;
        self.begin(prog);
        self.set_v4(prog, "u_rect", [shape.x, shape.y, shape.w, shape.h]);
        self.set_f(prog, "u_radius", clamp_radius(shape, radius));
        self.set_v4(prog, "u_color", color.to_array());
        self.set_f(prog, "u_stroke", stroke);
        self.set_f(prog, "u_blur", blur);
        self.set_f(prog, "u_soft", soft);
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

/// Create the two quarter-resolution RGBA8 framebuffers and the blur program.
/// Any missing entry point or incomplete framebuffer makes this fail, and the
/// renderer then runs without the blurred backdrop.
fn build_backdrop(
    gl: &Gl,
    loader: &dyn Fn(&str) -> Result<*mut c_void, String>,
    vertex: u32,
) -> Result<Backdrop, String> {
    let fbo = FboGl::load(loader)?;
    let blur = link(
        gl,
        vertex,
        &fragment_source(BLUR_FRAGMENT),
        &["u_design", "u_src", "u_res", "u_dir"],
    )?;
    let mut textures = [0u32; 2];
    let mut frames = [0u32; 2];
    // SAFETY: the context is current; the arrays hold two ids each and every
    // out-parameter or pointer is valid for the call.
    unsafe {
        (gl.gen_textures)(2, textures.as_mut_ptr());
        (fbo.gen_framebuffers)(2, frames.as_mut_ptr());
        for index in 0..2 {
            (gl.bind_texture)(GL_TEXTURE_2D, textures[index]);
            (gl.tex_parameteri)(GL_TEXTURE_2D, GL_TEXTURE_MIN_FILTER, GL_LINEAR);
            (gl.tex_parameteri)(GL_TEXTURE_2D, GL_TEXTURE_MAG_FILTER, GL_LINEAR);
            (gl.tex_parameteri)(GL_TEXTURE_2D, GL_TEXTURE_WRAP_S, GL_CLAMP_TO_EDGE);
            (gl.tex_parameteri)(GL_TEXTURE_2D, GL_TEXTURE_WRAP_T, GL_CLAMP_TO_EDGE);
            (gl.tex_image_2d)(
                GL_TEXTURE_2D,
                0,
                GL_RGBA as i32,
                BACKDROP_W,
                BACKDROP_H,
                0,
                GL_RGBA,
                GL_UNSIGNED_BYTE,
                ptr::null(),
            );
            (fbo.bind_framebuffer)(GL_FRAMEBUFFER, frames[index]);
            (fbo.framebuffer_texture_2d)(
                GL_FRAMEBUFFER,
                GL_COLOR_ATTACHMENT0,
                GL_TEXTURE_2D,
                textures[index],
                0,
            );
            let status = (fbo.check_framebuffer_status)(GL_FRAMEBUFFER);
            if status != GL_FRAMEBUFFER_COMPLETE {
                (fbo.bind_framebuffer)(GL_FRAMEBUFFER, 0);
                (fbo.delete_framebuffers)(2, frames.as_ptr());
                (gl.bind_texture)(GL_TEXTURE_2D, 0);
                return Err(format!("framebuffer incomplete: 0x{status:04x}"));
            }
        }
        (fbo.bind_framebuffer)(GL_FRAMEBUFFER, 0);
        (gl.bind_texture)(GL_TEXTURE_2D, 0);
    }
    Ok(Backdrop {
        fbo,
        frames,
        textures,
        blur,
    })
}
