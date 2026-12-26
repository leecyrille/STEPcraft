//! Holding the display's frame rate during songs (docs/SPEC.md "Holding the
//! frame rate"). Two things give way, never the notes, judgments or timing:
//!
//! 1. **The processor's rest.** Measured on a Raspberry Pi 4 (Dec 2026): the
//!    game needs under half of each frame, so Linux slowed the processor down
//!    between frames, and the next one then came too late: 56 to 59 fps on a
//!    60 Hz display, from a machine that draws 140 when allowed to. A thread
//!    that only runs when nothing else wants the processor ([`KeepAwake`])
//!    keeps the clock up, and the same songs hold 60.0.
//! 2. **The background**, one step at a time, where the machine really is too
//!    slow: first the song's video, then the visualizer ([`Detail`]).

use std::collections::VecDeque;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// A second this far under the target is a slow one (60 fps: 58 or less).
const SLACK: f32 = 0.97;
/// This many slow seconds of the last [`WINDOW`] ask for a step down.
const SLOW: usize = 3;
const WINDOW: usize = 5;
/// Seconds not judged after a song starts or a step down.
const SETTLE_S: f64 = 2.0;
/// Songs that needed a step down before it is remembered: one bad song may
/// have been something else running.
const STRIKES: u32 = 2;
/// Where what was learned is kept, in the config folder.
const FILE: &str = "performance.json";

/// How much the background of a song may cost.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Detail {
    /// As the settings ask.
    #[default]
    Full,
    /// The visualizer softer (half the width and height) and with half the
    /// frame budget.
    Light,
    /// As on the Low tier: no projectM or video, the song's picture instead
    /// (from the next song on; the built-in lines until then).
    Still,
}

impl Detail {
    fn less(self) -> Option<Self> {
        match self {
            Detail::Full => Some(Detail::Light),
            Detail::Light => Some(Detail::Still),
            Detail::Still => None,
        }
    }

    /// How sharp the visualizer's layer is drawn.
    pub fn layer(self) -> f32 {
        if self == Detail::Full {
            1.0
        } else {
            0.5
        }
    }

    /// How much of its usual frame budget projectM gets.
    pub fn budget(self) -> f32 {
        self.layer()
    }
}

/// What was learned about one GPU, screen size and frame rate with one
/// version of the game. A new version tries full detail again.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
struct Learned {
    #[serde(rename = "for")]
    key: String,
    version: String,
    detail: Detail,
    #[serde(default)]
    no_video: bool,
}

/// What a song's background may show.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Allowed {
    detail: Detail,
    no_video: bool,
}

/// Watches the frame rate in songs and steps down to hold it.
#[derive(Debug, Default)]
pub struct Pace {
    path: Option<PathBuf>,
    key: String,
    now: Allowed,
    /// What the current song started with.
    before: Allowed,
    strikes: u32,
    in_song: bool,
    settle_until: f64,
    second: Option<(f64, u32)>,
    slow: VecDeque<bool>,
    awake: KeepAwake,
    /// This machine is known to need [`KeepAwake`], or was seen to.
    needs_awake: bool,
}

/// What [`Pace::frame`] needs to know about the frame.
#[derive(Debug, Clone, Copy)]
pub struct Now {
    pub time: f64,
    /// A song is on screen (playing, paused or loading).
    pub in_song: bool,
    /// Its notes are moving: the frame rate counts.
    pub playing: bool,
    /// It plays a video.
    pub video: bool,
    /// Somebody is playing or using the menus.
    pub in_use: bool,
    /// Frames per second to hold.
    pub target: f32,
    /// The background may give way (`video.auto_detail`).
    pub auto: bool,
}

impl Pace {
    /// `small`: a board that needs keeping awake from the start.
    pub fn new(dir: &Path, small: bool) -> Self {
        Pace {
            path: Some(dir.join(FILE)),
            needs_awake: small,
            ..Pace::default()
        }
    }

    pub fn detail(&self) -> Detail {
        self.now.detail
    }

    /// Whether songs may play their videos.
    pub fn videos(&self) -> bool {
        !self.now.no_video && self.now.detail != Detail::Still
    }

    /// The machine and what it's asked to do; another one starts over with
    /// what is remembered for it.
    pub fn set_machine(&mut self, gpu: &str, size: [u32; 2], target: f32) {
        let key = format!("{gpu} {}x{} {target:.0} fps", size[0], size[1]);
        if key == self.key {
            return;
        }
        self.key = key;
        self.strikes = 0;
        self.now = self
            .path
            .as_ref()
            .and_then(|p| std::fs::read(p).ok())
            .and_then(|b| serde_json::from_slice::<Learned>(&b).ok())
            .filter(|l| l.key == self.key && l.version == env!("CARGO_PKG_VERSION"))
            .map_or(Allowed::default(), |l| Allowed {
                detail: l.detail,
                no_video: l.no_video,
            });
        self.before = self.now;
        if self.now != Allowed::default() {
            log::info!("background: {:?} (learned before)", self.now);
        }
    }

    /// Call once per frame.
    pub fn frame(&mut self, now: Now) {
        if now.in_song != self.in_song {
            self.in_song = now.in_song;
            if now.in_song {
                self.before = self.now;
            } else {
                self.song_over();
            }
        }
        if !now.auto && self.now != Allowed::default() {
            self.now = Allowed::default();
            self.before = self.now;
            self.strikes = 0;
        }
        self.awake
            .set(self.needs_awake && (now.playing || now.in_use));
        if !now.playing {
            self.second = None;
            self.slow.clear();
            self.settle_until = now.time + SETTLE_S;
            return;
        }
        if now.time < self.settle_until {
            return;
        }
        let (since, frames) = self.second.get_or_insert((now.time, 0));
        let span = now.time - *since;
        if span < 1.0 {
            *frames += 1;
            return;
        }
        let fps = (f64::from(*frames + 1) / span) as f32;
        self.second = Some((now.time, 0));
        self.slow.push_back(fps < now.target * SLACK);
        if self.slow.len() > WINDOW {
            self.slow.pop_front();
        }
        if self.slow.iter().filter(|s| **s).count() >= SLOW {
            self.step_down(fps, &now);
        }
    }

    fn step_down(&mut self, fps: f32, now: &Now) {
        self.slow.clear();
        self.second = None;
        self.settle_until = now.time + SETTLE_S;
        let target = now.target;
        if !self.needs_awake && KeepAwake::useful() {
            self.needs_awake = true;
            log::info!("{fps:.0} fps of {target:.0}: keeping the processor awake");
        } else if now.auto && now.video && self.videos() {
            self.now.no_video = true;
            log::info!("{fps:.0} fps of {target:.0}: no videos behind songs");
        } else if let Some(less) = self.now.detail.less().filter(|_| now.auto) {
            self.now.detail = less;
            log::info!("{fps:.0} fps of {target:.0}: background detail now {less:?}");
        }
    }

    /// A step down lasts for the song; the second song to need one makes it
    /// stay (until the machine, screen, frame rate or game version changes).
    fn song_over(&mut self) {
        if self.now == self.before {
            return;
        }
        self.strikes += 1;
        if self.strikes < STRIKES {
            self.now = self.before;
            return;
        }
        self.strikes = 0;
        let learned = Learned {
            key: self.key.clone(),
            version: env!("CARGO_PKG_VERSION").into(),
            detail: self.now.detail,
            no_video: self.now.no_video,
        };
        let (Some(path), Ok(bytes)) = (&self.path, serde_json::to_vec_pretty(&learned)) else {
            return;
        };
        if let Err(e) = stepcraft_config::atomic_write(path, &bytes) {
            log::warn!("cannot save {}: {e}", path.display());
        }
    }
}

/// Counts late frames for the log.
#[derive(Debug, Default)]
pub struct LateFrames {
    late: u32,
    longest: f64,
}

impl LateFrames {
    /// `dt`: seconds since the frame before.
    pub fn frame(&mut self, dt: f64, target: f32) {
        if dt * f64::from(target) > 1.5 {
            self.late += 1;
        }
        self.longest = self.longest.max(dt);
    }

    /// Late frames and the longest in ms since the last call.
    pub fn take(&mut self) -> (u32, f64) {
        let t = std::mem::take(self);
        (t.late, t.longest * 1000.0)
    }
}

pub use awake::KeepAwake;

#[cfg(all(target_os = "linux", target_arch = "aarch64"))]
mod awake {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;
    use std::thread::JoinHandle;

    /// Keeps the processor's clock up while on: a thread of the kernel's
    /// idle class spins, so everything else goes first. ARM boards only:
    /// they have the slow clocks, and mostly no battery. Nothing is changed
    /// on the system, and it ends with the game. (Tried on the Pi 4 instead:
    /// spinning 60% of the time didn't help, a real-time priority for the
    /// game made it worse, and its kernel has no utilisation clamping.)
    #[derive(Debug, Default)]
    pub struct KeepAwake {
        on: Arc<AtomicBool>,
        thread: Option<JoinHandle<()>>,
        failed: bool,
    }

    impl KeepAwake {
        /// Whether the clock may drop between frames here.
        pub fn useful() -> bool {
            std::fs::read_to_string("/sys/devices/system/cpu/cpu0/cpufreq/scaling_governor")
                .is_ok_and(|g| g.trim() != "performance")
        }

        pub fn set(&mut self, on: bool) {
            if self.failed || on == self.on.load(Ordering::Relaxed) {
                return;
            }
            if on && self.thread.is_none() {
                if !Self::useful() {
                    self.failed = true;
                    return;
                }
                self.on.store(true, Ordering::Relaxed);
                let flag = self.on.clone();
                let spin = move || {
                    // SAFETY: plain call on this thread; `sched_param` is
                    // plain data.
                    let idle = unsafe {
                        let p: libc::sched_param = std::mem::zeroed();
                        libc::sched_setscheduler(0, libc::SCHED_IDLE, &p) == 0
                    };
                    if !idle {
                        log::warn!("cannot keep the processor awake at idle priority");
                        return;
                    }
                    while flag.load(Ordering::Relaxed) {
                        for _ in 0..2000 {
                            std::hint::spin_loop();
                        }
                    }
                };
                match std::thread::Builder::new()
                    .name("keep-awake".into())
                    .spawn(spin)
                {
                    Ok(t) => self.thread = Some(t),
                    Err(e) => {
                        log::warn!("keep-awake thread: {e}");
                        self.failed = true;
                    }
                }
            } else {
                self.on.store(on, Ordering::Relaxed);
                if let Some(t) = self.thread.take() {
                    let _ = t.join();
                }
            }
        }
    }

    impl Drop for KeepAwake {
        fn drop(&mut self) {
            self.set(false);
        }
    }
}

#[cfg(not(all(target_os = "linux", target_arch = "aarch64")))]
mod awake {
    /// Only needed on ARM boards.
    #[derive(Debug, Default)]
    pub struct KeepAwake;

    impl KeepAwake {
        pub fn useful() -> bool {
            false
        }

        pub fn set(&mut self, _on: bool) {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Run {
        pace: Pace,
        t: f64,
        video: bool,
    }

    impl Run {
        fn new(dir: &Path) -> Self {
            let mut pace = Pace::new(dir, false);
            // As if it was already tried: these tests are about the detail.
            pace.needs_awake = true;
            pace.set_machine("GPU", [1280, 720], 60.0);
            Run {
                pace,
                t: 0.0,
                video: false,
            }
        }

        fn play(&mut self, fps: f64, seconds: f64) {
            self.go(fps, seconds, true, true);
        }

        fn go(&mut self, fps: f64, seconds: f64, song: bool, auto: bool) {
            let end = self.t + seconds;
            while self.t < end {
                self.pace.frame(Now {
                    time: self.t,
                    in_song: song,
                    playing: song,
                    video: self.video && self.pace.videos(),
                    in_use: false,
                    target: 60.0,
                    auto,
                });
                self.t += 1.0 / fps;
            }
        }

        fn menu(&mut self) {
            self.go(60.0, 1.0, false, true);
        }
    }

    #[test]
    fn steps_down_only_while_too_slow() {
        let dir = tempfile::tempdir().unwrap();
        let mut r = Run::new(dir.path());
        r.menu();
        r.play(60.0, 20.0);
        assert_eq!(r.pace.detail(), Detail::Full);
        // One slow second is a hiccup.
        r.play(40.0, 1.0);
        r.play(60.0, 10.0);
        assert_eq!(r.pace.detail(), Detail::Full);
        r.play(50.0, 5.0);
        assert_eq!(r.pace.detail(), Detail::Light);
        r.play(60.0, 20.0);
        assert_eq!(r.pace.detail(), Detail::Light);
        r.play(50.0, 30.0);
        assert_eq!(r.pace.detail(), Detail::Still);
    }

    #[test]
    fn the_second_slow_song_is_remembered() {
        let dir = tempfile::tempdir().unwrap();
        let mut r = Run::new(dir.path());
        r.menu();
        r.play(50.0, 7.0);
        r.menu();
        assert_eq!(r.pace.detail(), Detail::Full, "one bad song");
        r.play(50.0, 7.0);
        r.menu();
        assert_eq!(r.pace.detail(), Detail::Light);
        // The next start knows, for this screen and frame rate only.
        let mut r = Run::new(dir.path());
        assert_eq!(r.pace.detail(), Detail::Light);
        r.pace.set_machine("GPU", [1920, 1080], 60.0);
        assert_eq!(r.pace.detail(), Detail::Full);
        r.pace.set_machine("GPU", [1280, 720], 120.0);
        assert_eq!(r.pace.detail(), Detail::Full);
    }

    #[test]
    fn a_song_video_goes_before_the_visualizer() {
        let dir = tempfile::tempdir().unwrap();
        let mut r = Run::new(dir.path());
        r.video = true;
        for _ in 0..2 {
            r.menu();
            assert!(r.pace.videos());
            r.play(50.0, 6.0);
            assert!(!r.pace.videos());
            r.play(60.0, 10.0);
        }
        r.menu();
        // Remembered, and other songs keep their full visualizer.
        let r = Run::new(dir.path());
        assert!(!r.pace.videos());
        assert_eq!(r.pace.detail(), Detail::Full);
    }

    #[test]
    fn switched_off_it_leaves_the_background_alone() {
        let dir = tempfile::tempdir().unwrap();
        let mut r = Run::new(dir.path());
        r.menu();
        r.go(30.0, 30.0, true, false);
        assert_eq!(r.pace.detail(), Detail::Full);
        r.play(30.0, 10.0);
        assert_ne!(r.pace.detail(), Detail::Full);
        r.go(30.0, 1.0, true, false);
        assert_eq!(r.pace.detail(), Detail::Full);
    }

    #[test]
    fn late_frames() {
        let mut l = LateFrames::default();
        for dt in [0.0167, 0.0166, 0.0334, 0.0167] {
            l.frame(dt, 60.0);
        }
        let (n, ms) = l.take();
        assert_eq!(n, 1);
        assert!((ms - 33.4).abs() < 0.01);
        assert_eq!(l.take(), (0, 0.0));
    }
}
