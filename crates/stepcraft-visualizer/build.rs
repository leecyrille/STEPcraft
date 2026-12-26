//! Windows resources for `stepcraft-visualizer.exe` (same icon as the game): the app icon
//! (`brand/out/icons/StepStream.ico`, 16-256 px) and version info (product
//! name StepStream, the crate version).
//!
//! Only for Windows targets. The `.rc` script is written to `OUT_DIR` and
//! compiled with:
//! * GNU targets: `windres` (`$WINDRES`, else `<arch>-w64-mingw32-windres`
//!   as installed by mingw-w64 when cross-compiling from Linux, else plain
//!   `windres` as in MSYS2), into a COFF object;
//! * MSVC targets: `rc.exe` (`$RC`, else on `PATH`, else the newest Windows
//!   10/11 SDK's), into a `.res`.
//!
//! The result is passed to the linker for the binaries only. When it is
//! linked, `cfg(stepcraft_exe_icon)` is set so the game knows the exe has
//! the icon (SDL then uses it for the window; shortcuts point at
//! `stepcraft.exe,0`). Without a resource compiler the build still
//! succeeds, with a warning, and the game falls back to the PNG icon.

use std::path::{Path, PathBuf};
use std::process::Command;

fn main() {
    println!("cargo::rustc-check-cfg=cfg(stepcraft_exe_icon)");
    println!("cargo::rerun-if-changed=build.rs");
    println!("cargo::rerun-if-env-changed=WINDRES");
    println!("cargo::rerun-if-env-changed=RC");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let manifest = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let ico = manifest.join("../../brand/out/icons/StepStream.ico");
    println!("cargo::rerun-if-changed={}", ico.display());
    if !ico.is_file() {
        println!(
            "cargo::warning=no {}: stepcraft-visualizer.exe gets no icon",
            ico.display()
        );
        return;
    }
    let ico = std::fs::canonicalize(&ico).unwrap_or(ico);
    let out = PathBuf::from(std::env::var("OUT_DIR").expect("OUT_DIR"));
    let rc = out.join("stepcraft.rc");
    std::fs::write(&rc, rc_script(&ico)).expect("writing stepcraft.rc");

    let msvc = std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc");
    let linked = if msvc {
        compile_msvc(&rc, &out)
    } else {
        compile_gnu(&rc, &out)
    };
    match linked {
        Ok(obj) => {
            println!("cargo::rustc-link-arg-bins={}", obj.display());
            println!("cargo::rustc-cfg=stepcraft_exe_icon");
        }
        Err(e) => println!("cargo::warning=stepcraft-visualizer.exe gets no icon: {e}"),
    }
}

/// A string for an `.rc` file: quoted, backslashes and quotes escaped.
fn rc_str(s: &str) -> String {
    format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\"\""))
}

fn version_part(name: &str) -> u16 {
    std::env::var(name)
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(0)
}

/// The resource script: icon 1 and a VERSIONINFO block. Plain numbers
/// instead of `winver.h` names, so no include path is needed.
fn rc_script(ico: &Path) -> String {
    let (major, minor, patch) = (
        version_part("CARGO_PKG_VERSION_MAJOR"),
        version_part("CARGO_PKG_VERSION_MINOR"),
        version_part("CARGO_PKG_VERSION_PATCH"),
    );
    // A dated release, `20270105.907.0`: each field holds 16 bits, so the date
    // is split (2027,105,907,0) and the text is the label, `20270105_0907`.
    let date: u32 = std::env::var("CARGO_PKG_VERSION_MAJOR")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(0);
    let (numbers, version) = if date >= 20000101 {
        (
            format!("{},{},{minor},{patch}", date / 10_000, date % 10_000),
            format!("{date}_{minor:04}"),
        )
    } else {
        (
            format!("{major},{minor},{patch},0"),
            format!("{major}.{minor}.{patch}"),
        )
    };
    // Forward slashes work for both windres and rc.exe.
    let ico = ico.to_string_lossy().replace('\\', "/");
    let strings = [
        ("CompanyName", "The StepStream authors"),
        ("FileDescription", "StepStream Visualizer"),
        ("FileVersion", version.as_str()),
        ("InternalName", "stepcraft-visualizer"),
        (
            "LegalCopyright",
            "Copyright (c) the StepStream authors. MIT licensed.",
        ),
        ("OriginalFilename", "stepcraft-visualizer.exe"),
        ("ProductName", "StepStream"),
        ("ProductVersion", version.as_str()),
    ];
    let mut s = format!(
        "1 ICON {}\n\n\
         1 VERSIONINFO\n\
         FILEVERSION {numbers}\n\
         PRODUCTVERSION {numbers}\n\
         FILEFLAGSMASK 0x3f\n\
         FILEFLAGS 0x0\n\
         FILEOS 0x40004\n\
         FILETYPE 0x1\n\
         FILESUBTYPE 0x0\n\
         BEGIN\n  BLOCK \"StringFileInfo\"\n  BEGIN\n    BLOCK \"040904B0\"\n    BEGIN\n",
        rc_str(&ico)
    );
    for (k, v) in strings {
        s.push_str(&format!("      VALUE {}, {}\n", rc_str(k), rc_str(v)));
    }
    s.push_str(
        "    END\n  END\n  BLOCK \"VarFileInfo\"\n  BEGIN\n    VALUE \"Translation\", 0x409, 1200\n  END\nEND\n",
    );
    s
}

fn run(mut cmd: Command) -> Result<(), String> {
    let shown = format!("{cmd:?}");
    let out = cmd.output().map_err(|e| format!("{shown}: {e}"))?;
    if out.status.success() {
        Ok(())
    } else {
        Err(format!(
            "{shown} failed: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ))
    }
}

/// `windres` candidates for this target, most specific first.
fn windres_candidates() -> Vec<String> {
    if let Ok(w) = std::env::var("WINDRES") {
        return vec![w];
    }
    let arch = std::env::var("CARGO_CFG_TARGET_ARCH").unwrap_or_default();
    let prefix = match arch.as_str() {
        "x86" => "i686-w64-mingw32",
        "aarch64" => "aarch64-w64-mingw32",
        _ => "x86_64-w64-mingw32",
    };
    vec![format!("{prefix}-windres"), "windres".into()]
}

fn compile_gnu(rc: &Path, out: &Path) -> Result<PathBuf, String> {
    let obj = out.join("stepcraft-res.o");
    let mut errors = Vec::new();
    for tool in windres_candidates() {
        let mut cmd = Command::new(&tool);
        cmd.arg("--input")
            .arg(rc)
            .arg("--input-format=rc")
            .arg("--output-format=coff")
            .arg("--output")
            .arg(&obj);
        match run(cmd) {
            Ok(()) => return Ok(obj),
            Err(e) => errors.push(e),
        }
    }
    Err(errors.join("; "))
}

/// The newest `rc.exe` of an installed Windows 10/11 SDK.
fn sdk_rc() -> Option<PathBuf> {
    let arch = match std::env::var("CARGO_CFG_TARGET_ARCH").as_deref() {
        Ok("x86") => "x86",
        Ok("aarch64") => "arm64",
        _ => "x64",
    };
    let roots = [
        std::env::var_os("ProgramFiles(x86)"),
        std::env::var_os("ProgramFiles"),
    ];
    let mut found: Vec<PathBuf> = roots
        .into_iter()
        .flatten()
        .map(|r| PathBuf::from(r).join("Windows Kits").join("10").join("bin"))
        .filter_map(|bin| std::fs::read_dir(bin).ok())
        .flat_map(|d| d.flatten().map(|e| e.path()))
        .map(|v| v.join(arch).join("rc.exe"))
        .filter(|p| p.is_file())
        .collect();
    // Version folders (10.0.22621.0, ...) sort by name well enough.
    found.sort();
    found.pop()
}

fn compile_msvc(rc: &Path, out: &Path) -> Result<PathBuf, String> {
    let res = out.join("stepcraft.res");
    let mut tools: Vec<PathBuf> = Vec::new();
    if let Some(r) = std::env::var_os("RC") {
        tools.push(r.into());
    }
    tools.push("rc.exe".into());
    tools.extend(sdk_rc());
    let mut errors = Vec::new();
    for tool in tools {
        let mut cmd = Command::new(&tool);
        cmd.arg("/nologo").arg("/fo").arg(&res).arg(rc);
        match run(cmd) {
            Ok(()) => return Ok(res),
            Err(e) => errors.push(e),
        }
    }
    Err(errors.join("; "))
}
