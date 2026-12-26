// A GUI program on Windows: no console window when double-clicked.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]
//! The double-click launchers in a release folder, `STEPcraft Locked`,
//! `STEPcraft Unlocked` and `STEPcraft Kiosk` (`.exe` on Windows): this one
//! small program, copied under each name by `scripts/package.sh`. It starts the
//! game next to it (`stepcraft` / `stepcraft.exe`) with `--unlocked` or
//! `--kiosk` when its own file name says "unlocked" or "kiosk" (whatever the
//! rest of the name is), else `--locked`, passing any other arguments on. See
//! docs/SPEC.md "Locked and Unlocked launchers" and "Kiosk".

use std::path::Path;
use std::process::Command;

// Windows: the game runs on by itself once the launcher exits.
#[allow(clippy::zombie_processes)]
fn main() {
    let me = std::env::current_exe().unwrap_or_default();
    let flag = mode_flag(&me);
    let game = me
        .parent()
        .unwrap_or_else(|| Path::new("."))
        .join(format!("stepcraft{}", std::env::consts::EXE_SUFFIX));
    let mut cmd = Command::new(&game);
    cmd.arg(flag).args(std::env::args_os().skip(1));
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        // Become the game (same process for whatever started us).
        let err = cmd.exec();
        eprintln!("can't start {}: {err}", game.display());
        std::process::exit(1);
    }
    #[cfg(not(unix))]
    {
        if let Err(err) = cmd.spawn() {
            eprintln!("can't start {}: {err}", game.display());
            std::process::exit(1);
        }
    }
}

/// `--unlocked` or `--kiosk` for a launcher named like "STEPcraft Unlocked"
/// or "STEPcraft Kiosk", else `--locked`.
fn mode_flag(exe: &Path) -> &'static str {
    let name = exe
        .file_stem()
        .map(|n| n.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    if name.contains("unlocked") {
        "--unlocked"
    } else if name.contains("kiosk") {
        "--kiosk"
    } else {
        "--locked"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flag_follows_the_file_name() {
        assert_eq!(
            mode_flag(Path::new("C:/Games/STEPcraft/STEPcraft Unlocked.exe")),
            "--unlocked"
        );
        assert_eq!(
            mode_flag(Path::new("/home/pi/STEPcraft/STEPcraft Locked")),
            "--locked"
        );
        assert_eq!(mode_flag(Path::new("D:/Any Name Kiosk.exe")), "--kiosk");
        assert_eq!(mode_flag(Path::new("stepcraft-launcher")), "--locked");
    }
}
