// A GUI program on Windows: no console window when double-clicked.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]
//! The double-click launchers in a release folder, `StepStream Locked`,
//! `StepStream Unlocked`, `StepStream 1 Pad + Profiles`, `StepStream Kiosk 2 Pad`
//! and so on (`.exe` on Windows): this one small program, copied under each
//! name by `scripts/package.sh`. It starts the game next to it (`stepcraft` /
//! `stepcraft.exe`) with the options its own file name stands for ([`flags`]),
//! passing any other arguments on. See docs/SPEC.md "Locked and Unlocked
//! launchers", "Launchers for one and two pads" and "Kiosk".

use std::path::Path;
use std::process::Command;

// Windows: the game runs on by itself once the launcher exits.
#[allow(clippy::zombie_processes)]
fn main() {
    let me = std::env::current_exe().unwrap_or_default();
    let flags = flags(&me);
    let game = me
        .parent()
        .unwrap_or_else(|| Path::new("."))
        .join(format!("stepcraft{}", std::env::consts::EXE_SUFFIX));
    let mut cmd = Command::new(&game);
    cmd.args(flags).args(std::env::args_os().skip(1));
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

/// What the file name says, whatever the rest of it is: "kiosk" is `--kiosk`,
/// "unlocked" or "profiles" `--unlocked`, else `--locked`; "1 pad" and
/// "2 pad" add `--pads`.
fn flags(exe: &Path) -> Vec<&'static str> {
    let name = exe
        .file_stem()
        .map(|n| n.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    let mut flags = vec![if name.contains("kiosk") {
        "--kiosk"
    } else if name.contains("unlocked") || name.contains("profiles") {
        "--unlocked"
    } else {
        "--locked"
    }];
    if name.contains("1 pad") {
        flags.push("--pads=1");
    } else if name.contains("2 pad") {
        flags.push("--pads=2");
    }
    flags
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flags_follow_the_file_name() {
        for (name, want) in [
            ("C:/StepStream/StepStream Unlocked.exe", "--unlocked"),
            ("/home/pi/StepStream/StepStream Locked", "--locked"),
            ("D:/Any Name 1 Pad + Profiles.exe", "--unlocked --pads=1"),
            ("D:/Any Name 2 Pads + Profiles.exe", "--unlocked --pads=2"),
            ("D:/Any Name Kiosk 1 Pad.exe", "--kiosk --pads=1"),
            ("D:/Any Name Kiosk 2 Pad.exe", "--kiosk --pads=2"),
            ("D:/Any Name Kiosk All Pads (1).exe", "--kiosk"),
            ("stepcraft-launcher", "--locked"),
        ] {
            assert_eq!(flags(Path::new(name)).join(" "), want, "{name}");
        }
    }
}
