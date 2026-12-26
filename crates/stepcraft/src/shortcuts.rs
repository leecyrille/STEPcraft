//! `stepcraft shortcuts`: the launchers of docs/SPEC.md "Locked and
//! Unlocked launchers", "Launchers for one and two pads" and "Kiosk" as OS shortcuts with the StepStream icon.
//!
//! * Windows: `StepStream Locked.lnk` and so on, on the desktop and
//!   in the Start menu, made by PowerShell's `WScript.Shell` COM object (no unsafe code, nothing to link). Their icon is the one
//!   embedded in `stepcraft.exe` (`stepcraft.exe,0`, see `build.rs`); an exe
//!   built without it gets `brand/out/icons/StepStream.ico` copied next to
//!   the config instead.
//! * Linux and others: freedesktop `.desktop` files in the applications menu
//!   (`$XDG_DATA_HOME/applications`) and on the desktop, with `Icon=` the
//!   app icon installed as a 256 px PNG next to the config
//!   (`<config>/stepcraft.png`, from `brand/out/icons/StepStream-icon-1024.png`).

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};

/// What to create.
#[derive(Debug, Clone, Default)]
pub struct Options {
    /// Only write into this folder.
    pub dir: Option<PathBuf>,
    pub desktop: bool,
    pub menu: bool,
    /// Passed on as `--config-dir` so the shortcuts use the same config.
    pub config_dir: Option<PathBuf>,
}

/// The launchers: (display name, file stem, flags, description).
pub const LAUNCHERS: [(&str, &str, &str, &str); 7] = [
    (
        "StepStream Locked",
        "stepcraft-locked",
        "--locked",
        "StepStream: pick a preset and play",
    ),
    (
        "StepStream Unlocked",
        "stepcraft-unlocked",
        "--unlocked",
        "StepStream with presets editing and settings",
    ),
    (
        "StepStream 1 Pad + Profiles",
        "stepcraft-1-pad",
        "--unlocked --pads=1",
        "StepStream for one pad, with profiles and settings",
    ),
    (
        "StepStream 2 Pads + Profiles",
        "stepcraft-2-pads",
        "--unlocked --pads=2",
        "StepStream for two pads, with profiles and settings",
    ),
    (
        "StepStream Kiosk 1 Pad",
        "stepcraft-kiosk-1-pad",
        "--kiosk --pads=1",
        "StepStream for a public cabinet with one pad",
    ),
    (
        "StepStream Kiosk 2 Pad",
        "stepcraft-kiosk-2-pad",
        "--kiosk --pads=2",
        "StepStream for a public cabinet with two pads",
    ),
    (
        "StepStream Kiosk All Pads",
        "stepcraft-kiosk-all-pads",
        "--kiosk",
        "StepStream for a public cabinet, every play mode",
    ),
];

/// Wraps a PNG in a one-image ICO (Windows Vista+ reads PNG entries).
pub fn png_to_ico(png: &[u8], size: u32) -> Vec<u8> {
    let dim = if size >= 256 { 0 } else { size as u8 };
    let mut out = Vec::with_capacity(22 + png.len());
    out.extend(0u16.to_le_bytes()); // reserved
    out.extend(1u16.to_le_bytes()); // type: icon
    out.extend(1u16.to_le_bytes()); // one image
    out.extend([dim, dim, 0, 0]); // width, height, colours, reserved
    out.extend(1u16.to_le_bytes()); // planes
    out.extend(32u16.to_le_bytes()); // bits per pixel
    out.extend((png.len() as u32).to_le_bytes());
    out.extend(22u32.to_le_bytes()); // data offset
    out.extend_from_slice(png);
    out
}

/// The app icon as a `size` x `size` PNG, if installed (see
/// [`crate::logo::find_icon`]).
fn icon_png(size: u32) -> Option<Vec<u8>> {
    let img = crate::logo::find_icon(size)?;
    let mut bytes = Vec::new();
    img.write_to(
        &mut std::io::Cursor::new(&mut bytes),
        image::ImageFormat::Png,
    )
    .ok()?;
    Some(bytes)
}

/// The Windows shortcut icon file: none when the exe carries the icon
/// (the shortcuts then use `stepcraft.exe,0`), else the shipped multi-size
/// `StepStream.ico` (or the PNG icon wrapped in an ICO).
fn windows_icon_file(exe_has_icon: bool) -> Option<Vec<u8>> {
    if exe_has_icon {
        return None;
    }
    crate::assets::find_image(crate::assets::ICON_ICO)
        .and_then(|p| std::fs::read(p).ok())
        .or_else(|| icon_png(256).map(|png| png_to_ico(&png, 256)))
}

/// Writes the shortcut icon into `cfg_dir` (`stepcraft.ico` on Windows, else
/// `stepcraft.png`). `None` if there is nothing to write: the Windows exe
/// has its own icon, or no icon is installed.
fn write_icon(cfg_dir: &Path, windows: bool) -> Option<PathBuf> {
    let (name, bytes) = if windows {
        (
            "stepcraft.ico",
            windows_icon_file(cfg!(stepcraft_exe_icon))?,
        )
    } else {
        ("stepcraft.png", icon_png(256)?)
    };
    let p = cfg_dir.join(name);
    match std::fs::write(&p, bytes) {
        // `.desktop` files need an absolute path (canonicalize would give
        // Windows a `\\?\` path, which shortcuts don't take).
        Ok(()) if !windows => Some(std::fs::canonicalize(&p).unwrap_or(p)),
        Ok(()) => Some(p),
        Err(e) => {
            log::warn!("icon {}: {e}", p.display());
            None
        }
    }
}

/// Quotes one argument for a `.desktop` `Exec=` line.
fn exec_quote(s: &str) -> String {
    let mut out = String::from("\"");
    for c in s.chars() {
        if matches!(c, '"' | '`' | '$' | '\\') {
            out.push('\\');
        }
        out.push(c);
    }
    out.push('"');
    // `%` is a field code in Exec; a literal one is written `%%`.
    out.replace('%', "%%")
}

/// A freedesktop `.desktop` entry for one launcher.
pub fn desktop_entry(
    name: &str,
    comment: &str,
    exe: &Path,
    args: &[String],
    icon: Option<&Path>,
) -> String {
    let mut exec = exec_quote(&exe.to_string_lossy());
    for a in args {
        exec.push(' ');
        exec.push_str(&exec_quote(a));
    }
    let mut s = format!(
        "[Desktop Entry]\nType=Application\nVersion=1.0\nName={name}\nComment={comment}\nExec={exec}\nTerminal=false\nCategories=Game;\n"
    );
    if let Some(i) = icon {
        s.push_str(&format!("Icon={}\n", i.display()));
    }
    s
}

fn launcher_args(flags: &str, opts: &Options) -> Vec<String> {
    let mut args: Vec<String> = flags.split(' ').map(String::from).collect();
    if let Some(c) = &opts.config_dir {
        let abs = std::fs::canonicalize(c).unwrap_or_else(|_| c.clone());
        args.push("--config-dir".into());
        args.push(abs.to_string_lossy().into_owned());
    }
    args
}

/// Creates the shortcuts; returns the files written.
pub fn create(opts: &Options, cfg_dir: &Path) -> Result<Vec<PathBuf>> {
    let exe = std::env::current_exe().context("finding the stepcraft executable")?;
    if cfg!(windows) {
        create_windows(opts, cfg_dir, &exe)
    } else {
        create_desktop_files(opts, cfg_dir, &exe)
    }
}

fn home() -> Option<PathBuf> {
    std::env::var_os("HOME").map(PathBuf::from)
}

/// The user's desktop folder (`xdg-user-dir DESKTOP`, else `~/Desktop`).
fn desktop_dir() -> Option<PathBuf> {
    if let Ok(out) = std::process::Command::new("xdg-user-dir")
        .arg("DESKTOP")
        .output()
    {
        let p = PathBuf::from(String::from_utf8_lossy(&out.stdout).trim());
        if out.status.success() && p.is_dir() {
            return Some(p);
        }
    }
    home().map(|h| h.join("Desktop")).filter(|p| p.is_dir())
}

fn create_desktop_files(opts: &Options, cfg_dir: &Path, exe: &Path) -> Result<Vec<PathBuf>> {
    let icon = write_icon(cfg_dir, false);
    let mut dirs = Vec::new();
    if let Some(d) = &opts.dir {
        dirs.push(d.clone());
    } else {
        if opts.menu {
            let data = std::env::var_os("XDG_DATA_HOME")
                .map(PathBuf::from)
                .or_else(|| home().map(|h| h.join(".local/share")));
            if let Some(d) = data {
                dirs.push(d.join("applications"));
            }
        }
        if opts.desktop {
            dirs.extend(desktop_dir());
        }
    }
    let mut written = Vec::new();
    for dir in dirs {
        std::fs::create_dir_all(&dir).with_context(|| format!("creating {}", dir.display()))?;
        for (name, stem, flag, comment) in LAUNCHERS {
            let text = desktop_entry(
                name,
                comment,
                exe,
                &launcher_args(flag, opts),
                icon.as_deref(),
            );
            let p = dir.join(format!("{stem}.desktop"));
            std::fs::write(&p, text).with_context(|| format!("writing {}", p.display()))?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let _ = std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755));
            }
            written.push(p);
        }
    }
    Ok(written)
}

/// Quotes a string for a single-quoted PowerShell literal.
fn ps_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "''"))
}

/// The PowerShell script that writes the `.lnk` files and prints their paths.
pub fn windows_script(opts: &Options, exe: &Path, icon: Option<&Path>) -> String {
    let mut folders = Vec::new();
    if let Some(d) = &opts.dir {
        folders.push(ps_quote(&d.to_string_lossy()));
    } else {
        if opts.desktop {
            folders.push("[Environment]::GetFolderPath('Desktop')".to_string());
        }
        if opts.menu {
            folders.push("[Environment]::GetFolderPath('Programs')".to_string());
        }
    }
    let exe_s = exe.to_string_lossy();
    let workdir = exe
        .parent()
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_default();
    let icon_loc = match icon {
        Some(i) => format!("{},0", i.display()),
        None => format!("{exe_s},0"),
    };
    let mut s = String::from(
        "$ErrorActionPreference = 'Stop'\n$sh = New-Object -ComObject WScript.Shell\n",
    );
    for f in folders {
        s.push_str(&format!(
            "$dir = {f}\nNew-Item -ItemType Directory -Force -Path $dir | Out-Null\n"
        ));
        for (name, _, flag, comment) in LAUNCHERS {
            let args = launcher_args(flag, opts)
                .iter()
                .map(|a| {
                    if a.contains(' ') {
                        format!("\"{a}\"")
                    } else {
                        a.clone()
                    }
                })
                .collect::<Vec<_>>()
                .join(" ");
            s.push_str(&format!(
                "$p = Join-Path $dir {lnk}\n$l = $sh.CreateShortcut($p)\n$l.TargetPath = {exe}\n$l.Arguments = {args}\n$l.WorkingDirectory = {wd}\n$l.IconLocation = {icon}\n$l.Description = {desc}\n$l.Save()\nWrite-Output $p\n",
                lnk = ps_quote(&format!("{name}.lnk")),
                exe = ps_quote(&exe_s),
                args = ps_quote(&args),
                wd = ps_quote(&workdir),
                icon = ps_quote(&icon_loc),
                desc = ps_quote(comment),
            ));
        }
    }
    s
}

fn create_windows(opts: &Options, cfg_dir: &Path, exe: &Path) -> Result<Vec<PathBuf>> {
    let icon = write_icon(cfg_dir, true);
    let script = windows_script(opts, exe, icon.as_deref());
    let out = std::process::Command::new("powershell")
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-ExecutionPolicy",
            "Bypass",
            "-Command",
            &script,
        ])
        .output()
        .context("running PowerShell to create the shortcuts")?;
    if !out.status.success() {
        anyhow::bail!(
            "PowerShell failed: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }
    Ok(String::from_utf8_lossy(&out.stdout)
        .lines()
        .map(|l| PathBuf::from(l.trim()))
        .filter(|p| !p.as_os_str().is_empty())
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ico_wraps_png() {
        let ico = png_to_ico(&[0x89, b'P', b'N', b'G'], 256);
        assert_eq!(&ico[..6], &[0, 0, 1, 0, 1, 0]);
        assert_eq!(ico[6], 0, "256 is written as 0");
        assert_eq!(u32::from_le_bytes(ico[14..18].try_into().unwrap()), 4);
        assert_eq!(u32::from_le_bytes(ico[18..22].try_into().unwrap()), 22);
        assert_eq!(&ico[22..], &[0x89, b'P', b'N', b'G']);
    }

    #[test]
    fn desktop_entry_quotes_exec() {
        let e = desktop_entry(
            "StepStream Locked",
            "c",
            Path::new("/opt/step craft/stepcraft"),
            &["--locked".into()],
            Some(Path::new("/x/stepcraft.png")),
        );
        assert!(e.contains("Exec=\"/opt/step craft/stepcraft\" \"--locked\"\n"));
        assert!(e.contains("Name=StepStream Locked\n"));
        assert!(e.contains("Icon=/x/stepcraft.png\n"));
        assert_eq!(exec_quote("a$b\"c%"), "\"a\\$b\\\"c%%\"");
    }

    #[test]
    fn shortcut_icons() {
        // An exe with the embedded icon needs no icon file.
        assert!(windows_icon_file(true).is_none());
        // Otherwise the shipped multi-size ICO (7 sizes, 16-256 px).
        let ico = windows_icon_file(false).expect("brand/out/icons/StepStream.ico");
        assert_eq!(&ico[..4], &[0, 0, 1, 0]);
        assert_eq!(u16::from_le_bytes([ico[4], ico[5]]), 7);
        // Linux: the app icon as a 256 px PNG with an absolute path.
        let dir = tempfile::tempdir().unwrap();
        let p = write_icon(dir.path(), false).expect("icon written");
        assert!(p.is_absolute() && p.ends_with("stepcraft.png"), "{p:?}");
        let img = image::open(&p).unwrap();
        assert_eq!((img.width(), img.height()), (256, 256));
    }

    #[test]
    fn windows_script_has_every_link() {
        let opts = Options {
            dir: Some(PathBuf::from(r"C:\Users\O'Neil\Desktop")),
            desktop: true,
            menu: true,
            config_dir: None,
        };
        let s = windows_script(&opts, Path::new(r"C:\Games\StepStream\stepcraft.exe"), None);
        assert!(s.contains("'StepStream Locked.lnk'"));
        assert!(s.contains("'StepStream Unlocked.lnk'"));
        assert!(s.contains("'StepStream 1 Pad + Profiles.lnk'"));
        assert!(s.contains("$l.Arguments = '--unlocked --pads=2'"));
        assert!(s.contains("'StepStream Kiosk 1 Pad.lnk'"));
        assert!(s.contains("'StepStream Kiosk 2 Pad.lnk'"));
        assert!(s.contains("'StepStream Kiosk All Pads.lnk'"));
        assert!(s.contains("$l.Arguments = '--unlocked'"));
        assert!(s.contains("$l.Arguments = '--kiosk --pads=1'"));
        assert!(s.contains(r"'C:\Users\O''Neil\Desktop'"));
        assert!(s.contains(r"$l.IconLocation = 'C:\Games\StepStream\stepcraft.exe,0'"));
    }
}
