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

/// Frames a [`StreamSource`] is asked for at a time, at most.
const STREAM_BLOCK: usize = 512;

/// How fast the output limiter lets go again (s).
const LIMIT_RELEASE: f32 = 0.08;
/// Seconds the master volume takes from silent to full (no click on a mute).
const MASTER_RAMP: f32 = 0.03;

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

/// Music made while it plays, in place of a [`Sound`].
///
/// `render` runs in the audio callback: it must not allocate, lock or block.
pub trait StreamSource: Send {
    /// Add interleaved stereo to `out`, from transport frame `pos` on.
    /// Frames before 0 are lead-in. `pos` jumps after a seek.
    fn render(&mut self, pos: i64, out: &mut [f32]);
}

/// Messages from the engine to the mixer.
pub(crate) enum Command {
    /// Start the transport at `start_frame` (negative = lead-in silence), optionally with a song.
    Play {
        song: Option<Arc<Sound>>,
        start_frame: i64,
        epoch: u64,
    },
    /// Start the transport with music from a stream.
    PlayStream {
        source: Box<dyn StreamSource>,
        start_frame: i64,
        epoch: u64,
    },
    /// Carry the playing song on in `song`, the same music at another speed:
    /// the transport moves to `frame * ratio`, with a short crossfade.
    Switch {
        song: Arc<Sound>,
        ratio: f64,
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
    /// A sound at moments of the transport (until it stops).
    Claps(Option<Claps>),
    Sfx {
        sound: Arc<Sound>,
        volume: f32,
    },
    Preview {
        sound: Arc<Sound>,
        config: PreviewConfig,
    },
    /// Carry the playing preview on in `sound`, whose frame for the current
    /// sound's frame 0 sits `offset` seconds in, with `config` for the rest
    /// (a fresh [`Command::Preview`] when nothing is playing).
    ContinuePreview {
        sound: Arc<Sound>,
        offset: f64,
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

/// A one-shot sound at given transport frames.
pub(crate) struct Claps {
    pub sound: Arc<Sound>,
    /// In order.
    pub at: Vec<i64>,
    pub volume: f32,
}

struct SfxVoice {
    sound: Arc<Sound>,
    /// Frames into the next output block it starts.
    wait: usize,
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
    /// The sound this voice just left (a quick clip handing over to the
    /// whole song), faded out under the new one.
    handover: Option<Handover>,
}

/// Frames a preview hands over from its quick clip to the whole song: a
/// 10 ms crossfade at 48 kHz hides any sub-sample seek mismatch.
const HANDOVER_FRAMES: u32 = 480;

/// Crossfade when the song changes speed (30 ms at 48 kHz): its two versions
/// aren't in phase, so it is longer than a preview's.
const SWITCH_FRAMES: u32 = 1440;

struct Handover {
    sound: Arc<Sound>,
    pos: usize,
    rem: u32,
}

impl PreviewVoice {
    fn new(sound: Arc<Sound>, config: &PreviewConfig, sample_rate: u32) -> Self {
        let (start, end, loop_start) = Self::region(&sound, config, sample_rate);
        let rate = sample_rate as f64;
        Self {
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
            handover: None,
        }
    }

    /// (start, end, loop start) frames of `config`'s region in `sound`.
    fn region(sound: &Sound, config: &PreviewConfig, sample_rate: u32) -> (usize, usize, usize) {
        let rate = sample_rate as f64;
        let frames = sound.frames();
        let start = ((config.start.max(0.0) * rate) as usize).min(frames);
        let end = match config.length {
            Some(l) => (start + (l.max(0.0) * rate) as usize).min(frames),
            None => frames,
        };
        let loop_start = config
            .loop_start
            .map_or(start, |s| ((s.max(0.0) * rate) as usize).min(end));
        (start, end, loop_start)
    }

    /// Go on playing in `sound` from the same moment: the current sound's
    /// frame 0 is `offset` seconds into it. The region, loop and fades
    /// follow `config`; the fade-in already under way carries on.
    fn continue_in(
        &mut self,
        sound: Arc<Sound>,
        offset: f64,
        config: &PreviewConfig,
        sample_rate: u32,
    ) {
        let rate = sample_rate as f64;
        let shift = (offset.max(0.0) * rate).round() as usize;
        let (_, end, loop_start) = Self::region(&sound, config, sample_rate);
        let old = std::mem::replace(&mut self.sound, sound);
        if self.pos < old.frames() {
            self.handover = Some(Handover {
                sound: old,
                pos: self.pos,
                rem: HANDOVER_FRAMES,
            });
        }
        self.pos = (self.pos + shift).min(end);
        self.start = (self.start + shift).min(self.pos);
        self.end = end;
        self.loop_start = loop_start;
        self.fade_out = (config.fade_out.max(0.0) * rate) as usize;
        self.looping = config.looping && end > loop_start;
        self.volume = config.volume;
    }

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
        let (mut l, mut r) = self.sound.frame(self.pos as i64);
        self.pos += 1;
        if let Some(h) = self.handover.as_mut() {
            let w = h.rem as f32 / HANDOVER_FRAMES as f32;
            let (ol, or) = h.sound.frame(h.pos as i64);
            l = l * (1.0 - w) + ol * w;
            r = r * (1.0 - w) + or * w;
            h.pos += 1;
            h.rem -= 1;
            if h.rem == 0 {
                self.handover = None;
            }
        }
        Some((l * g, r * g))
    }
}

/// Starts a one-shot `wait` frames into the next output block.
fn push_voice(voices: &mut Vec<SfxVoice>, sound: Arc<Sound>, volume: f32, wait: usize) {
    if voices.len() == MAX_SFX_VOICES {
        voices.remove(0);
    }
    voices.push(SfxVoice {
        sound,
        wait,
        pos: 0,
        volume,
    });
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
    stream: Option<Box<dyn StreamSource>>,
    /// What a stream renders into, before the song volume.
    stream_buf: Vec<f32>,
    /// The version of the song it just left (a change of speed), fading out.
    leaving: Option<Handover>,
    metronome: Option<Metronome>,
    claps: Option<Claps>,
    sfx: Vec<SfxVoice>,
    preview: Option<PreviewVoice>,
    volumes: Volumes,
    /// The master volume as heard, on its way to `volumes.master`.
    master: f32,
    /// The limiter's gain now (1 = not limiting).
    limit: f32,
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
            stream: None,
            stream_buf: vec![0.0; STREAM_BLOCK * 2],
            leaving: None,
            metronome: None,
            claps: None,
            sfx: Vec::with_capacity(MAX_SFX_VOICES),
            preview: None,
            volumes: Volumes::default(),
            master: 1.0,
            limit: 1.0,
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
                self.stream = None;
                self.leaving = None;
                self.transport = Some(start_frame);
                self.running = true;
                self.epoch = epoch;
                self.shared.song_ended.store(false, Ordering::Relaxed);
            }
            Command::PlayStream {
                source,
                start_frame,
                epoch,
            } => {
                self.song = None;
                self.stream = Some(source);
                self.leaving = None;
                self.transport = Some(start_frame);
                self.running = true;
                self.epoch = epoch;
                self.shared.song_ended.store(false, Ordering::Relaxed);
            }
            Command::Switch { song, ratio, epoch } => {
                if let Some(pos) = self.transport {
                    let old = self.song.replace(song);
                    self.leaving = old.filter(|_| pos >= 0).map(|sound| Handover {
                        sound,
                        pos: pos as usize,
                        rem: SWITCH_FRAMES,
                    });
                    self.transport = Some((pos as f64 * ratio).round() as i64);
                    self.shared.song_ended.store(false, Ordering::Relaxed);
                }
                self.epoch = epoch;
            }
            Command::Stop { epoch } => {
                self.song = None;
                self.stream = None;
                self.leaving = None;
                self.claps = None;
                self.transport = None;
                self.running = false;
                self.epoch = epoch;
            }
            Command::Seek { frame, epoch } => {
                if let Some(pos) = self.transport {
                    // A jump while it plays (a looped section) fades over
                    // from where it was: no click.
                    let old = self.song.as_ref().filter(|_| self.running && pos >= 0);
                    self.leaving = old.map(|sound| Handover {
                        sound: Arc::clone(sound),
                        pos: pos as usize,
                        rem: SWITCH_FRAMES,
                    });
                    self.transport = Some(frame);
                    self.shared.song_ended.store(false, Ordering::Relaxed);
                }
                self.epoch = epoch;
            }
            Command::Pause(p) => self.running = !p && self.transport.is_some(),
            Command::Metronome(m) => self.metronome = m,
            Command::Claps(c) => self.claps = c,
            Command::Sfx { sound, volume } => push_voice(&mut self.sfx, sound, volume, 0),
            Command::Preview { sound, config } => {
                self.preview = Some(PreviewVoice::new(sound, &config, self.sample_rate));
            }
            Command::ContinuePreview {
                sound,
                offset,
                config,
            } => match self.preview.as_mut() {
                Some(p) if p.stopping.is_none() => {
                    p.continue_in(sound, offset, &config, self.sample_rate)
                }
                // Fading out: the song has changed, let it go.
                Some(_) => {}
                None => self.preview = Some(PreviewVoice::new(sound, &config, self.sample_rate)),
            },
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
                    let (mut l, mut r) = song.frame(pos + i as i64);
                    if let Some(h) = self.leaving.as_mut() {
                        let w = h.rem as f32 / SWITCH_FRAMES as f32;
                        let (ol, or) = h.sound.frame(h.pos as i64);
                        l = l * (1.0 - w) + ol * w;
                        r = r * (1.0 - w) + or * w;
                        h.pos += 1;
                        h.rem -= 1;
                        if h.rem == 0 {
                            self.leaving = None;
                        }
                    }
                    f[0] += l * g;
                    f[1] += r * g;
                }
                if pos + frames as i64 >= song.frames() as i64 {
                    self.shared.song_ended.store(true, Ordering::Relaxed);
                }
            }
            if let Some(source) = self.stream.as_mut() {
                for (k, block) in out.chunks_mut(STREAM_BLOCK * 2).enumerate() {
                    let buf = &mut self.stream_buf[..block.len()];
                    buf.fill(0.0);
                    source.render(pos + (k * STREAM_BLOCK) as i64, buf);
                    for (f, s) in block.iter_mut().zip(buf) {
                        *f += *s * v.song;
                    }
                }
            }
            if let Some(m) = &self.metronome {
                for (i, f) in out.chunks_exact_mut(2).enumerate() {
                    let s = m.sample_at((pos + i as i64) as f64 / rate) * v.sfx;
                    f[0] += s;
                    f[1] += s;
                }
            }
            let end = pos + frames as i64;
            if let Some(c) = &self.claps {
                let first = c.at.partition_point(|t| *t < pos);
                for t in c.at[first..].iter().take_while(|t| **t < end) {
                    let wait = (t - pos) as usize;
                    push_voice(&mut self.sfx, Arc::clone(&c.sound), c.volume, wait);
                }
            }
            self.transport = Some(end);
        }

        // One-shots.
        for voice in &mut self.sfx {
            let g = voice.volume * v.sfx;
            let wait = std::mem::take(&mut voice.wait);
            for f in out.chunks_exact_mut(2).skip(wait) {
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

        let step = 1.0 / (MASTER_RAMP * self.sample_rate as f32);
        // An effect on top of a loud song goes over full scale. Turn the mix
        // down for that moment instead of cutting the peaks off, which broke
        // the explosion up.
        let release = 1.0 - (-1.0 / (LIMIT_RELEASE * self.sample_rate as f32)).exp();
        for f in out.chunks_exact_mut(2) {
            self.master += (v.master - self.master).clamp(-step, step);
            let (l, r) = (f[0] * self.master, f[1] * self.master);
            let peak = l.abs().max(r.abs());
            self.limit += (1.0 - self.limit) * release;
            if peak * self.limit > 1.0 {
                self.limit = 1.0 / peak;
            }
            f[0] = (l * self.limit).clamp(-1.0, 1.0);
            f[1] = (r * self.limit).clamp(-1.0, 1.0);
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

    /// Each clap starts on its own frame, whatever block it falls in, and
    /// again when the transport jumps back.
    #[test]
    fn claps_land_on_their_frames() {
        let (tx, mut mixer, _) = setup();
        tx.send(Command::Play {
            song: None,
            start_frame: -5,
            epoch: 1,
        })
        .unwrap();
        tx.send(Command::Claps(Some(Claps {
            sound: dc(0.5, 2),
            at: vec![3, 19, 20, 60],
            volume: 1.0,
        })))
        .unwrap();
        let mut heard = Vec::new();
        for _ in 0..4 {
            let mut buf = vec![0.0; 16];
            mixer.render(&mut buf, timing());
            heard.extend(buf.chunks(2).map(|f| f[0]));
        }
        let on: Vec<usize> = (0..heard.len()).filter(|i| heard[*i] > 0.0).collect();
        // Transport frame 3 is output frame 8.
        assert_eq!(on, [8, 9, 24, 25, 26]);
        tx.send(Command::Seek { frame: 0, epoch: 2 }).unwrap();
        let mut buf = vec![0.0; 16];
        mixer.render(&mut buf, timing());
        assert!(buf[4] == 0.0 && buf[6] > 0.0);
        // Gone once the song stops.
        tx.send(Command::Stop { epoch: 3 }).unwrap();
        tx.send(Command::Play {
            song: None,
            start_frame: 0,
            epoch: 4,
        })
        .unwrap();
        let mut buf = vec![0.0; 16];
        mixer.render(&mut buf, timing());
        assert!(buf.iter().all(|s| *s == 0.0));
    }

    /// Jumping back while the song plays has no step in it.
    #[test]
    fn a_jump_fades_over() {
        let (tx, mut mixer, _) = setup();
        let mut samples = vec![0.0; 4000];
        samples.extend(vec![0.8; 4000]);
        tx.send(Command::Play {
            song: Some(Arc::new(Sound::from_stereo(samples, 1000))),
            start_frame: 2000,
            epoch: 1,
        })
        .unwrap();
        let mut buf = vec![0.0; 200];
        mixer.render(&mut buf, timing());
        tx.send(Command::Seek { frame: 0, epoch: 2 }).unwrap();
        let mut last = buf[198];
        for _ in 0..20 {
            mixer.render(&mut buf, timing());
            for f in buf.chunks(2) {
                assert!((f[0] - last).abs() < 0.01);
                last = f[0];
            }
        }
        assert_eq!(last, 0.0);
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
    fn a_stream_follows_the_transport_and_the_song_volume() {
        /// Its own frame number as a sample, from frame 0 on.
        struct Ramp;
        impl StreamSource for Ramp {
            fn render(&mut self, pos: i64, out: &mut [f32]) {
                for (i, f) in out.chunks_exact_mut(2).enumerate() {
                    let s = (pos + i as i64).max(0) as f32 / 10_000.0;
                    f[0] += s;
                    f[1] += s;
                }
            }
        }
        let (tx, mut mixer, shared) = setup();
        tx.send(Command::Volumes(Volumes {
            song: 0.5,
            ..Volumes::default()
        }))
        .unwrap();
        tx.send(Command::PlayStream {
            source: Box::new(Ramp),
            start_frame: -100,
            epoch: 1,
        })
        .unwrap();
        // More than one block at once.
        let mut buf = vec![0.0; 2 * 1500];
        mixer.render(&mut buf, timing());
        assert_eq!(buf[2 * 100], 0.0);
        assert!((buf[2 * 1100] - 0.05).abs() < 1e-5, "{}", buf[2 * 1100]);
        assert!(!shared.song_ended.load(Ordering::Relaxed));
        tx.send(Command::Stop { epoch: 2 }).unwrap();
        mixer.render(&mut buf, timing());
        assert!(buf.iter().all(|s| *s == 0.0));
    }

    #[test]
    fn switching_speed_keeps_the_place_and_crossfades() {
        let (tx, mut mixer, shared) = setup();
        tx.send(Command::Play {
            song: Some(dc(0.5, 10_000)),
            start_frame: 800,
            epoch: 1,
        })
        .unwrap();
        let mut buf = vec![0.0; 400];
        mixer.render(&mut buf, timing());
        // From 100% to 80%: frame 1000 is frame 1250 of the slower version.
        tx.send(Command::Switch {
            song: dc(0.1, 12_500),
            ratio: 1.25,
            epoch: 2,
        })
        .unwrap();
        mixer.render(&mut buf, timing());
        let r = *shared.report.lock().unwrap();
        assert_eq!((r.epoch, r.frame, r.running), (2, 1250, true));
        assert!((buf[0] - 0.5).abs() < 1e-3, "starts from the old one");
        assert!(buf.windows(4).all(|w| w[2] <= w[0] + 1e-6), "no jump");
        let mut rest = vec![0.0; 4000];
        mixer.render(&mut rest, timing());
        assert!((rest[3999] - 0.1).abs() < 1e-3);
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
    fn effects_over_a_loud_song_are_turned_down_not_clipped() {
        let (tx, mut mixer, _) = setup();
        tx.send(Command::Play {
            song: Some(dc(0.9, 100_000)),
            start_frame: 0,
            epoch: 1,
        })
        .unwrap();
        // Two effect levels, both over full scale on top of the song: they
        // must keep their ratio (clipping would make them equal).
        let steps = Arc::new(Sound::from_stereo(vec![0.9, 0.9, 0.45, 0.45], 1000));
        tx.send(Command::Sfx {
            sound: steps,
            volume: 1.0,
        })
        .unwrap();
        let mut buf = vec![0.0; 2_000];
        mixer.render(&mut buf, timing());
        assert!((buf[0] - 1.0).abs() < 1e-5, "{}", buf[0]);
        assert!((buf[2] / buf[0] - 1.35 / 1.8).abs() < 0.02, "{}", buf[2]);
        assert!(buf.iter().all(|s| s.abs() <= 1.0));
        // The effect over, the song comes back to its own level.
        let end = buf[buf.len() - 1];
        assert!((end - 0.9).abs() < 1e-2, "{end}");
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

    #[test]
    fn continued_preview_carries_on_from_the_same_moment() {
        let (tx, mut mixer, shared) = setup();
        let config = PreviewConfig {
            start: 0.03,
            length: None,
            fade_in: 0.0,
            fade_out: 0.0,
            looping: true,
            loop_start: Some(0.0),
            volume: 1.0,
        };
        // The quick clip: what the whole sound holds from frame 30 on.
        let ramp = |frames: usize, from: usize| {
            let v: Vec<f32> = (0..frames)
                .flat_map(|i| {
                    let x = (from + i) as f32 / 1000.0;
                    [x, x]
                })
                .collect();
            Arc::new(Sound::from_stereo(v, 1000))
        };
        tx.send(Command::Preview {
            sound: ramp(50, 30),
            config: PreviewConfig {
                start: 0.0,
                looping: false,
                loop_start: None,
                ..config
            },
        })
        .unwrap();
        let mut buf = vec![0.0; 2 * 20];
        mixer.render(&mut buf, timing());
        assert!((buf[2 * 19] - 0.049).abs() < 1e-6);
        tx.send(Command::ContinuePreview {
            sound: ramp(200, 0),
            offset: 0.03,
            config,
        })
        .unwrap();
        let mut buf = vec![0.0; 2 * 600];
        mixer.render(&mut buf, timing());
        // The same moment in both sounds: no jump at the splice.
        assert!((buf[0] - 0.050).abs() < 1e-6, "{}", buf[0]);
        // After the crossfade: frame 50 + 490 of a 200-frame loop = 140.
        assert!((buf[2 * 490] - 0.140).abs() < 1e-6, "{}", buf[2 * 490]);
        assert!(shared.preview_playing.load(Ordering::Relaxed));
    }

    #[test]
    fn master_mutes_smoothly_and_comes_back() {
        let (tx, mut mixer, _) = setup();
        tx.send(Command::Play {
            song: Some(dc(0.5, 1000)),
            start_frame: 0,
            epoch: 1,
        })
        .unwrap();
        let mut buf = vec![0.0; 2 * 100];
        mixer.render(&mut buf, timing());
        assert!((buf[2 * 99] - 0.5).abs() < 1e-6);
        let volumes = |master| {
            Command::Volumes(Volumes {
                master,
                ..Volumes::default()
            })
        };
        tx.send(volumes(0.0)).unwrap();
        mixer.render(&mut buf, timing());
        assert!(buf[0] > 0.4, "no jump: {}", buf[0]);
        assert_eq!(buf[2 * 99], 0.0);
        tx.send(volumes(1.0)).unwrap();
        mixer.render(&mut buf, timing());
        assert!(buf[0] < 0.1, "no jump: {}", buf[0]);
        assert!((buf[2 * 99] - 0.5).abs() < 1e-6);
    }

    #[test]
    fn continued_preview_starts_fresh_when_nothing_plays() {
        let (tx, mut mixer, shared) = setup();
        tx.send(Command::ContinuePreview {
            sound: dc(1.0, 100),
            offset: 5.0,
            config: PreviewConfig {
                fade_in: 0.0,
                fade_out: 0.0,
                ..PreviewConfig::default()
            },
        })
        .unwrap();
        let mut buf = vec![0.0; 2 * 10];
        mixer.render(&mut buf, timing());
        assert_eq!(buf[0], 1.0);
        assert!(shared.preview_playing.load(Ordering::Relaxed));
    }
}
