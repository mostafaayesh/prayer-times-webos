//! `xtask ipk`: package the armv7 binary as a webOS .ipk, reproducibly.
//!
//! An .ipk is a common-format `ar` archive whose members are, in order:
//!   debian-binary   "2.0\n"
//!   control.tar.gz  ./control, the package metadata (opkg reads Installed-Size before unpacking)
//!   data.tar.gz     the payload under `usr/palm/applications/<id>/`, plus
//!                   `usr/palm/packages/<id>/packageinfo.json` (the app ids the package owns)
//! The member names are bare (LG's installer looks them up verbatim, GNU ar appends "/").
//! Two builds of one commit are byte-identical: fixed mtime, root owner, sorted entries and
//! `gzip -n`. Mirrors nuvio-rs's xtask ipk packer.

use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use serde_json::{json, Value};

use crate::{binary_path, sdk_dir, APP_ID, BIN, PROJECT_URL};

/// 2010-01-01T00:00:00Z: the fixed member mtime.
const EPOCH: u64 = 1_262_304_000;

/// `xtask ipk`: stage the payload and write `<target>/ipk/<id>_<version>_arm.ipk`.
pub fn package(root: &Path) -> Result<(), String> {
    let binary = binary_path(root);
    let pkg = root.join("pkg");
    let descriptor = read_json(&pkg.join("appinfo.json"))?;
    let payload = payload_files(&pkg)?;
    check(&descriptor, &payload, &binary)?;
    let sdk = sdk_dir()?;

    let work = root.join("target").join("ipk");
    let stage = work.join("stage");
    if stage.exists() {
        fs::remove_dir_all(&stage).map_err(|error| io(&stage, error))?;
    }
    let app = stage.join("data/usr/palm/applications").join(APP_ID);
    stage_binary(&binary, &app.join(BIN), &sdk)?;
    for (name, source) in &payload {
        copy(source, &app.join(name), 0o644)?;
    }
    let info = serde_json::to_string_pretty(&package_info(&descriptor))
        .map_err(|error| error.to_string())?
        + "\n";
    write_file(
        &stage
            .join("data/usr/palm/packages")
            .join(APP_ID)
            .join("packageinfo.json"),
        &info,
    )?;

    let data = stage.join("data");
    let version = version_of(&descriptor)?;
    let installed_kib = tree_bytes(&data)?.div_ceil(1024);
    write_file(
        &stage.join("ctl/control"),
        &control_text(&version, installed_kib),
    )?;
    tar_gz(&data, &stage.join("data.list"), &stage.join("data.tar.gz"))?;
    tar_gz(
        &stage.join("ctl"),
        &stage.join("ctl.list"),
        &stage.join("control.tar.gz"),
    )?;

    let out = work.join(format!("{APP_ID}_{version}_arm.ipk"));
    write_ar(
        &out,
        &[
            ("debian-binary", b"2.0\n".to_vec()),
            ("control.tar.gz", read(&stage.join("control.tar.gz"))?),
            ("data.tar.gz", read(&stage.join("data.tar.gz"))?),
        ],
    )?;
    println!("{}", out.display());
    eprintln!(
        "xtask ipk: {} payload files, Installed-Size {installed_kib} KiB",
        payload.len()
    );
    Ok(())
}

/// Fail before any byte is staged.
fn check(descriptor: &Value, payload: &[(String, PathBuf)], binary: &Path) -> Result<(), String> {
    let mut problems = Vec::new();
    if descriptor["id"] != APP_ID {
        problems.push(format!(
            "pkg/appinfo.json has id {}, expected {APP_ID}",
            descriptor["id"]
        ));
    }
    if descriptor["main"] != BIN {
        problems.push(format!(
            "pkg/appinfo.json has main {}, expected {BIN}",
            descriptor["main"]
        ));
    }
    for key in ["icon", "largeIcon", "splashBackground"] {
        if let Some(name) = descriptor[key].as_str() {
            if !payload.iter().any(|(staged, _)| staged == name) {
                problems.push(format!(
                    "pkg/appinfo.json names {name} ({key}), which is not in pkg/"
                ));
            }
        }
    }
    if let Err(problem) = check_arm_elf(binary) {
        problems.push(problem);
    }
    if problems.is_empty() {
        Ok(())
    } else {
        Err(problems.join("\n  "))
    }
}

/// The first 20 bytes of an ELF32 little-endian ARM executable: magic, class 1, data 1, machine 40.
fn check_arm_elf(binary: &Path) -> Result<(), String> {
    let mut head = [0u8; 20];
    let mut file = File::open(binary).map_err(|error| {
        format!(
            "{}: {error} (build the armv7 binary first)",
            binary.display()
        )
    })?;
    file.read_exact(&mut head)
        .map_err(|error| format!("{}: {error}", binary.display()))?;
    if head[..6] == *b"\x7fELF\x01\x01" && head[18..20] == [0x28, 0] {
        Ok(())
    } else {
        Err(format!(
            "{} is not a little-endian ARM ELF32 executable",
            binary.display()
        ))
    }
}

/// The files pkg/ ships: appinfo.json, the icon/splash images, and licence texts both at the top
/// level (`OFL.txt`) and under `licenses/`.
fn payload_files(pkg: &Path) -> Result<Vec<(String, PathBuf)>, String> {
    let mut files = Vec::new();
    for path in entries(pkg)? {
        let name = name_of(&path);
        if path.is_file() && keep(&name) {
            files.push((name, path));
        }
    }
    let licenses = pkg.join("licenses");
    if licenses.is_dir() {
        for path in entries(&licenses)? {
            if path.is_file() {
                files.push((format!("licenses/{}", name_of(&path)), path));
            }
        }
    }
    files.sort();
    Ok(files)
}

fn keep(name: &str) -> bool {
    matches!(
        name,
        "appinfo.json" | "icon.png" | "largeIcon.png" | "splash.png" | "OFL.txt"
    )
}

/// The binary at mode 0755, stripped on the staged copy only.
fn stage_binary(binary: &Path, dest: &Path, sdk: &Path) -> Result<(), String> {
    copy(binary, dest, 0o755)?;
    let strip = sdk.join("bin/arm-webos-linux-gnueabi-strip");
    if strip.is_file() {
        let status = Command::new(&strip)
            .arg("--strip-unneeded")
            .arg(dest)
            .status()
            .map_err(|error| format!("strip: {error}"))?;
        if !status.success() {
            return Err(format!("strip failed ({status})"));
        }
        Ok(())
    } else {
        eprintln!(
            "xtask ipk: {} not found; packaging the binary unstripped",
            strip.display()
        );
        Ok(())
    }
}

fn package_info(descriptor: &Value) -> Value {
    json!({
        "app": APP_ID,
        "id": APP_ID,
        "loc_name": descriptor["title"],
        "package_format_version": 2,
        "requiredPermissions": descriptor["requiredPermissions"],
        "vendor": descriptor["vendor"],
        "version": descriptor["version"],
    })
}

fn control_text(version: &str, installed_kib: u64) -> String {
    format!(
        "Package: {APP_ID}\nVersion: {version}\nSection: misc\nPriority: optional\nArchitecture: arm\n\
         Installed-Size: {installed_kib}\nMaintainer: Mostafa Ayesh ({PROJECT_URL})\nHomepage: {PROJECT_URL}\n\
         License: MIT\nDescription: Prayer Times - native prayer times and iqamah app for LG webOS TVs\n\
         webOS-Package-Format-Version: 2\nwebOS-Packager-Version: prayer-times-xtask/1\n"
    )
}

/// `tar | gzip -n -9` over every member of `dir`, written to `out`.
fn tar_gz(dir: &Path, list: &Path, out: &Path) -> Result<(), String> {
    write_file(list, &(members(dir)?.join("\n") + "\n"))?;
    let mut tar = Command::new("tar")
        .args([
            "--sort=name",
            "--owner=0",
            "--group=0",
            "--numeric-owner",
            "--no-recursion",
        ])
        .arg(format!("--mtime=@{EPOCH}"))
        .arg("-C")
        .arg(dir)
        .args(["-cf", "-", "-T"])
        .arg(list)
        .stdout(Stdio::piped())
        .spawn()
        .map_err(|error| format!("tar: {error}"))?;
    let pipe = tar.stdout.take().ok_or("tar: no stdout pipe")?;
    let sink = File::create(out).map_err(|error| io(out, error))?;
    let gzip = Command::new("gzip")
        .args(["-n", "-9", "-c"])
        .stdin(pipe)
        .stdout(sink)
        .status()
        .map_err(|error| format!("gzip: {error}"))?;
    let tar_status = tar.wait().map_err(|error| format!("tar: {error}"))?;
    if tar_status.success() && gzip.success() {
        Ok(())
    } else {
        Err(format!(
            "tar | gzip for {} failed ({tar_status}, {gzip})",
            out.display()
        ))
    }
}

/// The common-format `ar` container: `!<arch>\n`, then per member a 60-byte header and the data,
/// padded to an even length.
fn write_ar(out: &Path, parts: &[(&str, Vec<u8>)]) -> Result<(), String> {
    let mut bytes = b"!<arch>\n".to_vec();
    for (name, data) in parts {
        if name.len() > 16 {
            return Err(format!("ar member {name} is longer than 16 bytes"));
        }
        let header = format!(
            "{name:<16}{EPOCH:<12}{:<6}{:<6}{:<8}{:<10}`\n",
            0,
            0,
            "100644",
            data.len()
        );
        bytes.extend_from_slice(header.as_bytes());
        bytes.extend_from_slice(data);
        if data.len() % 2 != 0 {
            bytes.push(b'\n');
        }
    }
    fs::write(out, bytes).map_err(|error| io(out, error))
}

/// Every path under `dir`, relative to it, directories included, sorted.
fn members(dir: &Path) -> Result<Vec<String>, String> {
    fn walk(base: &Path, dir: &Path, out: &mut Vec<String>) -> Result<(), String> {
        for path in entries(dir)? {
            let rel = path.strip_prefix(base).map_err(|error| error.to_string())?;
            out.push(rel.to_string_lossy().into_owned());
            if path.is_dir() {
                walk(base, &path, out)?;
            }
        }
        Ok(())
    }
    let mut out = Vec::new();
    walk(dir, dir, &mut out)?;
    out.sort();
    Ok(out)
}

/// Bytes of every regular file under `dir`.
fn tree_bytes(dir: &Path) -> Result<u64, String> {
    let mut total = 0;
    for rel in members(dir)? {
        let path = dir.join(rel);
        if path.is_file() {
            total += fs::metadata(&path).map_err(|error| io(&path, error))?.len();
        }
    }
    Ok(total)
}

fn entries(dir: &Path) -> Result<Vec<PathBuf>, String> {
    let mut paths = Vec::new();
    for entry in fs::read_dir(dir).map_err(|error| io(dir, error))? {
        paths.push(entry.map_err(|error| io(dir, error))?.path());
    }
    paths.sort();
    Ok(paths)
}

fn name_of(path: &Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default()
}

fn version_of(descriptor: &Value) -> Result<String, String> {
    descriptor["version"]
        .as_str()
        .filter(|version| !version.is_empty())
        .map(str::to_string)
        .ok_or_else(|| "pkg/appinfo.json has no version".to_string())
}

fn read_json(path: &Path) -> Result<Value, String> {
    let text = fs::read_to_string(path).map_err(|error| io(path, error))?;
    serde_json::from_str(&text).map_err(|error| format!("{}: {error}", path.display()))
}

fn read(path: &Path) -> Result<Vec<u8>, String> {
    fs::read(path).map_err(|error| io(path, error))
}

fn write_file(path: &Path, text: &str) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|error| io(parent, error))?;
    }
    fs::write(path, text).map_err(|error| io(path, error))
}

fn copy(source: &Path, dest: &Path, mode: u32) -> Result<(), String> {
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent).map_err(|error| io(parent, error))?;
    }
    fs::copy(source, dest)
        .map_err(|error| format!("{} -> {}: {error}", source.display(), dest.display()))?;
    set_mode(dest, mode)
}

#[cfg(unix)]
fn set_mode(path: &Path, mode: u32) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(path, fs::Permissions::from_mode(mode)).map_err(|error| io(path, error))
}

#[cfg(not(unix))]
fn set_mode(path: &Path, _mode: u32) -> Result<(), String> {
    Err(format!(
        "{}: the package modes need a Unix host",
        path.display()
    ))
}

fn io(path: &Path, error: std::io::Error) -> String {
    format!("{}: {error}", path.display())
}
