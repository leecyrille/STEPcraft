//! STEPcraft cabinet and pad lights.
//!
//! One [`LightState`] (marquee, bass, four pads' arrows and Start) is fed
//! by the game every frame through [`Lights::set`]; a worker thread sends
//! it to every configured output when it changes:
//! - [`sextet`]: StepMania's SextetStream lines, to a file / named pipe
//!   or a serial port (LitBoard, Arduino sketches);
//! - [`wled`]: WLED's UDP realtime protocol (DRGB / DNRGB / WARLS);
//! - [`e131`]: E1.31 / sACN, unicast or multicast.
//!
//! LED strips map lights to LED ranges ([`leds`]) and colour them with the
//! theme's player and accent colours ([`Palette`]).

pub mod e131;
pub mod leds;
mod output;
pub mod pattern;
pub mod sextet;
pub mod state;
pub mod wled;

use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use serde::Serialize;
use stepcraft_config::LightsSettings;

pub use leds::Palette;
pub use output::{default_sextet_path, OutputStatus};
pub use state::{button, cabinet, light_index, LightState, LIGHT_COUNT};

/// What the lights are doing, for Settings and MCP.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct LightsStatus {
    /// `lights.enabled`.
    pub enabled: bool,
    /// Seconds of test pattern left (0 = not testing).
    pub testing_s: f32,
    /// One entry per configured output.
    pub outputs: Vec<OutputStatus>,
    /// The lights that are on.
    pub lit: Vec<&'static str>,
}

enum Msg {
    Configure(LightsSettings, Palette, PathBuf),
    Set(LightState),
    Test(f32),
}

/// The lights runtime: a worker thread owning the outputs. Dropping it
/// turns every light off and closes the outputs.
pub struct Lights {
    tx: Option<Sender<Msg>>,
    status: Arc<Mutex<LightsStatus>>,
    worker: Option<JoinHandle<()>>,
    last_set: LightState,
}

impl Default for Lights {
    fn default() -> Self {
        Lights::new()
    }
}

impl Lights {
    /// Start the worker, with no outputs until [`Lights::configure`].
    pub fn new() -> Lights {
        let (tx, rx) = mpsc::channel();
        let status = Arc::new(Mutex::new(LightsStatus::default()));
        let st = status.clone();
        let worker = std::thread::Builder::new()
            .name("lights".into())
            .spawn(move || run(rx, st))
            .ok();
        Lights {
            tx: Some(tx),
            status,
            worker,
            last_set: LightState::OFF,
        }
    }

    fn send(&self, m: Msg) {
        if let Some(tx) = &self.tx {
            let _ = tx.send(m);
        }
    }

    /// Apply settings and colours. Outputs whose config is unchanged stay
    /// open. Relative SextetStream file paths are under `base`.
    pub fn configure(&self, settings: &LightsSettings, palette: Palette, base: &Path) {
        self.send(Msg::Configure(
            settings.clone(),
            palette,
            base.to_path_buf(),
        ));
    }

    /// The lights to show now. Cheap when unchanged.
    pub fn set(&mut self, state: LightState) {
        if state != self.last_set {
            self.last_set = state;
            self.send(Msg::Set(state));
        }
    }

    /// Run the test pattern for `seconds` on every output, even when
    /// lights are disabled.
    pub fn test(&self, seconds: f32) {
        self.send(Msg::Test(seconds.clamp(0.0, 120.0)));
    }

    /// A snapshot of the outputs.
    pub fn status(&self) -> LightsStatus {
        self.status.lock().map(|s| s.clone()).unwrap_or_default()
    }
}

impl Drop for Lights {
    fn drop(&mut self) {
        self.tx = None;
        if let Some(w) = self.worker.take() {
            let _ = w.join();
        }
    }
}

/// Configure, run the test pattern for `seconds` and report: for tools
/// that run without the game (the MCP server).
pub fn run_test(
    settings: &LightsSettings,
    palette: Palette,
    base: &Path,
    seconds: f32,
) -> LightsStatus {
    let lights = Lights::new();
    lights.configure(settings, palette, base);
    lights.test(seconds);
    std::thread::sleep(Duration::from_secs_f32(seconds.clamp(0.0, 120.0)));
    let status = lights.status();
    drop(lights);
    status
}

fn run(rx: Receiver<Msg>, status: Arc<Mutex<LightsStatus>>) {
    let mut settings = LightsSettings::default();
    let mut palette = Palette::default();
    let mut outputs: Vec<output::Output> = Vec::new();
    let mut state = LightState::OFF;
    let mut test: Option<(Instant, f32)> = None;
    let mut open = false;
    loop {
        // Wake at least every 20 ms for keepalives, retries and the test
        // pattern; handle every queued message first.
        let first = match rx.recv_timeout(Duration::from_millis(20)) {
            Ok(m) => Some(m),
            Err(RecvTimeoutError::Timeout) => None,
            Err(RecvTimeoutError::Disconnected) => break,
        };
        for m in first.into_iter().chain(rx.try_iter()) {
            match m {
                Msg::Configure(s, p, base) => {
                    if s.drivers != settings.drivers {
                        for o in &mut outputs {
                            o.shut_down(&palette);
                        }
                        outputs = s
                            .drivers
                            .iter()
                            .map(|d| output::Output::new(d.clone(), &base))
                            .collect();
                        open = false;
                    }
                    settings = s;
                    palette = p;
                }
                Msg::Set(s) => state = s,
                Msg::Test(secs) => test = (secs > 0.0).then(|| (Instant::now(), secs)),
            }
        }
        let now = Instant::now();
        let testing = test.and_then(|(start, secs)| {
            let t = now.duration_since(start).as_secs_f32();
            (t < secs).then_some((t, secs - t))
        });
        if testing.is_none() {
            test = None;
        }
        let shown = match testing {
            Some((t, _)) => pattern::test_pattern(t),
            None if settings.enabled => state,
            None => LightState::OFF,
        };
        if settings.enabled || testing.is_some() {
            for o in &mut outputs {
                o.update(&shown, &palette, now);
            }
            open = true;
        } else if open {
            for o in &mut outputs {
                o.shut_down(&palette);
            }
            open = false;
        }
        if let Ok(mut st) = status.lock() {
            *st = LightsStatus {
                enabled: settings.enabled,
                testing_s: testing.map_or(0.0, |(_, left)| left),
                outputs: outputs.iter().map(output::Output::status).collect(),
                lit: shown.lit(),
            };
        }
    }
    for o in &mut outputs {
        o.shut_down(&palette);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use stepcraft_config::LightsDriver;

    #[test]
    fn worker_writes_the_test_pattern_and_turns_off_on_drop() {
        let dir = tempfile::tempdir().unwrap();
        let settings = LightsSettings {
            enabled: false,
            ahead_ms: 50,
            drivers: vec![LightsDriver::SextetFile {
                path: "out.txt".into(),
            }],
        };
        let status = run_test(&settings, Palette::default(), dir.path(), 0.5);
        assert!(!status.enabled);
        assert!(status.outputs[0].connected, "{status:?}");
        assert!(status.outputs[0].frames >= 2, "{status:?}");
        let text = std::fs::read_to_string(dir.path().join("out.txt")).unwrap();
        let lines: Vec<&str> = text.lines().collect();
        // Marquee UL alone first, then UR; all off at the end.
        assert_eq!(lines[0], "A@@@@@@@@@@@@");
        assert_eq!(lines[1], "B@@@@@@@@@@@@");
        assert_eq!(*lines.last().unwrap(), "@@@@@@@@@@@@@");
    }

    #[test]
    fn enabled_lights_follow_set() {
        let dir = tempfile::tempdir().unwrap();
        let mut lights = Lights::new();
        lights.configure(
            &LightsSettings {
                enabled: true,
                ahead_ms: 50,
                drivers: vec![LightsDriver::SextetFile {
                    path: "out.txt".into(),
                }],
            },
            Palette::default(),
            dir.path(),
        );
        let mut s = LightState::OFF;
        s.pads[1][button::LEFT] = true;
        lights.set(s);
        let deadline = Instant::now() + Duration::from_secs(3);
        while lights.status().lit != vec!["p2_left"] && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        drop(lights);
        let text = std::fs::read_to_string(dir.path().join("out.txt")).unwrap();
        assert!(text.contains("@@@@@@@@@A@@@\n"), "{text}");
    }
}
