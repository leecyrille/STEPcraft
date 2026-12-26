//! The log and the console window.
//!
//! Release builds on Windows are GUI programs, so starting the game from a
//! shortcut or a front end such as CoinOps opens no console window. The log
//! always goes to `<config>/logs/stepcraft.log` (the previous run's is kept
//! as `stepcraft.prev.log`). Started from a terminal, the game attaches to
//! that terminal so `--help`, subcommands and the log still print there;
//! `--console` opens a console window of its own when there is no terminal.

use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

static START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();

/// Seconds since the program started (since [`attach`] was first called).
pub fn uptime() -> f64 {
    START
        .get_or_init(std::time::Instant::now)
        .elapsed()
        .as_secs_f64()
}

/// Log file name inside `<config>/logs`.
pub const LOG_FILE: &str = "stepcraft.log";
/// The previous run's log.
pub const PREV_LOG_FILE: &str = "stepcraft.prev.log";

/// Windows: gives the process a console for its output when it has none
/// (a GUI-subsystem release build): the terminal it was started from, or
/// with `force` (`--console`) a new console window. Does nothing when
/// output already goes somewhere (a console build, a pipe or a file, as
/// for `stepcraft mcp`), and on other systems.
pub fn attach(force: bool) {
    uptime();
    #[cfg(windows)]
    {
        use windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE;
        use windows_sys::Win32::System::Console::{
            AllocConsole, AttachConsole, GetStdHandle, ATTACH_PARENT_PROCESS, STD_ERROR_HANDLE,
            STD_OUTPUT_HANDLE,
        };
        // SAFETY: plain Win32 calls with constant arguments.
        unsafe {
            let has = |which| {
                let h = GetStdHandle(which);
                !h.is_null() && h != INVALID_HANDLE_VALUE
            };
            if has(STD_OUTPUT_HANDLE) || has(STD_ERROR_HANDLE) {
                return;
            }
            if AttachConsole(ATTACH_PARENT_PROCESS) == 0 && force {
                AllocConsole();
            }
        }
    }
    #[cfg(not(windows))]
    let _ = force;
}

/// Writes each log line to the log file and to stderr (which goes nowhere
/// when there is no console).
struct Tee {
    file: File,
}

impl Write for Tee {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        let _ = std::io::stderr().write_all(buf);
        self.file.write_all(buf)?;
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.file.flush()
    }
}

/// Opens `<dir>/stepcraft.log` for a new run, keeping the last one as
/// `stepcraft.prev.log` (appends instead if another copy of the game has
/// the log open).
fn open_log(dir: &Path) -> std::io::Result<(File, PathBuf)> {
    std::fs::create_dir_all(dir)?;
    let path = dir.join(LOG_FILE);
    let fresh = !path.exists() || std::fs::rename(&path, dir.join(PREV_LOG_FILE)).is_ok();
    let file = OpenOptions::new()
        .create(true)
        .write(true)
        .append(!fresh)
        .truncate(fresh)
        .open(&path)?;
    Ok((file, path))
}

/// Starts logging (level from `RUST_LOG`, default info). With `log_dir`
/// the log is also written to `stepcraft.log` there; returns that file's
/// path.
pub fn init_logging(log_dir: Option<&Path>) -> Option<PathBuf> {
    let mut b = env_logger::Builder::from_env(
        env_logger::Env::default().default_filter_or("info,wgpu=warn,naga=warn"),
    );
    b.format_timestamp_millis();
    let mut written = None;
    if let Some(dir) = log_dir {
        match open_log(dir) {
            Ok((file, path)) => {
                b.target(env_logger::Target::Pipe(Box::new(Tee { file })));
                written = Some(path);
            }
            Err(e) => eprintln!("cannot open the log in {}: {e}", dir.display()),
        }
    }
    b.init();
    log_panics();
    written
}

/// Writes a crash to the log too: a release build on Windows has no console
/// to print it to.
fn log_panics() {
    let print = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        log::error!("{}{info}", crate::report::CRASH_MARK);
        print(info);
    }));
}

/// A fatal start-up error, shown in a message box on Windows (there may be
/// no console to print it to).
pub fn fatal_dialog(err: &anyhow::Error, log: Option<&Path>) {
    #[cfg(windows)]
    {
        let mut msg = format!("StepStream couldn't start:\n\n{err:#}");
        if let Some(p) = log {
            msg.push_str(&format!("\n\nLog: {}", p.display()));
        }
        let _ = sdl3::messagebox::show_simple_message_box(
            sdl3::messagebox::MessageBoxFlag::ERROR,
            "StepStream",
            &msg,
            None,
        );
    }
    #[cfg(not(windows))]
    let _ = (err, log);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn log_rotates_previous_run() {
        let dir = tempfile::tempdir().unwrap();
        let (mut f, p) = open_log(dir.path()).unwrap();
        writeln!(f, "first").unwrap();
        drop(f);
        let (mut f, p2) = open_log(dir.path()).unwrap();
        writeln!(f, "second").unwrap();
        drop(f);
        assert_eq!(p, p2);
        assert_eq!(std::fs::read_to_string(&p).unwrap(), "second\n");
        assert_eq!(
            std::fs::read_to_string(dir.path().join(PREV_LOG_FILE)).unwrap(),
            "first\n"
        );
    }
}
