//! Repo build tasks. `cargo xtask ipk`: package the armv7 build as a webOS .ipk.

use std::env;
use std::path::PathBuf;
use std::process::ExitCode;

mod ipk;

pub const APP_ID: &str = "ca.ayesh.prayertimes";
pub const BIN: &str = "prayer-times";
pub const TARGET: &str = "armv7-unknown-linux-gnueabi";
pub const PROJECT_URL: &str = "https://github.com/mostafaayesh/prayer-times-webos";

fn main() -> ExitCode {
    let mut args = env::args().skip(1);
    let Some(command) = args.next() else {
        eprintln!("usage: cargo xtask ipk");
        return ExitCode::FAILURE;
    };
    let root = match env::var_os("CARGO_MANIFEST_DIR") {
        Some(dir) => PathBuf::from(dir)
            .parent()
            .map(PathBuf::from)
            .unwrap_or_default(),
        None => match env::current_dir() {
            Ok(dir) => dir,
            Err(error) => {
                eprintln!("xtask: {error}");
                return ExitCode::FAILURE;
            }
        },
    };
    let result = match command.as_str() {
        "ipk" => ipk::package(&root),
        other => Err(format!("unknown command `{other}` (expected `ipk`)")),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("xtask: {error}");
            ExitCode::FAILURE
        }
    }
}

/// `<root>/target/armv7-unknown-linux-gnueabi/release/<BIN>`.
pub fn binary_path(root: &std::path::Path) -> PathBuf {
    root.join("target").join(TARGET).join("release").join(BIN)
}

/// The webOS NDK root: `$WEBOS_NDK` or `$HOME/webos-ndk/arm-webos-linux-gnueabi_sdk-buildroot`.
pub fn sdk_dir() -> Result<PathBuf, String> {
    if let Some(dir) = env::var_os("WEBOS_NDK") {
        return Ok(PathBuf::from(dir));
    }
    let home = env::var_os("HOME")
        .or_else(|| env::var_os("USERPROFILE"))
        .ok_or_else(|| "HOME is not set".to_string())?;
    Ok(PathBuf::from(home).join("webos-ndk/arm-webos-linux-gnueabi_sdk-buildroot"))
}
