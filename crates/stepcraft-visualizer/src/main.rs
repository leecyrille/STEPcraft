//! `stepcraft-visualizer`: the StepStream visualizer on its own, full screen,
//! listening to the computer's sound.
//!
//! This program is only a starter (a few hundred KB) so the release doesn't
//! carry a second copy of the game: it runs `stepcraft visualizer` from the
//! same folder, passing its own arguments on (e.g. `--pick` to choose the
//! sound source again, `--windowed`).
#![cfg_attr(windows, windows_subsystem = "windows")]

use std::path::PathBuf;
use std::process::{Command, ExitCode};

fn game() -> PathBuf {
    let name = if cfg!(windows) {
        "stepcraft.exe"
    } else {
        "stepcraft"
    };
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.join(name)))
        .filter(|p| p.is_file())
        .unwrap_or_else(|| PathBuf::from(name))
}

fn main() -> ExitCode {
    let given: Vec<String> = std::env::args().skip(1).collect();
    let mut cmd = Command::new(game());
    // --config-dir, --windowed and the rest are global options, so they
    // can follow the subcommand.
    cmd.arg("visualizer").args(&given);
    match cmd.status() {
        Ok(s) if s.success() => ExitCode::SUCCESS,
        Ok(_) => ExitCode::FAILURE,
        Err(e) => {
            eprintln!(
                "stepcraft-visualizer: cannot start {}: {e}",
                game().display()
            );
            ExitCode::FAILURE
        }
    }
}
