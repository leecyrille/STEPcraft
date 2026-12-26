//! The live player: a [`Session`] on the game thread queues sections, worker
//! threads render their layers, and a [`Stream`] in the audio callback mixes
//! them.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::thread::JoinHandle;

use stepcraft_audio::StreamSource;

use crate::dsp::{db, Stereo};
use crate::instruments as ins;
use crate::render::{self, Stem, DUCK_STEP, STEM_SCALE};
use crate::score::{Layer, Score, SectionKind, StepHint, LAYERS};
use crate::tracks::Track;

/// The audio of a section, filled in layer by layer as it is rendered.
struct Section {
    stems: [OnceLock<Stem>; LAYERS],
    /// The fanfare of a breakthrough, in this section's key and tempo.
    stinger: OnceLock<Stem>,
    duck: Vec<f32>,
    /// Frames in the section itself, without tails.
    frames: usize,
    beat_frames: f64,
}

/// What a section's audio depends on.
#[derive(Clone, Copy, PartialEq)]
struct Key {
    track: &'static str,
    kind: SectionKind,
    bpm: f64,
    bars: u32,
    from_bar: u32,
    variation: u32,
    semitones: i8,
    /// Opens with an impact: the first section after a change of track.
    entrance: bool,
}

/// A section on the timeline.
#[derive(Clone, Debug)]
pub struct Segment {
    pub kind: SectionKind,
    /// Seconds of song time at beat 0.
    pub start_time: f64,
    /// Beats of the whole session before this one.
    pub start_beat: f64,
    pub bpm: f64,
    pub bars: u32,
    /// `bars * 4`.
    pub beats: f64,
    /// Id of the track it is from.
    pub track: &'static str,
    /// The notes.
    pub score: Arc<Score>,
}

impl Segment {
    /// Song time of a beat (from the section's start).
    pub fn time_of(&self, beat: f64) -> f64 {
        self.start_time + beat * 60.0 / self.bpm
    }
    pub fn end_time(&self) -> f64 {
        self.time_of(self.beats)
    }
    /// The moments worth stepping on, with every layer playing.
    pub fn hints(&self) -> Vec<StepHint> {
        self.score.hints()
    }
    /// The same from the layers heard at this intensity.
    pub fn hints_at(&self, intensity: f32) -> Vec<StepHint> {
        self.score.hints_at(intensity)
    }
}

/// Live controls, shared with the audio callback.
struct Controls {
    intensity: AtomicU32,
    muffle: AtomicU32,
    voice: AtomicBool,
    /// Counts of hits and fills asked for.
    hits: AtomicU32,
    fills: AtomicU32,
    breakthroughs: AtomicU32,
    /// Heard gain of every layer.
    gains: [AtomicU32; LAYERS],
}

fn load(a: &AtomicU32) -> f32 {
    f32::from_bits(a.load(Ordering::Relaxed))
}
fn store(a: &AtomicU32, v: f32) {
    a.store(v.to_bits(), Ordering::Relaxed)
}

/// Drum sounds that can be thrown in at any beat.
struct Shots {
    impact: Stereo,
    crash: Stereo,
    snare: Stereo,
    toms: [Stereo; 3],
}

type Job = Box<dyn FnOnce() + Send>;

#[derive(Default)]
struct Pool {
    jobs: Mutex<(VecDeque<Job>, bool)>,
    ready: Condvar,
}

impl Pool {
    fn run(&self) {
        loop {
            let mut q = self.jobs.lock().unwrap();
            let job = loop {
                if q.1 {
                    return;
                }
                match q.0.pop_front() {
                    Some(j) => break j,
                    None => q = self.ready.wait(q).unwrap(),
                }
            };
            drop(q);
            job();
        }
    }
    fn push(&self, job: Job) {
        self.jobs.lock().unwrap().0.push_back(job);
        self.ready.notify_one();
    }
}

/// Plays a [`Track`] section by section. Lives on the game thread.
///
/// ```no_run
/// use stepcraft_music::{SectionKind, Session, Track};
/// # let engine = stepcraft_audio::AudioEngine::null(48_000);
/// let track = Track::by_id("power-on").unwrap();
/// let (mut session, stream) = Session::new(track, engine.sample_rate());
/// let first = session.queue(SectionKind::Intro, 92.0, 4);
/// engine.play_stream(Box::new(stream), -2.0);
/// for hint in first.hints() {
///     println!("{:.3} s {:?}", first.time_of(hint.beat), hint.role);
/// }
/// // Every frame:
/// session.set_intensity(0.4);
/// if let Some(extra) = session.update(engine.song_time()) {
///     // Nothing was queued in time, so the music went on by itself.
/// }
/// ```
pub struct Session {
    track: &'static Track,
    sr: u32,
    next_frame: i64,
    next_beat: f64,
    /// Kind, bar in the phrase and variation the next section would follow.
    last: Option<(SectionKind, u32, u32)>,
    /// Times each kind has come round.
    rounds: [u32; 6],
    last_bpm: f64,
    semitones: i8,
    entrance: bool,
    controls: Arc<Controls>,
    tx: Sender<Placed>,
    /// Sections on the timeline. Kept until well after they end, so the audio
    /// callback never frees one.
    placed: VecDeque<(i64, Arc<Section>)>,
    cache: VecDeque<(Key, Arc<Score>, Arc<Section>)>,
    pool: Arc<Pool>,
    workers: Vec<JoinHandle<()>>,
}

struct Placed {
    start: i64,
    section: Arc<Section>,
}

impl Session {
    /// A session at this output rate, and the stream to hand to
    /// `AudioEngine::play_stream`. Beat 0 of the first section is song time 0.
    pub fn new(track: &'static Track, sample_rate: u32) -> (Self, Stream) {
        let controls = Arc::new(Controls {
            intensity: AtomicU32::new(0.5f32.to_bits()),
            muffle: AtomicU32::new(0),
            voice: AtomicBool::new(false),
            hits: AtomicU32::new(0),
            fills: AtomicU32::new(0),
            breakthroughs: AtomicU32::new(0),
            gains: Default::default(),
        });
        let pool = Arc::new(Pool::default());
        let cores = std::thread::available_parallelism().map_or(2, |n| n.get());
        // Leave a core for the game and one for the audio device.
        let workers = (0..cores.saturating_sub(1).clamp(1, 4))
            .filter_map(|i| {
                let pool = pool.clone();
                std::thread::Builder::new()
                    .name(format!("music-{i}"))
                    .spawn(move || pool.run())
                    .ok()
            })
            .collect();
        let (tx, rx) = mpsc::channel();
        let shots = Arc::new(OnceLock::new());
        let s = shots.clone();
        let sr = sample_rate as f32;
        pool.push(Box::new(move || {
            let _ = s.set(Shots {
                impact: ins::impact(sr),
                crash: ins::crash(sr),
                snare: ins::snare(sr, 0.18),
                toms: render::toms(sr),
            });
        }));
        let stream = Stream::new(rx, controls.clone(), shots, sr);
        let session = Self {
            track,
            sr: sample_rate,
            next_frame: 0,
            next_beat: 0.0,
            last: None,
            rounds: [0; 6],
            last_bpm: track.bpm.0,
            semitones: 0,
            entrance: false,
            controls,
            tx,
            placed: VecDeque::new(),
            cache: VecDeque::new(),
            pool,
            workers,
        };
        (session, stream)
    }

    pub fn track(&self) -> &'static Track {
        self.track
    }

    /// Change track from the next queued section on, which then opens with an
    /// impact.
    pub fn set_track(&mut self, track: &'static Track) {
        if track.id != self.track.id {
            self.track = track;
            // Nothing to stand out from before the first section.
            self.entrance = !self.placed.is_empty();
            self.last = None;
            self.rounds = [0; 6];
        }
    }

    /// Play everything this many semitones higher or lower (-5 to 6) from the
    /// next queued section on: a lift of 2 says "level up".
    pub fn set_key(&mut self, semitones: i8) {
        self.semitones = semitones.clamp(-5, 6);
    }

    /// The key a section would get if queued now.
    fn key(&self, kind: SectionKind, bpm: f64, bars: u32) -> Key {
        // The same kind again carries its phrase on: two four-bar drops are
        // the two halves of one melody. Otherwise the phrase starts over with
        // the next variation.
        let (from_bar, variation) = match self.last {
            Some((k, bar, v)) if k == kind && !bar.is_multiple_of(8) => (bar % 8, v),
            _ => (0, self.rounds[kind as usize]),
        };
        Key {
            track: self.track.id,
            kind,
            bpm,
            bars,
            from_bar,
            variation: variation % 4,
            semitones: self.semitones,
            entrance: self.entrance,
        }
    }

    fn section(&mut self, key: Key) -> (Arc<Score>, Arc<Section>) {
        if let Some(i) = self.cache.iter().position(|(k, ..)| *k == key) {
            let hit = self.cache.remove(i).expect("just found");
            let out = (hit.1.clone(), hit.2.clone());
            self.cache.push_back(hit);
            return out;
        }
        let mut score = Score::new(
            self.track,
            key.kind,
            key.bpm,
            key.bars,
            key.from_bar,
            key.variation,
        );
        score.transpose(key.semitones);
        if key.entrance {
            score.entrance();
        }
        let score = Arc::new(score);
        let sr = self.sr as f32;
        let section = Arc::new(Section {
            stems: Default::default(),
            stinger: OnceLock::new(),
            duck: render::duck_curve(&score, sr),
            frames: render::frame_of(score.beats(), key.bpm, sr),
            beat_frames: 60.0 / key.bpm * self.sr as f64,
        });
        let drive = self.track.drive;
        for (i, layer) in Layer::ALL.into_iter().enumerate() {
            let (score, section) = (score.clone(), Arc::downgrade(&section));
            self.pool.push(Box::new(move || {
                // Gone when it was only prepared and never wanted.
                if let Some(section) = section.upgrade() {
                    let _ = section.stems[i].set(render::layer(&score, layer, drive, sr));
                }
            }));
        }
        let (sc, weak) = (score.clone(), Arc::downgrade(&section));
        self.pool.push(Box::new(move || {
            if let Some(section) = weak.upgrade() {
                let _ = section.stinger.set(render::stinger(&sc, sr));
            }
        }));
        self.cache.push_back((key, score.clone(), section.clone()));
        while self.cache.len() > 3 {
            self.cache.pop_front();
        }
        (score, section)
    }

    /// Start rendering a section that may be queued next, so it is ready the
    /// moment it is. Optional.
    pub fn prepare(&mut self, kind: SectionKind, bpm: f64, bars: u32) {
        let key = self.key(kind, bpm.clamp(40.0, 260.0), bars.clamp(1, 16));
        self.section(key);
    }

    /// Put a section after everything queued so far. The notes are known at
    /// once; the audio is rendered in the background, the pulse first. Queue
    /// it a couple of seconds ahead. `bars` is 1 to 16 (4 and 8 fit best).
    pub fn queue(&mut self, kind: SectionKind, bpm: f64, bars: u32) -> Segment {
        let (bpm, bars) = (bpm.clamp(40.0, 260.0), bars.clamp(1, 16));
        let key = self.key(kind, bpm, bars);
        let (score, section) = self.section(key);
        if key.from_bar == 0 {
            self.rounds[kind as usize] = self.rounds[kind as usize].wrapping_add(1);
        }
        self.last = Some((kind, key.from_bar + bars, key.variation));
        self.last_bpm = bpm;
        self.entrance = false;
        let start = self.next_frame;
        let segment = Segment {
            kind,
            start_time: start as f64 / self.sr as f64,
            start_beat: self.next_beat,
            bpm,
            bars,
            beats: score.beats(),
            track: self.track.id,
            score,
        };
        self.next_frame += section.frames as i64;
        self.next_beat += segment.beats;
        self.placed.push_back((start, section.clone()));
        let _ = self.tx.send(Placed { start, section });
        segment
    }

    /// Call every frame with the song time. When nothing was queued and the
    /// music is about to run out, it carries itself on by two bars and
    /// returns them (never after an outro).
    pub fn update(&mut self, song_time: f64) -> Option<Segment> {
        let now = (song_time * self.sr as f64) as i64;
        let keep = (RING + 2) * self.sr as i64;
        while self
            .placed
            .front()
            .is_some_and(|(s, x)| s + x.frames as i64 + keep < now)
        {
            self.placed.pop_front();
        }
        let (kind, ..) = self.last?;
        if (self.next_frame - now) as f64 > 1.5 * self.sr as f64 {
            return None;
        }
        let kind = match kind {
            SectionKind::Outro => return None,
            SectionKind::Build => SectionKind::Drop,
            SectionKind::Intro => SectionKind::Verse,
            k => k,
        };
        Some(self.queue(kind, self.last_bpm, 2))
    }

    /// Song time where the queued music ends.
    pub fn end_time(&self) -> f64 {
        self.next_frame as f64 / self.sr as f64
    }

    /// 0 = just the pulse, 1 = everything. Takes effect on the next beat.
    pub fn set_intensity(&self, x: f32) {
        store(&self.controls.intensity, x.clamp(0.0, 1.0));
    }

    /// Under water (1) or clear (0).
    pub fn set_muffle(&self, x: f32) {
        store(&self.controls.muffle, x.clamp(0.0, 1.0));
    }

    /// Make room for the coach's voice.
    pub fn duck_for_voice(&self, on: bool) {
        self.controls.voice.store(on, Ordering::Relaxed);
    }

    /// A crash and a sub drop on the next beat.
    pub fn hit(&self) {
        self.controls.hits.fetch_add(1, Ordering::Relaxed);
    }

    /// A two-beat drum fill from the next beat.
    pub fn fill(&self) {
        self.controls.fills.fetch_add(1, Ordering::Relaxed);
    }

    /// The payoff: an impact and a rising fanfare on the next beat, with
    /// every layer open for eight beats whatever the intensity.
    pub fn breakthrough(&self) {
        self.controls.breakthroughs.fetch_add(1, Ordering::Relaxed);
    }

    /// How loud each layer is right now (0..1), in [`Layer::ALL`] order.
    pub fn layer_gains(&self) -> [f32; LAYERS] {
        std::array::from_fn(|i| load(&self.controls.gains[i]))
    }

    /// Every queued section is fully rendered.
    pub fn ready(&self) -> bool {
        self.placed
            .iter()
            .all(|(_, s)| s.stinger.get().is_some() && s.stems.iter().all(|s| s.get().is_some()))
    }

    /// Block until [`ready`](Self::ready) (offline rendering and tests).
    pub fn wait_ready(&self) {
        while !self.ready() {
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        {
            let mut q = self.pool.jobs.lock().unwrap();
            q.0.clear();
            q.1 = true;
        }
        self.pool.ready.notify_all();
        for w in self.workers.drain(..) {
            let _ = w.join();
        }
    }
}

/// Frames mixed at a time: gains move in steps this fine.
const CHUNK: usize = 64;
const MAX_PLACED: usize = 16;
const MAX_SHOTS: usize = 40;
/// Seconds a section is kept after its end, and a thrown-in sound after its
/// start: longer than the slowest fanfare.
const RING: i64 = 7;

struct Playing {
    start: i64,
    section: Arc<Section>,
    /// Fade of layers whose audio came late.
    fade: [f32; LAYERS],
}

#[derive(Clone, Copy)]
enum ShotKind {
    Impact,
    Crash,
    Snare,
    Tom(u8),
    /// The stinger of the section that starts at this frame.
    Stinger(i64),
}

#[derive(Clone, Copy)]
struct Shot {
    kind: ShotKind,
    at: i64,
    gain: f32,
}

/// The audio callback's side of a [`Session`]. Neither allocates nor locks.
pub struct Stream {
    rx: Receiver<Placed>,
    controls: Arc<Controls>,
    shots: Arc<OnceLock<Shots>>,
    sr: f32,
    playing: Vec<Playing>,
    active: Vec<Shot>,
    gain: [f32; LAYERS],
    target: [f32; LAYERS],
    beat: (i64, i64),
    seen: (u32, u32, u32),
    /// Every layer is open until this frame.
    open_until: i64,
    voice: f32,
    muffle: f32,
    lp: [[f32; 2]; 2],
    /// Low part of the signal, for the air added on top.
    air: [f32; 2],
    /// Compressor's detector.
    env: f32,
}

impl Stream {
    fn new(
        rx: Receiver<Placed>,
        controls: Arc<Controls>,
        shots: Arc<OnceLock<Shots>>,
        sr: f32,
    ) -> Self {
        Self {
            rx,
            controls,
            shots,
            sr,
            playing: Vec::with_capacity(MAX_PLACED),
            active: Vec::with_capacity(MAX_SHOTS),
            gain: [0.0; LAYERS],
            target: [0.0; LAYERS],
            beat: (i64::MIN, 0),
            seen: (0, 0, 0),
            open_until: i64::MIN,
            voice: 0.0,
            muffle: 0.0,
            lp: [[0.0; 2]; 2],
            air: [0.0; 2],
            env: 0.0,
        }
    }

    fn shoot(&mut self, kind: ShotKind, at: i64, gain: f32) {
        if self.active.len() < MAX_SHOTS {
            self.active.push(Shot { kind, at, gain });
        }
    }

    /// Take the controls over just before each beat, so what comes in does so
    /// on the beat with its attack whole.
    fn on_beat(&mut self, pos: i64) {
        let ahead = pos + (0.03 * self.sr) as i64;
        let Some((start, beat_frames)) = self
            .playing
            .iter()
            .find(|p| ahead >= p.start && ahead < p.start + p.section.frames as i64)
            .map(|p| (p.start, p.section.beat_frames))
        else {
            return;
        };
        let beat = ((ahead - start) as f64 / beat_frames) as i64;
        if self.beat == (start, beat) {
            return;
        }
        let first = self.beat.0 == i64::MIN;
        self.beat = (start, beat);
        let at = |b: f64| start + (b * beat_frames).round() as i64;
        let big = self.controls.breakthroughs.load(Ordering::Relaxed);
        if big != self.seen.2 {
            self.seen.2 = big;
            self.open_until = at(beat as f64 + 8.0);
            self.shoot(ShotKind::Impact, at(beat as f64), 0.3);
            self.shoot(ShotKind::Crash, at(beat as f64), 0.2);
            self.shoot(ShotKind::Stinger(start), at(beat as f64), 1.0);
        }
        // Half a beat of slack for the rounding of a new tempo.
        let open = at(beat as f64 + 0.5) < self.open_until;
        let x = if open {
            1.0
        } else {
            load(&self.controls.intensity)
        };
        for (i, l) in Layer::ALL.into_iter().enumerate() {
            self.target[i] = l.gain(x);
        }
        if first {
            self.gain = self.target;
        }
        let hits = self.controls.hits.load(Ordering::Relaxed);
        if hits != self.seen.0 {
            self.seen.0 = hits;
            self.shoot(ShotKind::Impact, at(beat as f64), 0.3);
            self.shoot(ShotKind::Crash, at(beat as f64), 0.17);
        }
        let fills = self.controls.fills.load(Ordering::Relaxed);
        if fills != self.seen.1 {
            self.seen.1 = fills;
            const FILL: &[u8; 8] = b"ss1s2233";
            for (k, c) in FILL.iter().enumerate() {
                let kind = match c {
                    b's' => ShotKind::Snare,
                    c => ShotKind::Tom(c - b'1'),
                };
                let g = 0.3 + 0.02 * k as f32;
                self.shoot(kind, at(beat as f64 + k as f64 * 0.25), g);
            }
        }
    }

    fn chunk(&mut self, pos: i64, out: &mut [f32]) {
        let n = out.len() / 2;
        self.on_beat(pos);
        let mut mix = [[0.0f32; 2]; CHUNK];
        // Layers in within a sixteenth or so, out more gently.
        let dt = n as f32 / self.sr;
        let up = 1.0 - (-dt / 0.02).exp();
        let down = 1.0 - (-dt / 0.16).exp();
        let slow = 1.0 - (-dt / 0.12).exp();
        let mut from = self.gain;
        for (g, t) in self.gain.iter_mut().zip(self.target) {
            *g += (t - *g) * if t > *g { up } else { down };
        }
        let voice = if self.controls.voice.load(Ordering::Relaxed) {
            1.0
        } else {
            0.0
        };
        let v0 = self.voice;
        self.voice += (voice - self.voice) * slow;
        let mut to = self.gain;
        for (i, l) in Layer::ALL.into_iter().enumerate() {
            let cut = match l {
                Layer::Lead | Layer::Guitar => 0.72,
                Layer::Arp | Layer::Heavy | Layer::Snare | Layer::Fx => 0.55,
                Layer::Pad | Layer::Perc | Layer::Hats => 0.45,
                Layer::Kick | Layer::Bass => 0.3,
            };
            from[i] *= 1.0 - cut * v0;
            to[i] *= 1.0 - cut * self.voice;
            store(&self.controls.gains[i], self.gain[i]);
        }
        let kick = from[Layer::Kick as usize].min(1.0);
        let inv = 1.0 / n as f32;
        for p in &mut self.playing {
            let rel = pos - p.start;
            if rel + n as i64 <= 0 {
                continue;
            }
            for (i, l) in Layer::ALL.into_iter().enumerate() {
                let Some(stem) = p.section.stems[i].get() else {
                    // Come in softly if that's after the start.
                    p.fade[i] = if rel > 0 { 0.0 } else { 1.0 };
                    continue;
                };
                let f0 = p.fade[i];
                p.fade[i] = (f0 + dt / 0.03).min(1.0);
                if from[i] < 1e-4 && to[i] < 1e-4 || rel >= stem.frames() as i64 {
                    continue;
                }
                let depth = render::duck_depth(l) * kick;
                let (g0, g1) = (from[i] * f0 * STEM_SCALE, to[i] * p.fade[i] * STEM_SCALE);
                let skip = (-rel).max(0) as usize;
                let at = (rel + skip as i64) as usize;
                let src = &stem.data[at * 2..];
                for (k, (m, s)) in mix[skip..n].iter_mut().zip(src.chunks_exact(2)).enumerate() {
                    let mut g = g0 + (g1 - g0) * (k + skip) as f32 * inv;
                    if depth > 0.0 {
                        let d = at + k;
                        let j = d / DUCK_STEP;
                        if let (Some(a), Some(b)) =
                            (p.section.duck.get(j), p.section.duck.get(j + 1))
                        {
                            let u = (d % DUCK_STEP) as f32 / DUCK_STEP as f32;
                            g *= 1.0 - depth * (a + (b - a) * u);
                        }
                    }
                    m[0] += s[0] as f32 * g;
                    m[1] += s[1] as f32 * g;
                }
            }
        }
        if let Some(shots) = self.shots.get() {
            for s in &self.active {
                if let ShotKind::Stinger(start) = s.kind {
                    let stem = self
                        .playing
                        .iter()
                        .find(|p| p.start == start)
                        .and_then(|p| p.section.stinger.get());
                    if let Some(stem) = stem {
                        for (k, m) in mix[..n].iter_mut().enumerate() {
                            let i = pos + k as i64 - s.at;
                            if i >= 0 && (i as usize) < stem.frames() {
                                let i = i as usize * 2;
                                m[0] += stem.data[i] as f32 * STEM_SCALE * s.gain;
                                m[1] += stem.data[i + 1] as f32 * STEM_SCALE * s.gain;
                            }
                        }
                    }
                    continue;
                }
                let b = match s.kind {
                    ShotKind::Impact => &shots.impact,
                    ShotKind::Crash => &shots.crash,
                    ShotKind::Snare => &shots.snare,
                    ShotKind::Tom(i) => &shots.toms[i as usize % 3],
                    ShotKind::Stinger(_) => continue,
                };
                for (k, m) in mix[..n].iter_mut().enumerate() {
                    let i = pos + k as i64 - s.at;
                    if i >= 0 && (i as usize) < b.l.len() {
                        m[0] += b.l[i as usize] * s.gain;
                        m[1] += b.r[i as usize] * s.gain;
                    }
                }
            }
        }
        let far = RING * self.sr as i64;
        self.active.retain(|s| pos < s.at + far);
        self.master(&mut mix[..n], out, slow);
    }

    /// Muffle, glue compression, then a soft clip instead of hard peaks.
    fn master(&mut self, mix: &mut [[f32; 2]], out: &mut [f32], slow: f32) {
        self.muffle += (load(&self.controls.muffle) - self.muffle) * slow;
        if self.muffle > 0.002 {
            let fc = 16_000.0 * (450.0f32 / 16_000.0).powf(self.muffle);
            let a = 1.0 - (-std::f32::consts::TAU * fc / self.sr).exp();
            for m in mix.iter_mut() {
                for (x, z) in m.iter_mut().zip(self.lp.iter_mut()) {
                    z[0] += (*x - z[0]) * a;
                    z[1] += (z[0] - z[1]) * a;
                    *x = z[1];
                }
            }
        } else {
            for (c, z) in self.lp.iter_mut().enumerate() {
                *z = [mix[mix.len() - 1][c]; 2];
            }
        }
        let att = 1.0 - (-1.0 / (0.012 * self.sr)).exp();
        let rel = 1.0 - (-1.0 / (0.18 * self.sr)).exp();
        // About 2:1 over the threshold, on power.
        const THRESHOLD: f32 = 0.045;
        let makeup = db(MAKEUP_DB);
        // A gentle lift from about 4 kHz up.
        let shelf = 1.0 - (-std::f32::consts::TAU * 4_000.0 / self.sr).exp();
        for m in mix.iter_mut() {
            for (x, z) in m.iter_mut().zip(&mut self.air) {
                *z += (*x - *z) * shelf;
                *x += (*x - *z) * 0.45;
            }
        }
        for (m, o) in mix.iter().zip(out.chunks_exact_mut(2)) {
            let p = 0.5 * (m[0] * m[0] + m[1] * m[1]);
            self.env += (p - self.env) * if p > self.env { att } else { rel };
            let g = if self.env > THRESHOLD {
                (THRESHOLD / self.env).sqrt().sqrt()
            } else {
                1.0
            } * makeup;
            o[0] += clip(m[0] * g);
            o[1] += clip(m[1] * g);
        }
    }
}

const MAKEUP_DB: f32 = 3.0;

/// Straight up to 0.55, then bending over towards 0.97.
fn clip(x: f32) -> f32 {
    const K: f32 = 0.55;
    const TOP: f32 = 0.97 - K;
    let a = x.abs();
    if a <= K {
        x
    } else {
        (K + TOP * ((a - K) / TOP).tanh()).copysign(x)
    }
}

impl StreamSource for Stream {
    fn render(&mut self, pos: i64, out: &mut [f32]) {
        while self.playing.len() < MAX_PLACED {
            let Ok(p) = self.rx.try_recv() else { break };
            self.playing.push(Playing {
                start: p.start,
                section: p.section,
                fade: [1.0; LAYERS],
            });
        }
        let ring = RING * self.sr as i64;
        self.playing
            .retain(|p| pos < p.start + p.section.frames as i64 + ring);
        for (i, c) in out.chunks_mut(CHUNK * 2).enumerate() {
            self.chunk(pos + (i * CHUNK) as i64, c);
        }
    }
}
