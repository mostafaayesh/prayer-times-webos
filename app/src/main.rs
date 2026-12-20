//! Prayer Times — native LG webOS TV app. Placeholder entry; the UI lands next.

mod compat;

fn main() {
    let _ = prayer_core::Settings::default();
    let _ = env!("CARGO_PKG_VERSION");
}
