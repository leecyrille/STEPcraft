//! [`AudioEngine`]: the game-facing API.

use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use crate::backend::{AudioBackend, NullBackend};
use crate::clock::{RawPosition, SongClock};
use crate::cpal_backend::{AudioConfig, CpalBackend};
use crate::error::Result;
use crate::mixer::{Command, Mixer, PreviewConfig, Shared, Volumes};
use crate::sound::{load_async, LoadHandle, Sound};
use crate::synth::Metronome;

struct ClockState {
    clock: SongClock,
    /// Epoch of the last play/seek/stop sent to the mixer.
    epoch: u64,
    /// Transport exists (a song or metronome run was started and not stopped).
    active: bool,
    paused: bool,
    /// Last output latency seen from the device.
    latency: f64,
}

/// Audio output, mixer and song clock.
///
/// ```no_run
/// use stepcraft_audio::{AudioConfig, AudioEngine};
/// let engine = AudioEngine::open(&AudioConfig::default())?;
/// let song = engine.load_song("song.ogg").wait()?;
/// engine.play(Some(song), -2.0); // two seconds of lead-in
/// let t = engine.song_time();    // call every frame
/// # Ok::<(), stepcraft_audio::AudioError>(())
/// ```
pub struct AudioEngine {
    backend: Box<dyn AudioBackend>,
    tx: Sender<Command>,
    shared: Arc<Shared>,
    sample_rate: u32,
    state: Mutex<ClockState>,
    global_offset: Mutex<f64>,
}

impl AudioEngine {
    /// Start an engine on any backend.
    pub fn new(mut backend: Box<dyn AudioBackend>) -> Result<Self> {
        let sample_rate = backend.sample_rate();
        let (tx, rx) = mpsc::channel();
        let shared = Arc::new(Shared::new());
        let mut mixer = Mixer::new(rx, shared.clone(), sample_rate);
        backend.start(Box::new(move |buf, timing| mixer.render(buf, timing)))?;
        Ok(Self {
            backend,
            tx,
            shared,
            sample_rate,
            state: Mutex::new(ClockState {
                clock: SongClock::new(0.0),
                epoch: 0,
                active: false,
                paused: false,
                latency: 0.0,
            }),
            global_offset: Mutex::new(0.0),
        })
    }

    /// Open a real output device through cpal.
    pub fn open(config: &AudioConfig) -> Result<Self> {
        Self::new(Box::new(CpalBackend::open(config)?))
    }

    /// An engine without a device whose clock follows [`Instant`] (tests, headless).
    pub fn null(sample_rate: u32) -> Self {
        Self::new(Box::new(NullBackend::new(sample_rate))).expect("null backend cannot fail")
    }

    /// Output sample rate; every [`Sound`] played must be at this rate.
    pub fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    /// Output device name.
    pub fn device_name(&self) -> &str {
        self.backend.name()
    }

    fn send(&self, cmd: Command) {
        // Only fails if the audio thread is gone, in which case there is nothing to do.
        let _ = self.tx.send(cmd);
    }

    // ---- loading -------------------------------------------------------------------------

    /// Decode a whole song on a background thread at the device rate.
    pub fn load_song(&self, path: impl Into<PathBuf>) -> LoadHandle {
        load_async(path, self.sample_rate, 0.0, None)
    }

    /// Decode only a preview region (`start`, `length` seconds) on a background thread.
    pub fn load_preview(&self, path: impl Into<PathBuf>, start: f64, length: f64) -> LoadHandle {
        load_async(path, self.sample_rate, start, Some(length))
    }

    // ---- transport & song clock ------------------------------------------------------------

    /// Start the transport at song time `start_time` (negative = lead-in silence)
    /// with an optional song. With `None` only the metronome sounds (offset tester).
    pub fn play(&self, song: Option<Arc<Sound>>, start_time: f64) {
        if let Some(s) = &song {
            debug_assert_eq!(
                s.sample_rate(),
                self.sample_rate,
                "sound must be at the device rate"
            );
        }
        let mut st = self.state.lock().unwrap();
        st.epoch += 1;
        st.active = true;
        st.paused = false;
        let latency = st.latency;
        st.clock.reset(start_time - latency);
        let start_frame = (start_time * self.sample_rate as f64).round() as i64;
        self.send(Command::Play {
            song,
            start_frame,
            epoch: st.epoch,
        });
    }

    /// Stop the transport (the clock freezes where it is).
    pub fn stop(&self) {
        let mut st = self.state.lock().unwrap();
        st.epoch += 1;
        st.active = false;
        self.send(Command::Stop { epoch: st.epoch });
    }

    /// Jump to song time `time` (may go backwards).
    pub fn seek(&self, time: f64) {
        let mut st = self.state.lock().unwrap();
        st.epoch += 1;
        let latency = st.latency;
        st.clock.reset(time - latency);
        let frame = (time * self.sample_rate as f64).round() as i64;
        self.send(Command::Seek {
            frame,
            epoch: st.epoch,
        });
    }

    /// Pause the transport; the clock freezes.
    pub fn pause(&self) {
        self.state.lock().unwrap().paused = true;
        self.send(Command::Pause(true));
    }

    /// Resume after [`pause`](Self::pause).
    pub fn resume(&self) {
        self.state.lock().unwrap().paused = false;
        self.send(Command::Pause(false));
    }

    /// Paused?
    pub fn is_paused(&self) -> bool {
        self.state.lock().unwrap().paused
    }

    /// The song has played to its end (the transport and clock keep running).
    pub fn song_ended(&self) -> bool {
        self.shared.song_ended.load(Ordering::Relaxed)
    }

    /// Global offset in seconds, added to the reported song time (StepMania convention).
    pub fn set_global_offset(&self, seconds: f64) {
        *self.global_offset.lock().unwrap() = seconds;
    }

    /// Current global offset.
    pub fn global_offset(&self) -> f64 {
        *self.global_offset.lock().unwrap()
    }

    /// Seconds of song time being heard right now, including the global offset.
    ///
    /// Derived from frames consumed by the device callback, the device's reported
    /// output latency and [`Instant`] extrapolation between callbacks; smoothed so it
    /// is monotonic and jitter-free (see [`SongClock`]). Call it once per frame
    /// and position every note from the result.
    pub fn song_time(&self) -> f64 {
        self.song_time_at(Instant::now())
    }

    /// [`song_time`](Self::song_time) evaluated at a given instant (e.g. an input
    /// event's timestamp). Instants earlier than the last query return the last value.
    pub fn song_time_at(&self, now: Instant) -> f64 {
        let offset = self.global_offset();
        let report = *self.shared.report.lock().unwrap();
        let mut st = self.state.lock().unwrap();
        if report.valid {
            st.latency = report.timing.output_latency;
        }
        if !st.active || !report.valid || report.epoch != st.epoch {
            return st.clock.last() + offset;
        }
        let raw = RawPosition {
            time: report.frame as f64 / self.sample_rate as f64 - report.timing.output_latency,
            at: report.timing.callback_at,
            running: report.running,
        };
        st.clock.update(raw, now) + offset
    }

    /// Last measured output latency in seconds.
    pub fn output_latency(&self) -> f64 {
        self.state.lock().unwrap().latency
    }

    // ---- effects, metronome, preview ---------------------------------------------------------

    /// Play a one-shot effect (assist tick, UI sound).
    pub fn play_sfx(&self, sound: &Arc<Sound>, volume: f32) {
        self.send(Command::Sfx {
            sound: sound.clone(),
            volume,
        });
    }

    /// Turn the metronome on (clicks on the transport's song-time grid) or off.
    pub fn set_metronome(&self, metronome: Option<Metronome>) {
        self.send(Command::Metronome(metronome));
    }

    /// Start a song-wheel preview, replacing any current one.
    pub fn play_preview(&self, sound: Arc<Sound>, config: PreviewConfig) {
        self.send(Command::Preview { sound, config });
    }

    /// Fade the preview out over `fade` seconds (0 = cut).
    pub fn stop_preview(&self, fade: f64) {
        let fade_frames = (fade.max(0.0) * self.sample_rate as f64) as u32;
        self.send(Command::StopPreview { fade_frames });
    }

    /// Band levels of the mix over the latest output block (for lights).
    pub fn levels(&self) -> crate::Levels {
        self.shared.levels.load()
    }

    /// Appends the mixed output (interleaved stereo, before the master
    /// volume) written since `cursor` to `out` and advances the cursor
    /// (start it at 0). At most [`crate::PCM_RING`] samples come back.
    pub fn read_pcm(&self, cursor: &mut u64, out: &mut Vec<f32>) -> usize {
        self.shared.pcm.read(cursor, out)
    }

    /// A handle on the mixed output that another thread can read (the
    /// visualizer). It keeps reading this engine's output only.
    pub fn pcm_tap(&self) -> PcmTap {
        PcmTap {
            shared: self.shared.clone(),
            cursor: 0,
        }
    }

    /// A preview is sounding.
    pub fn preview_playing(&self) -> bool {
        self.shared.preview_playing.load(Ordering::Relaxed)
    }

    /// Set bus volumes.
    pub fn set_volumes(&self, volumes: Volumes) {
        self.send(Command::Volumes(volumes));
    }
}

impl Drop for AudioEngine {
    fn drop(&mut self) {
        self.backend.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::thread::sleep;
    use std::time::Duration;

    #[test]
    fn null_clock_is_monotonic_and_tracks_real_time() {
        let engine = AudioEngine::null(48_000);
        let song = Arc::new(Sound::from_stereo(vec![0.0; 48_000 * 2 * 4], 48_000));
        engine.play(Some(song), -0.5);
        let t0 = Instant::now();
        let first = engine.song_time();
        assert!((first + 0.5).abs() < 0.05, "lead-in start {first}");
        let mut last = first;
        while t0.elapsed() < Duration::from_millis(400) {
            let t = engine.song_time();
            assert!(t >= last, "clock went backwards: {last} -> {t}");
            last = t;
            sleep(Duration::from_millis(2));
        }
        let expected = -0.5 + t0.elapsed().as_secs_f64();
        assert!((last - expected).abs() < 0.05, "{last} vs {expected}");
    }

    #[test]
    fn pause_seek_and_offset() {
        let engine = AudioEngine::null(48_000);
        engine.play(None, 0.0);
        sleep(Duration::from_millis(50));
        engine.pause();
        sleep(Duration::from_millis(30));
        let a = engine.song_time();
        sleep(Duration::from_millis(50));
        let b = engine.song_time();
        assert!(engine.is_paused());
        assert!((b - a).abs() < 1e-9, "paused clock moved {a} -> {b}");
        engine.resume();
        engine.seek(10.0);
        sleep(Duration::from_millis(30));
        let c = engine.song_time();
        assert!((10.0..10.2).contains(&c), "after seek {c}");
        engine.set_global_offset(0.25);
        let d = engine.song_time();
        assert!(d >= c + 0.24, "offset applied {c} -> {d}");
        engine.stop();
    }

    #[test]
    fn song_end_is_reported() {
        let engine = AudioEngine::null(48_000);
        let song = Arc::new(Sound::from_stereo(vec![0.0; 480 * 2], 48_000));
        engine.play(Some(song), 0.0);
        sleep(Duration::from_millis(60));
        assert!(engine.song_ended());
    }
}

/// Reads an engine's mixed output from any thread (see [`AudioEngine::pcm_tap`]).
#[derive(Clone)]
pub struct PcmTap {
    shared: Arc<Shared>,
    cursor: u64,
}

impl PcmTap {
    /// Appends the samples (interleaved stereo) written since the last
    /// read to `out`; returns how many.
    pub fn read(&mut self, out: &mut Vec<f32>) -> usize {
        self.shared.pcm.read(&mut self.cursor, out)
    }

    /// Both read the same engine.
    pub fn same_engine(&self, other: &PcmTap) -> bool {
        Arc::ptr_eq(&self.shared, &other.shared)
    }
}
