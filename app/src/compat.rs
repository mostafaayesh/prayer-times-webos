//! The glibc 2.12 `getauxval` fallback needed when linking against the webOS NDK.
//!
//! The webosbrew native-toolchain NDK ships glibc 2.12, which predates `getauxval` (glibc 2.16).
//! Rust std's stack-overflow handler calls it on Linux, so an armv7 binary would otherwise fail
//! to link. Read `/proc/self/auxv` and return the value for `key` (0 = not found), which is all
//! std relies on. Inert on every other target. Same fallback as webos-wayland / nuvio-rs.

#[cfg(all(target_arch = "arm", target_os = "linux"))]
mod getauxval_compat {
    use std::os::raw::c_ulong;
    use std::sync::OnceLock;

    static AUXV: OnceLock<Vec<(c_ulong, c_ulong)>> = OnceLock::new();

    fn ulong_at(bytes: &[u8], offset: usize) -> c_ulong {
        let width = std::mem::size_of::<c_ulong>();
        let mut buf = [0u8; std::mem::size_of::<c_ulong>()];
        buf.copy_from_slice(&bytes[offset..offset + width]);
        c_ulong::from_ne_bytes(buf)
    }

    fn read_auxv() -> Vec<(c_ulong, c_ulong)> {
        let Ok(data) = std::fs::read("/proc/self/auxv") else {
            return Vec::new();
        };
        let pair = std::mem::size_of::<c_ulong>() * 2;
        let mut out = Vec::new();
        for chunk in data.chunks_exact(pair) {
            let key = ulong_at(chunk, 0);
            if key == 0 {
                break;
            }
            out.push((key, ulong_at(chunk, std::mem::size_of::<c_ulong>())));
        }
        out
    }

    /// `getauxval` fallback: the auxv value for `key`, or 0 when absent.
    #[no_mangle]
    pub extern "C" fn getauxval(key: c_ulong) -> c_ulong {
        AUXV.get_or_init(read_auxv)
            .iter()
            .find(|(k, _)| *k == key)
            .map(|(_, v)| *v)
            .unwrap_or(0)
    }
}
