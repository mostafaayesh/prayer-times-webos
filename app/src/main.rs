//! Prayer Times — native LG webOS TV app entry point.

fn main() {
    if let Err(error) = prayer_times::run() {
        eprintln!("prayer-times: {error}");
        std::process::exit(1);
    }
}
