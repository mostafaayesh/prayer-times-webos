//! Offscreen preview: renders one app screen into an EGL pbuffer (Mesa/llvmpipe on
//! a desktop host) and writes it as a PNG, so the liquid-glass layout, shaders and
//! text can be checked without a television.
//!
//! ```sh
//! cargo run -p prayer-times --bin preview -- --screen home --out /tmp/home.png
//! cargo run -p prayer-times --bin preview -- --screen settings --focus 4 --out /tmp/settings.png
//! ```
//!
//! The snapshot is fetched live through the same `prayer-core` service the TV app
//! uses (or loaded from `--cache DIR`). Preview-only; never built for the TV.

use std::env;
use std::ffi::{c_char, c_int, c_void, CStr, CString};
use std::fs::File;
use std::io::BufWriter;
use std::path::PathBuf;

use chrono::{NaiveDateTime, TimeZone};
use chrono_tz::Tz;
use glass_ui::render::Renderer;
use prayer_core::config::{Settings, DEFAULT_TIMEZONE};
use prayer_core::source::{load_cache, CurlFetcher, Service, Snapshot};
use prayer_core::time::{now_in, parse_timezone};
use prayer_times::{draw_preview, preview_app, Screen};

const WIDTH: i32 = 1920;
const HEIGHT: i32 = 1080;

const EGL_OPENGL_ES_API: u32 = 0x30A0;
const EGL_OPENGL_ES2_BIT: c_int = 0x0004;
const EGL_SURFACE_TYPE: c_int = 0x3033;
const EGL_PBUFFER_BIT: c_int = 0x0001;
const EGL_RED_SIZE: c_int = 0x3024;
const EGL_GREEN_SIZE: c_int = 0x3023;
const EGL_BLUE_SIZE: c_int = 0x3022;
const EGL_ALPHA_SIZE: c_int = 0x3021;
const EGL_RENDERABLE_TYPE: c_int = 0x3040;
const EGL_NONE: c_int = 0x3038;
const EGL_WIDTH: c_int = 0x3057;
const EGL_HEIGHT: c_int = 0x3056;
const EGL_CONTEXT_CLIENT_VERSION: c_int = 0x3098;
const GL_RGBA: u32 = 0x1908;
const GL_UNSIGNED_BYTE: u32 = 0x1401;
const RTLD_NOW: c_int = 2;

type EglDisplay = *mut c_void;
type EglConfig = *mut c_void;
type EglSurface = *mut c_void;
type EglContext = *mut c_void;
type ReadPixels = unsafe extern "C" fn(c_int, c_int, c_int, c_int, u32, u32, *mut c_void);

extern "C" {
    fn dlopen(filename: *const c_char, flags: c_int) -> *mut c_void;
    fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
}

struct Egl {
    _display: EglDisplay,
    _surface: EglSurface,
    _context: EglContext,
    lib: *mut c_void,
    get_proc: unsafe extern "C" fn(*const c_char) -> *mut c_void,
}

impl Egl {
    fn new(width: i32, height: i32) -> Result<Self, String> {
        unsafe {
            let lib = dlopen(c"libEGL.so.1".as_ptr(), RTLD_NOW);
            if lib.is_null() {
                return Err("dlopen libEGL.so.1 failed".to_owned());
            }
            let get_display: unsafe extern "C" fn(*mut c_void) -> EglDisplay =
                sym(lib, c"eglGetDisplay")?;
            let initialize: unsafe extern "C" fn(EglDisplay, *mut c_int, *mut c_int) -> u32 =
                sym(lib, c"eglInitialize")?;
            let bind_api: unsafe extern "C" fn(u32) -> u32 = sym(lib, c"eglBindAPI")?;
            let choose_config: unsafe extern "C" fn(
                EglDisplay,
                *const c_int,
                *mut EglConfig,
                c_int,
                *mut c_int,
            ) -> u32 = sym(lib, c"eglChooseConfig")?;
            let create_context: unsafe extern "C" fn(
                EglDisplay,
                EglConfig,
                EglConfig,
                *const c_int,
            ) -> EglContext = sym(lib, c"eglCreateContext")?;
            let create_pbuffer: unsafe extern "C" fn(
                EglDisplay,
                EglConfig,
                *const c_int,
            ) -> EglSurface = sym(lib, c"eglCreatePbufferSurface")?;
            let make_current: unsafe extern "C" fn(
                EglDisplay,
                EglSurface,
                EglSurface,
                EglContext,
            ) -> u32 = sym(lib, c"eglMakeCurrent")?;
            let get_proc: unsafe extern "C" fn(*const c_char) -> *mut c_void =
                sym(lib, c"eglGetProcAddress")?;
            let query_string: unsafe extern "C" fn(EglDisplay, c_int) -> *const c_char =
                sym(lib, c"eglQueryString")?;

            let display = get_display(std::ptr::null_mut());
            let mut major = 0;
            let mut minor = 0;
            if display.is_null() || initialize(display, &mut major, &mut minor) == 0 {
                return Err("eglInitialize failed".to_owned());
            }
            bind_api(EGL_OPENGL_ES_API);
            let config_attrs = [
                EGL_SURFACE_TYPE,
                EGL_PBUFFER_BIT,
                EGL_RENDERABLE_TYPE,
                EGL_OPENGL_ES2_BIT,
                EGL_RED_SIZE,
                8,
                EGL_GREEN_SIZE,
                8,
                EGL_BLUE_SIZE,
                8,
                EGL_ALPHA_SIZE,
                8,
                EGL_NONE,
            ];
            let mut config: EglConfig = std::ptr::null_mut();
            let mut count = 0;
            if choose_config(display, config_attrs.as_ptr(), &mut config, 1, &mut count) == 0
                || count == 0
            {
                return Err("eglChooseConfig found no ES2 config".to_owned());
            }
            let context_attrs = [EGL_CONTEXT_CLIENT_VERSION, 2, EGL_NONE];
            let context = create_context(
                display,
                config,
                std::ptr::null_mut(),
                context_attrs.as_ptr(),
            );
            if context.is_null() {
                return Err("eglCreateContext failed".to_owned());
            }
            let pbuffer_attrs = [EGL_WIDTH, width, EGL_HEIGHT, height, EGL_NONE];
            let surface = create_pbuffer(display, config, pbuffer_attrs.as_ptr());
            if surface.is_null() {
                return Err("eglCreatePbufferSurface failed".to_owned());
            }
            if make_current(display, surface, surface, context) == 0 {
                return Err("eglMakeCurrent failed".to_owned());
            }
            let vendor = query_string(display, 0x3053);
            let version = query_string(display, 0x3054);
            if !vendor.is_null() {
                eprintln!(
                    "preview: EGL {} / {} ({}x{})",
                    CStr::from_ptr(vendor).to_string_lossy(),
                    if version.is_null() {
                        "?".into()
                    } else {
                        CStr::from_ptr(version).to_string_lossy()
                    },
                    width,
                    height
                );
            }
            Ok(Self {
                _display: display,
                _surface: surface,
                _context: context,
                lib,
                get_proc,
            })
        }
    }

    fn proc(&self, name: &str) -> Result<*mut c_void, String> {
        unsafe {
            let name = CString::new(name).map_err(|error| error.to_string())?;
            let proc = (self.get_proc)(name.as_ptr());
            if !proc.is_null() {
                return Ok(proc);
            }
            let fallback = dlsym(self.lib, name.as_ptr());
            if fallback.is_null() {
                Err(format!("{name:?}: no EGL/GLES entry point"))
            } else {
                Ok(fallback)
            }
        }
    }
}

unsafe fn sym<T: Copy>(lib: *mut c_void, name: &CStr) -> Result<T, String> {
    let pointer = unsafe { dlsym(lib, name.as_ptr()) };
    if pointer.is_null() {
        return Err(format!("missing EGL symbol {}", name.to_string_lossy()));
    }
    if std::mem::size_of::<T>() != std::mem::size_of::<*mut c_void>() {
        return Err("EGL symbol size mismatch".to_owned());
    }
    Ok(unsafe { std::mem::transmute_copy::<*mut c_void, T>(&pointer) })
}

fn arg(args: &[String], name: &str) -> Option<String> {
    args.iter()
        .position(|arg| arg == name)
        .and_then(|index| args.get(index + 1))
        .cloned()
}

fn main() -> Result<(), String> {
    let args: Vec<String> = env::args().collect();
    let screen = match arg(&args, "--screen").as_deref() {
        Some("settings") => Screen::Settings,
        Some("about") => Screen::About,
        _ => Screen::Home,
    };
    let focus: usize = arg(&args, "--focus")
        .and_then(|value| value.parse().ok())
        .unwrap_or(0);
    let out = arg(&args, "--out").unwrap_or_else(|| "preview.png".to_owned());
    let settings = Settings::default();
    let cache_dir = PathBuf::from(
        arg(&args, "--cache").unwrap_or_else(|| "/tmp/prayer-times-preview-cache".to_owned()),
    );
    let _ = std::fs::create_dir_all(&cache_dir);
    let mut snapshot: Snapshot = load_cache(&cache_dir).unwrap_or_else(|_| {
        Service::new(CurlFetcher, &cache_dir)
            .refresh(&settings)
            .expect("fetch prayer times")
    });
    let timezone: Tz = parse_timezone(&snapshot.timezone)
        .or_else(|| parse_timezone(DEFAULT_TIMEZONE))
        .ok_or("no timezone")?;
    let now = match arg(&args, "--at") {
        Some(at) => {
            let naive = NaiveDateTime::parse_from_str(&at, "%Y-%m-%d %H:%M")
                .map_err(|error| format!("--at expects YYYY-MM-DD HH:MM: {error}"))?;
            snapshot.date = naive.date();
            timezone
                .from_local_datetime(&naive)
                .single()
                .ok_or("ambiguous --at time")?
        }
        None => now_in(timezone),
    };

    let egl = Egl::new(WIDTH, HEIGHT)?;
    let loader = |name: &str| egl.proc(name);
    let mut renderer = Renderer::new_with(&loader, WIDTH, HEIGHT)?;
    let app = preview_app(settings, snapshot, screen, focus);
    draw_preview(&mut renderer, &app, 12.0, now);
    renderer.finish_frame();

    let pointer = egl.proc("glReadPixels")?;
    let read_pixels: ReadPixels = unsafe { std::mem::transmute_copy(&pointer) };
    let mut pixels = vec![0u8; (WIDTH * HEIGHT * 4) as usize];
    unsafe {
        read_pixels(
            0,
            0,
            WIDTH,
            HEIGHT,
            GL_RGBA,
            GL_UNSIGNED_BYTE,
            pixels.as_mut_ptr().cast(),
        );
    }
    // glReadPixels returns rows bottom-up; flip to top-down for PNG.
    let row = (WIDTH * 4) as usize;
    for y in 0..(HEIGHT / 2) as usize {
        let top = y * row;
        let bottom = (HEIGHT as usize - 1 - y) * row;
        for x in 0..row {
            pixels.swap(top + x, bottom + x);
        }
    }
    let file = File::create(&out).map_err(|error| format!("{out}: {error}"))?;
    let mut encoder = png::Encoder::new(BufWriter::new(file), WIDTH as u32, HEIGHT as u32);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder
        .write_header()
        .map_err(|error| format!("png header: {error}"))?;
    writer
        .write_image_data(&pixels)
        .map_err(|error| format!("png data: {error}"))?;
    eprintln!("preview: wrote {out}");
    Ok(())
}
