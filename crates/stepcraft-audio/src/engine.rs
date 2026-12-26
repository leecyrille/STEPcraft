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
use crate::mixer::{Claps, Command, Mixer, PreviewConfig, Shared, StreamSource, Volumes};
use crate::pcm::PcmTap;
use crate::preview::PreviewLoad;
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

/// A song clock moved only by [`AudioEngine::advance`] (offline captures
/// render at a fixed time step, faster or slower than real time).
#[derive(Debug, Clone, Copy, Default)]
struct ManualClock {
    time: f64,
    active: bool,
    paused: bool,
    /// Song time where the playing song's audio ends.
    end: Option<f64>,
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
    manual: Mutex<Option<ManualClock>>,
    /// Music rate of the playing song (see [`AudioEngine::play_at_rate`]).
    rate: Mutex<f64>,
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
            manual: Mutex::new(None),
            rate: Mutex::new(1.0),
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

    /// [`load_song`](Self::load_song), time-stretched for a music rate
    /// (pitch kept). Play the result with [`play_at_rate`](Self::play_at_rate).
    pub fn load_song_at_rate(&self, path: impl Into<PathBuf>, music_rate: f64) -> LoadHandle {
        crate::sound::load_async_at_rate(path, self.sample_rate, 0.0, None, music_rate)
    }

    /// Load and play a preview of `length` seconds of a song from `start`
    /// with `config` (its `start` counts from the window's start): a quick
    /// clip plays first and the whole window follows on. Poll the result
    /// every frame; dropping it stops loading (not playback).
    pub fn start_preview(
        &self,
        path: impl Into<PathBuf>,
        start: f64,
        length: f64,
        config: PreviewConfig,
    ) -> PreviewLoad {
        PreviewLoad::start(path.into(), self.sample_rate, start, length, config)
    }

    /// Decode only a preview region (`start`, `length` seconds) on a background thread.
    pub fn load_preview(&self, path: impl Into<PathBuf>, start: f64, length: f64) -> LoadHandle {
        load_async(path, self.sample_rate, start, Some(length))
    }

    /// Decode exactly `length` seconds from `start` (may be before the
    /// music) on a background thread; see [`Sound::decode_clip`].
    pub fn load_clip(&self, path: impl Into<PathBuf>, start: f64, length: f64) -> LoadHandle {
        crate::sound::load_clip(path, self.sample_rate, start, length)
    }

    // ---- transport & song clock ------------------------------------------------------------

    /// Switch to a hand-stepped song clock (`true`) or back to the device
    /// clock. With it, [`song_time`](Self::song_time) only moves by
    /// [`advance`](Self::advance) (and play / seek), and
    /// [`song_ended`](Self::song_ended) compares that time with the song's
    /// length. Used for offline video captures at a fixed frame rate.
    pub fn set_manual_clock(&self, on: bool) {
        let mut m = self.manual.lock().unwrap();
        match (on, m.is_some()) {
            (true, false) => *m = Some(ManualClock::default()),
            (false, true) => *m = None,
            _ => {}
        }
    }

    /// Move the hand-stepped clock on by `dt` seconds (nothing while paused
    /// or stopped, or without [`set_manual_clock`](Self::set_manual_clock)).
    pub fn advance(&self, dt: f64) {
        if let Some(m) = self.manual.lock().unwrap().as_mut() {
            if m.active && !m.paused {
                m.time += dt;
            }
        }
    }

    fn with_manual(&self, f: impl FnOnce(&mut ManualClock)) {
        if let Some(m) = self.manual.lock().unwrap().as_mut() {
            f(m);
        }
    }

    /// Start the transport at song time `start_time` (negative = lead-in silence)
    /// with an optional song. With `None` only the metronome sounds (offset tester).
    pub fn play(&self, song: Option<Arc<Sound>>, start_time: f64) {
        self.play_at_rate(song, start_time, 1.0);
    }

    /// [`play`](Self::play) a song already stretched for `music_rate`
    /// ([`load_song_at_rate`](Self::load_song_at_rate)). Song time (and
    /// `start_time`, [`seek`](Self::seek)) stays in the chart's seconds: it
    /// runs `music_rate` times as fast as the clock on the wall.
    pub fn play_at_rate(&self, song: Option<Arc<Sound>>, start_time: f64, music_rate: f64) {
        let rate = if music_rate.is_finite() && music_rate > 0.0 {
            music_rate
        } else {
            1.0
        };
        *self.rate.lock().unwrap() = rate;
        let start_time = start_time / rate;
        if let Some(s) = &song {
            debug_assert_eq!(
                s.sample_rate(),
                self.sample_rate,
                "sound must be at the device rate"
            );
        }
        let end = song.as_ref().map(|s| s.duration());
        self.with_manual(|m| {
            *m = ManualClock {
                time: start_time,
                active: true,
                paused: false,
                end,
            }
        });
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

    /// Start the transport at `start_time` (negative = lead-in) with music
    /// made as it plays. The song clock, pause, seek and stop work as for a
    /// song; [`song_ended`](Self::song_ended) stays false.
    pub fn play_stream(&self, source: Box<dyn StreamSource>, start_time: f64) {
        *self.rate.lock().unwrap() = 1.0;
        self.with_manual(|m| {
            *m = ManualClock {
                time: start_time,
                active: true,
                paused: false,
                end: None,
            }
        });
        let mut st = self.state.lock().unwrap();
        st.epoch += 1;
        st.active = true;
        st.paused = false;
        let latency = st.latency;
        st.clock.reset(start_time - latency);
        let start_frame = (start_time * self.sample_rate as f64).round() as i64;
        self.send(Command::PlayStream {
            source,
            start_frame,
            epoch: st.epoch,
        });
    }

    /// Change the playing song's speed without losing the place: `song` is
    /// the same music stretched for `music_rate`. Works while paused too.
    /// Song time carries on from where it is.
    pub fn switch_rate(&self, song: Arc<Sound>, music_rate: f64) {
        if !(music_rate.is_finite() && music_rate > 0.0) {
            return;
        }
        let mut st = self.state.lock().unwrap();
        let mut rate = self.rate.lock().unwrap();
        let ratio = *rate / music_rate;
        *rate = music_rate;
        let end = song.duration();
        self.with_manual(|m| {
            m.time *= ratio;
            m.end = Some(end);
        });
        st.epoch += 1;
        let last = st.clock.last();
        st.clock.reset(last * ratio);
        self.send(Command::Switch {
            song,
            ratio,
            epoch: st.epoch,
        });
    }

    /// Stop the transport (the clock freezes where it is).
    pub fn stop(&self) {
        self.with_manual(|m| m.active = false);
        let mut st = self.state.lock().unwrap();
        st.epoch += 1;
        st.active = false;
        self.send(Command::Stop { epoch: st.epoch });
    }

    /// Jump to song time `time` (may go backwards).
    pub fn seek(&self, time: f64) {
        let time = time / *self.rate.lock().unwrap();
        self.with_manual(|m| m.time = time);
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
        self.with_manual(|m| m.paused = true);
        self.state.lock().unwrap().paused = true;
        self.send(Command::Pause(true));
    }

    /// Resume after [`pause`](Self::pause).
    pub fn resume(&self) {
        self.with_manual(|m| m.paused = false);
        self.state.lock().unwrap().paused = false;
        self.send(Command::Pause(false));
    }

    /// Paused?
    pub fn is_paused(&self) -> bool {
        self.state.lock().unwrap().paused
    }

    /// The song has played to its end (the transport and clock keep running).
    pub fn song_ended(&self) -> bool {
        if let Some(m) = *self.manual.lock().unwrap() {
            return m.end.is_some_and(|e| m.time >= e);
        }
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
        // The clock runs in seconds of the (stretched) audio; the global
        // offset is wall-clock seconds too. Song time is both times the rate.
        let rate = *self.rate.lock().unwrap();
        self.audio_time_at(now) * rate
    }

    fn audio_time_at(&self, now: Instant) -> f64 {
        let offset = self.global_offset();
        if let Some(m) = *self.manual.lock().unwrap() {
            return m.time + offset;
        }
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

    /// Play `sound` at each of these song times (in order) whenever the song
    /// gets there, on the very sample; until [`stop`](Self::stop). The times
    /// are the music's own, without the global offset, and for the speed it
    /// has now: set them again after [`switch_rate`](Self::switch_rate).
    pub fn set_claps(&self, sound: &Arc<Sound>, times: &[f64], volume: f32) {
        let scale = f64::from(self.sample_rate) / *self.rate.lock().unwrap();
        self.send(Command::Claps(Some(Claps {
            sound: Arc::clone(sound),
            at: times.iter().map(|t| (t * scale).round() as i64).collect(),
            volume,
        })));
    }

    /// No more claps.
    pub fn clear_claps(&self) {
        self.send(Command::Claps(None));
    }

    /// Start a song-wheel preview, replacing any current one.
    pub fn play_preview(&self, sound: Arc<Sound>, config: PreviewConfig) {
        self.send(Command::Preview { sound, config });
    }

    /// Carry the playing preview on in `sound` from the same moment: the
    /// current sound's frame 0 sits `offset` seconds into `sound`. `config`
    /// sets the region, loop and fades from here. With no preview playing
    /// this starts `sound` with `config`; while one fades out, nothing.
    pub fn continue_preview(&self, sound: Arc<Sound>, offset: f64, config: PreviewConfig) {
        self.send(Command::ContinuePreview {
            sound,
            offset,
            config,
        });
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
        PcmTap::from_rings(vec![self.shared.pcm.clone()])
    }

    /// Hands the visualizer sound that this engine doesn't play itself (a
    /// film made offline, on [`AudioEngine::null`]).
    pub fn feed_pcm(&self, interleaved: &[f32]) {
        self.shared.pcm.push(interleaved);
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
    fn music_rate_runs_song_time_faster() {
        let e = AudioEngine::null(48_000);
        e.set_manual_clock(true);
        e.play_at_rate(None, 1.0, 2.0);
        assert!((e.song_time() - 1.0).abs() < 1e-9);
        // Half a second on the wall is a second of song at 2x.
        e.advance(0.5);
        assert!((e.song_time() - 2.0).abs() < 1e-9);
        e.seek(4.0);
        assert!((e.song_time() - 4.0).abs() < 1e-9);
        // A plain play is back at 1x.
        e.play(None, 0.0);
        e.advance(0.5);
        assert!((e.song_time() - 0.5).abs() < 1e-9);
    }

    #[test]
    fn switching_the_rate_keeps_song_time() {
        let e = AudioEngine::null(48_000);
        let song = |s: usize| Arc::new(Sound::from_stereo(vec![0.0; 48_000 * 2 * s], 48_000));
        e.play(Some(song(4)), 1.0);
        sleep(Duration::from_millis(80));
        let a = e.song_time();
        let t0 = Instant::now();
        e.switch_rate(song(5), 0.8);
        let b = e.song_time();
        assert!((b - a).abs() < 0.03, "{a} -> {b}");
        sleep(Duration::from_millis(200));
        let c = e.song_time();
        let want = a + t0.elapsed().as_secs_f64() * 0.8;
        assert!((c - want).abs() < 0.03, "{c} vs {want}");
        // Paused, the place doesn't move either.
        e.pause();
        sleep(Duration::from_millis(30));
        let d = e.song_time();
        e.switch_rate(song(4), 1.0);
        sleep(Duration::from_millis(30));
        assert!((e.song_time() - d).abs() < 0.03);

        let e = AudioEngine::null(48_000);
        e.set_manual_clock(true);
        e.play(Some(song(4)), 2.0);
        e.switch_rate(song(5), 0.8);
        assert!((e.song_time() - 2.0).abs() < 1e-9);
        e.advance(1.0);
        assert!((e.song_time() - 2.8).abs() < 1e-9);
    }

    #[test]
    fn manual_clock_moves_only_when_advanced() {
        let engine = AudioEngine::null(48_000);
        engine.set_manual_clock(true);
        let song = Arc::new(Sound::from_stereo(vec![0.0; 48_000 * 2], 48_000));
        engine.play(Some(song), -2.0);
        sleep(Duration::from_millis(30));
        assert_eq!(engine.song_time(), -2.0);
        for _ in 0..60 {
            engine.advance(1.0 / 30.0);
        }
        assert!((engine.song_time() - 0.0).abs() < 1e-9);
        assert!(!engine.song_ended());
        engine.pause();
        engine.advance(5.0);
        assert!((engine.song_time() - 0.0).abs() < 1e-9);
        engine.resume();
        engine.seek(0.5);
        engine.advance(0.75);
        assert!((engine.song_time() - 1.25).abs() < 1e-9);
        assert!(engine.song_ended(), "a 1 s song has ended at 1.25 s");
        engine.set_global_offset(0.1);
        assert!((engine.song_time() - 1.35).abs() < 1e-9);
        engine.stop();
        engine.advance(1.0);
        assert!((engine.song_time() - 1.35).abs() < 1e-9);
        engine.set_manual_clock(false);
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
