//! The real-time mixer that runs inside the audio callback.
//!
//! The game talks to it through a command channel; it reports the transport
//! position back through [`Shared`] so the song clock can be computed on the
//! game thread. The render path does not allocate (voice storage is reserved
//! up front) and only `try_lock`s the report, so it never blocks.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Receiver;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use crate::analyzer::{Analyzer, LevelSlot};
use crate::pcm::PcmRing;
use crate::sound::Sound;
use crate::synth::Metronome;

/// Maximum simultaneous one-shot sound effects; the oldest is dropped beyond this.
pub const MAX_SFX_VOICES: usize = 32;

/// Timing information the backend passes with every callback.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CallbackTiming {
    /// When the callback started (taken as early as possible in the callback).
    pub callback_at: Instant,
    /// Seconds from `callback_at` until the first frame of this buffer is heard.
    pub output_latency: f64,
}

/// Song-wheel preview settings.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PreviewConfig {
    /// Start of the region inside the sound, seconds.
    pub start: f64,
    /// Region length in seconds (`None` = to the end of the sound).
    pub length: Option<f64>,
    /// Fade-in at the start of every pass, seconds.
    pub fade_in: f64,
    /// Fade-out at the end of every pass, seconds.
    pub fade_out: f64,
    /// Loop the region.
    pub looping: bool,
    /// Where later passes of a loop start, seconds into the sound (`None` =
    /// `start`). Lets the song wheel start mid-song, play to the end, then
    /// loop the whole song.
    pub loop_start: Option<f64>,
    /// Linear volume 0..1.
    pub volume: f32,
}

impl Default for PreviewConfig {
    fn default() -> Self {
        Self {
            start: 0.0,
            length: None,
            fade_in: 0.5,
            fade_out: 1.5,
            looping: true,
            loop_start: None,
            volume: 1.0,
        }
    }
}

/// Mixer bus volumes (linear 0..1).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Volumes {
    /// Applied to everything.
    pub master: f32,
    /// Gameplay music.
    pub song: f32,
    /// One-shot effects.
    pub sfx: f32,
    /// Song-wheel preview.
    pub preview: f32,
}

impl Default for Volumes {
    fn default() -> Self {
        Self {
            master: 1.0,
            song: 1.0,
            sfx: 1.0,
            preview: 1.0,
        }
    }
}

/// Messages from the engine to the mixer.
pub(crate) enum Command {
    /// Start the transport at `start_frame` (negative = lead-in silence), optionally with a song.
    Play {
        song: Option<Arc<Sound>>,
        start_frame: i64,
        epoch: u64,
    },
    /// Stop the transport.
    Stop {
        epoch: u64,
    },
    /// Jump the transport.
    Seek {
        frame: i64,
        epoch: u64,
    },
    /// Pause (true) or resume (false) the transport.
    Pause(bool),
    Metronome(Option<Metronome>),
    Sfx {
        sound: Arc<Sound>,
        volume: f32,
    },
    Preview {
        sound: Arc<Sound>,
        config: PreviewConfig,
    },
    StopPreview {
        fade_frames: u32,
    },
    Volumes(Volumes),
}

/// What the callback last reported about the transport.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Report {
    /// Matches the engine's epoch once the latest play/seek/stop was applied.
    pub epoch: u64,
    /// Transport frame at the start of the last buffer.
    pub frame: i64,
    /// Transport advancing?
    pub running: bool,
    /// Timing of the last callback.
    pub timing: CallbackTiming,
    /// A callback has happened since the engine started.
    pub valid: bool,
}

/// State shared between the callback and the engine.
pub(crate) struct Shared {
    pub report: Mutex<Report>,
    pub song_ended: AtomicBool,
    pub preview_playing: AtomicBool,
    /// Band levels of the mix, written each callback.
    pub levels: LevelSlot,
    /// The mix's latest samples, for the visualizer.
    pub pcm: std::sync::Arc<PcmRing>,
}

impl Shared {
    pub fn new() -> Self {
        Self {
            report: Mutex::new(Report {
                epoch: 0,
                frame: 0,
                running: false,
                timing: CallbackTiming {
                    callback_at: Instant::now(),
                    output_latency: 0.0,
                },
                valid: false,
            }),
            song_ended: AtomicBool::new(false),
            preview_playing: AtomicBool::new(false),
            levels: LevelSlot::new(),
            pcm: std::sync::Arc::new(PcmRing::new()),
        }
    }
}

struct SfxVoice {
    sound: Arc<Sound>,
    pos: usize,
    volume: f32,
}

struct PreviewVoice {
    sound: Arc<Sound>,
    /// Where the current pass started (fades count from here).
    start: usize,
    /// Where each later pass starts.
    loop_start: usize,
    end: usize,
    pos: usize,
    fade_in: usize,
    fade_out: usize,
    looping: bool,
    volume: f32,
    /// Remaining frames of a stop fade, and its total length.
    stopping: Option<(u32, u32)>,
}

impl PreviewVoice {
    /// Next frame, or `None` when finished.
    #[inline]
    fn next(&mut self) -> Option<(f32, f32)> {
        if self.pos >= self.end {
            if !self.looping {
                return None;
            }
            self.pos = self.loop_start;
            self.start = self.loop_start;
        }
        let into = self.pos - self.start;
        let left = self.end - self.pos;
        let mut g = self.volume;
        if self.fade_in > 0 && into < self.fade_in {
            g *= into as f32 / self.fade_in as f32;
        }
        if self.fade_out > 0 && left < self.fade_out {
            g *= left as f32 / self.fade_out as f32;
        }
        if let Some((rem, total)) = self.stopping.as_mut() {
            if *rem == 0 {
                return None;
            }
            g *= *rem as f32 / (*total).max(1) as f32;
            *rem -= 1;
        }
        let (l, r) = self.sound.frame(self.pos as i64);
        self.pos += 1;
        Some((l * g, r * g))
    }
}

/// The callback-side mixer.
pub(crate) struct Mixer {
    rx: Receiver<Command>,
    shared: Arc<Shared>,
    sample_rate: u32,
    epoch: u64,
    transport: Option<i64>,
    running: bool,
    song: Option<Arc<Sound>>,
    metronome: Option<Metronome>,
    sfx: Vec<SfxVoice>,
    preview: Option<PreviewVoice>,
    volumes: Volumes,
    analyzer: Analyzer,
}

impl Mixer {
    pub fn new(rx: Receiver<Command>, shared: Arc<Shared>, sample_rate: u32) -> Self {
        Self {
            rx,
            shared,
            sample_rate,
            epoch: 0,
            transport: None,
            running: false,
            song: None,
            metronome: None,
            sfx: Vec::with_capacity(MAX_SFX_VOICES),
            preview: None,
            volumes: Volumes::default(),
            analyzer: Analyzer::new(sample_rate),
        }
    }

    fn apply(&mut self, cmd: Command) {
        match cmd {
            Command::Play {
                song,
                start_frame,
                epoch,
            } => {
                self.song = song;
                self.transport = Some(start_frame);
                self.running = true;
                self.epoch = epoch;
                self.shared.song_ended.store(false, Ordering::Relaxed);
            }
            Command::Stop { epoch } => {
                self.song = None;
                self.transport = None;
                self.running = false;
                self.epoch = epoch;
            }
            Command::Seek { frame, epoch } => {
                if self.transport.is_some() {
                    self.transport = Some(frame);
                    self.shared.song_ended.store(false, Ordering::Relaxed);
                }
                self.epoch = epoch;
            }
            Command::Pause(p) => self.running = !p && self.transport.is_some(),
            Command::Metronome(m) => self.metronome = m,
            Command::Sfx { sound, volume } => {
                if self.sfx.len() == MAX_SFX_VOICES {
                    self.sfx.remove(0);
                }
                self.sfx.push(SfxVoice {
                    sound,
                    pos: 0,
                    volume,
                });
            }
            Command::Preview { sound, config } => {
                let rate = self.sample_rate as f64;
                let frames = sound.frames();
                let start = ((config.start.max(0.0) * rate) as usize).min(frames);
                let end = match config.length {
                    Some(l) => (start + (l.max(0.0) * rate) as usize).min(frames),
                    None => frames,
                };
                let loop_start = config
                    .loop_start
                    .map_or(start, |s| ((s.max(0.0) * rate) as usize).min(end));
                self.preview = Some(PreviewVoice {
                    sound,
                    start,
                    loop_start,
                    end,
                    pos: start,
                    fade_in: (config.fade_in.max(0.0) * rate) as usize,
                    fade_out: (config.fade_out.max(0.0) * rate) as usize,
                    looping: config.looping && end > loop_start,
                    volume: config.volume,
                    stopping: None,
                });
            }
            Command::StopPreview { fade_frames } => {
                if fade_frames == 0 {
                    self.preview = None;
                } else if let Some(p) = self.preview.as_mut() {
                    if p.stopping.is_none() {
                        p.stopping = Some((fade_frames, fade_frames));
                    }
                }
            }
            Command::Volumes(v) => self.volumes = v,
        }
    }

    /// Fill `out` (interleaved stereo) and publish the transport position.
    pub fn render(&mut self, out: &mut [f32], timing: CallbackTiming) {
        while let Ok(cmd) = self.rx.try_recv() {
            self.apply(cmd);
        }
        if let Ok(mut r) = self.shared.report.try_lock() {
            *r = Report {
                epoch: self.epoch,
                frame: self.transport.unwrap_or(0),
                running: self.running,
                timing,
                valid: true,
            };
        }

        out.iter_mut().for_each(|s| *s = 0.0);
        let frames = out.len() / 2;
        let rate = self.sample_rate as f64;
        let v = self.volumes;

        // Transport: song + metronome.
        if let (Some(pos), true) = (self.transport, self.running) {
            if let Some(song) = &self.song {
                let g = v.song;
                for (i, f) in out.chunks_exact_mut(2).enumerate() {
                    let (l, r) = song.frame(pos + i as i64);
                    f[0] += l * g;
                    f[1] += r * g;
                }
                if pos + frames as i64 >= song.frames() as i64 {
                    self.shared.song_ended.store(true, Ordering::Relaxed);
                }
            }
            if let Some(m) = &self.metronome {
                for (i, f) in out.chunks_exact_mut(2).enumerate() {
                    let s = m.sample_at((pos + i as i64) as f64 / rate) * v.sfx;
                    f[0] += s;
                    f[1] += s;
                }
            }
            self.transport = Some(pos + frames as i64);
        }

        // One-shots.
        for voice in &mut self.sfx {
            let g = voice.volume * v.sfx;
            for f in out.chunks_exact_mut(2) {
                let (l, r) = voice.sound.frame(voice.pos as i64);
                f[0] += l * g;
                f[1] += r * g;
                voice.pos += 1;
                if voice.pos >= voice.sound.frames() {
                    break;
                }
            }
        }
        self.sfx.retain(|s| s.pos < s.sound.frames());

        // Preview.
        if let Some(p) = self.preview.as_mut() {
            let g = v.preview;
            let mut done = false;
            for f in out.chunks_exact_mut(2) {
                match p.next() {
                    Some((l, r)) => {
                        f[0] += l * g;
                        f[1] += r * g;
                    }
                    None => {
                        done = true;
                        break;
                    }
                }
            }
            if done {
                self.preview = None;
            }
        }
        self.shared
            .preview_playing
            .store(self.preview.is_some(), Ordering::Relaxed);

        // Lights follow the music whatever the master volume is.
        self.analyzer.process(out, &self.shared.levels);
        self.shared.pcm.push(out);

        let m = v.master;
        for s in out.iter_mut() {
            *s = (*s * m).clamp(-1.0, 1.0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    fn setup() -> (mpsc::Sender<Command>, Mixer, Arc<Shared>) {
        let (tx, rx) = mpsc::channel();
        let shared = Arc::new(Shared::new());
        (tx, Mixer::new(rx, shared.clone(), 1000), shared)
    }

    fn timing() -> CallbackTiming {
        CallbackTiming {
            callback_at: Instant::now(),
            output_latency: 0.0,
        }
    }

    fn dc(value: f32, frames: usize) -> Arc<Sound> {
        Arc::new(Sound::from_stereo(vec![value; frames * 2], 1000))
    }

    #[test]
    fn lead_in_is_silent_then_song_plays() {
        let (tx, mut mixer, shared) = setup();
        tx.send(Command::Play {
            song: Some(dc(0.5, 100)),
            start_frame: -10,
            epoch: 1,
        })
        .unwrap();
        let mut buf = vec![0.0; 40];
        mixer.render(&mut buf, timing());
        assert!(buf[..20].iter().all(|&s| s == 0.0));
        assert!(buf[20..].iter().all(|&s| s == 0.5));
        let r = *shared.report.lock().unwrap();
        assert_eq!((r.epoch, r.frame, r.running), (1, -10, true));
        mixer.render(&mut buf, timing());
        assert_eq!(shared.report.lock().unwrap().frame, 10);
    }

    #[test]
    fn pause_freezes_transport() {
        let (tx, mut mixer, shared) = setup();
        tx.send(Command::Play {
            song: Some(dc(0.5, 100)),
            start_frame: 0,
            epoch: 1,
        })
        .unwrap();
        let mut buf = vec![0.0; 20];
        mixer.render(&mut buf, timing());
        tx.send(Command::Pause(true)).unwrap();
        mixer.render(&mut buf, timing());
        assert!(buf.iter().all(|&s| s == 0.0));
        mixer.render(&mut buf, timing());
        let r = *shared.report.lock().unwrap();
        assert_eq!((r.frame, r.running), (10, false));
    }

    #[test]
    fn song_end_flag_and_sfx_voice_limit() {
        let (tx, mut mixer, shared) = setup();
        tx.send(Command::Play {
            song: Some(dc(0.1, 5)),
            start_frame: 0,
            epoch: 1,
        })
        .unwrap();
        for _ in 0..40 {
            tx.send(Command::Sfx {
                sound: dc(0.01, 3),
                volume: 1.0,
            })
            .unwrap();
        }
        let mut buf = vec![0.0; 20];
        mixer.render(&mut buf, timing());
        assert!(shared.song_ended.load(Ordering::Relaxed));
        // 32 voices at 0.01 plus the song at 0.1.
        assert!((buf[0] - (0.1 + 0.32)).abs() < 1e-5, "{}", buf[0]);
        assert!(mixer.sfx.is_empty());
    }

    #[test]
    fn preview_fades_and_loops() {
        let (tx, mut mixer, shared) = setup();
        let config = PreviewConfig {
            start: 0.0,
            length: Some(0.1),
            fade_in: 0.01,
            fade_out: 0.01,
            looping: true,
            loop_start: None,
            volume: 1.0,
        };
        tx.send(Command::Preview {
            sound: dc(1.0, 1000),
            config,
        })
        .unwrap();
        let mut buf = vec![0.0; 2 * 250];
        mixer.render(&mut buf, timing());
        assert_eq!(buf[0], 0.0); // fade-in starts at silence
        assert_eq!(buf[2 * 50], 1.0); // middle of the pass
        assert_eq!(buf[2 * 100], 0.0); // second pass starts again from silence
        assert!(shared.preview_playing.load(Ordering::Relaxed));
        tx.send(Command::StopPreview { fade_frames: 5 }).unwrap();
        mixer.render(&mut buf, timing());
        assert!(buf[2 * 10..].iter().all(|&s| s == 0.0));
        assert!(!shared.preview_playing.load(Ordering::Relaxed));
    }

    #[test]
    fn preview_starts_mid_song_then_loops_from_loop_start() {
        let (tx, mut mixer, _shared) = setup();
        let config = PreviewConfig {
            start: 0.05,
            length: None,
            fade_in: 0.01,
            fade_out: 0.01,
            looping: true,
            loop_start: Some(0.0),
            volume: 1.0,
        };
        // 100 frames at 1 kHz: the first pass is frames 50..100, then 0..100.
        tx.send(Command::Preview {
            sound: dc(1.0, 100),
            config,
        })
        .unwrap();
        let mut buf = vec![0.0; 2 * 160];
        mixer.render(&mut buf, timing());
        assert_eq!(buf[0], 0.0); // fade-in at the mid-song start
        assert_eq!(buf[2 * 25], 1.0);
        assert_eq!(buf[2 * 50], 0.0); // the loop restarts at frame 0, faded in
        assert_eq!(buf[2 * 100], 1.0); // frame 50 of the full pass
    }
}
