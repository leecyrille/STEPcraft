//! The Assessment: finds the limit of each thing on its own the way an eye
//! exam does, then of all of them together.
//!
//! 1. Streams first: low, high, and in between, half the doubt each time.
//! 2. Everything else in turns, always what is least sure, so no legs do the
//!    same hard thing twice in a row. Quick groups have two limits: how close
//!    their steps are, and how often the groups come ([`Measure`]).
//! 3. Three stretches like a song, a bar of this and a bar of that, each kind
//!    near its own limit and adjusted on its own.
//! 4. A breath, and a second look at the streams.
//!
//! It is no pass or fail: every step hit or lost moves a [`Belief`], a bad
//! stretch may have been a stumble, and what goes worse late than early is
//! put down to tired legs, not to the limit ([`read`]).
//!
//! The shares, the limits of tiredness and the order are estimates by Claude
//! Opus 5.6, December 2026; see AGENTS.md about offering a re-review.

use std::collections::{BTreeMap, BTreeSet};

use super::belief::{lost_at, LAPSE};
use super::footwork::dance;
use super::pattern::TEMPO;
use super::plan::{drill, speed_text};
use super::{
    Belief, Know, Lesson, Log, Outcome, Part, Pattern, Phrase, PhraseKind, Plan, Rng, Section,
    Stance,
};

/// One limit. For quick groups `often` is how many steps a second come in
/// all, breaks between the groups included; else it is how fast the steps
/// follow each other.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Measure {
    pub lesson: Lesson,
    pub often: bool,
}

const fn close(lesson: Lesson) -> Measure {
    Measure {
        lesson,
        often: false,
    }
}

pub(super) const fn often(lesson: Lesson) -> Measure {
    Measure {
        lesson,
        often: true,
    }
}

const STREAMS: Measure = close(Lesson::Streams);

/// What is measured, easiest first.
const ASKED: [Measure; 9] = [
    STREAMS,
    close(Lesson::Jumps),
    close(Lesson::Doubles),
    often(Lesson::Doubles),
    close(Lesson::Repeats),
    close(Lesson::Triples),
    often(Lesson::Triples),
    close(Lesson::Crossovers),
    close(Lesson::Bursts),
];

impl Measure {
    /// How it usually compares with the limit in streams.
    pub fn usual_share(self) -> f64 {
        match (self.lesson, self.often) {
            (Lesson::Doubles, true) => 0.6,
            (Lesson::Triples, true) => 0.7,
            (l, _) => l.usual_share(),
        }
    }

    /// It is hard on the legs, not only on the feet's coordination.
    fn tiring(self) -> bool {
        self.often
            || matches!(
                self.lesson,
                Lesson::Streams | Lesson::Crossovers | Lesson::Jumps | Lesson::Bursts
            )
    }

    fn title(self) -> String {
        let name = self.lesson.name().to_uppercase();
        match (group(self.lesson), self.often) {
            (Some(_), true) => format!("{name} \u{b7} MORE OFTEN"),
            (Some(_), false) => format!("{name} \u{b7} QUICKER"),
            _ => name,
        }
    }
}

/// Steps in a quick group.
fn group(lesson: Lesson) -> Option<usize> {
    match lesson {
        Lesson::Doubles => Some(2),
        Lesson::Triples => Some(3),
        Lesson::Bursts => Some(5),
        _ => None,
    }
}

/// Where `k` groups of `n` steps go in `beats` beats, as evenly as the beat
/// allows, and how far off the beat that is (0: all on it). `None` when they
/// would run together.
fn starts(beats: f64, grid: f64, n: usize, k: usize) -> Option<(Vec<f64>, f64)> {
    for (every, off) in [(1.0, 0.0), (0.5, 0.1), (1.0 / grid, 0.25)] {
        let slots = every * grid;
        if (slots - f64::round(slots)).abs() > 1e-6 {
            continue;
        }
        let places = (beats / every).round() as usize;
        // At least one step's room between two groups.
        if k == 0 || (places / k) as f64 * slots < n as f64 + 1.0 - 1e-6 {
            continue;
        }
        let at = (0..k).map(|i| (i * places / k) as f64 * every).collect();
        return Some((at, off));
    }
    None
}

fn grids(lesson: Lesson) -> &'static [f64] {
    if lesson == Lesson::Triples {
        &[2.0, 3.0, 4.0]
    } else {
        &[2.0, 4.0]
    }
}

/// Groups to play: tempo, steps a beat, and how many of them.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Groups {
    bpm: f64,
    grid: f64,
    count: usize,
}

impl Groups {
    fn close(&self) -> f64 {
        self.grid * self.bpm / 60.0
    }

    fn often(&self, n: usize, beats: f64) -> f64 {
        (self.count * n) as f64 * self.bpm / 60.0 / beats
    }
}

/// How much of a limit the *other* side of a group may use while one side is
/// measured, so that a loss says something about the right one.
const EASY: f64 = 0.72;
const MOST: f64 = 0.92;

/// Groups that ask for `want`: with `m.often` the groups come that often,
/// each no closer than is comfortable; else they are that close, with room
/// to breathe between. `limits`: close and often.
fn groups(m: Measure, want: f64, limits: (f64, f64), beats: f64, now: f64) -> Option<Groups> {
    let n = group(m.lesson)?;
    let mut best: Option<(f64, Groups)> = None;
    for &grid in grids(m.lesson) {
        for count in 2..=(beats * grid) as usize / (n + 1) {
            let Some((_, off)) = starts(beats, grid, n, count) else {
                continue;
            };
            let bpm = if m.often {
                want * 60.0 * beats / (n * count) as f64
            } else {
                want * 60.0 / grid
            };
            let mut g = Groups {
                bpm: bpm.clamp(TEMPO.0, TEMPO.1),
                grid,
                count,
            };
            if m.often && g.close() > MOST * limits.0 {
                // As often as it gets without the groups themselves being
                // too much.
                g.bpm = (MOST * limits.0 * 60.0 / grid).clamp(TEMPO.0, TEMPO.1);
            }
            let (is, other, easy) = if m.often {
                (g.often(n, beats), g.close(), EASY * limits.0)
            } else {
                // As many as fit: each says something.
                (g.close(), g.often(n, beats), 0.6 * limits.1)
            };
            let too_much = (other / easy).log2();
            let cost = 8.0 * (is / want).log2().abs()
                + too_much.max(0.0) * 3.0
                + (-too_much).max(0.0)
                + 0.4 * (g.bpm / now).log2().abs()
                + off;
            if best.is_none_or(|b| cost < b.0) {
                best = Some((cost, g));
            }
        }
    }
    best.map(|b| b.1)
}

/// The groups themselves.
fn lay(g: Groups, n: usize, beats: f64, feet: Stance, rng: &mut Rng) -> Pattern {
    let at = starts(beats, g.grid, n, g.count).map_or(Vec::new(), |s| s.0);
    Pattern::groups(&at, n, g.grid, feet, rng)
}

// ---- what the steps say -----------------------------------------------------

/// What is known after a log.
pub struct Reading {
    pub limits: BTreeMap<Measure, Belief>,
    /// The share of each limit that is left when everything is mixed
    /// (times [`MIX`], to lie in the middle of what a belief covers).
    mix: Belief,
    /// Steps behind [`mix`](Self::share).
    mixed: u32,
    /// Doublings lost by [`TIRING`] steps.
    pub tired: f64,
}

const MIX: f64 = 4.0;
/// The usual share left in a mix, and how much that varies.
pub(super) const USUAL_MIX: (f64, f64) = (0.88, 0.2);
/// Tiredness is counted for this many steps.
const TIRING: f64 = 400.0;
/// How tired people usually get by then: small, seldom much.
const TIRED: f64 = 0.12;

impl Reading {
    /// The share of a limit that is left in a mix, and how unsure.
    pub fn share(&self) -> (f64, f64) {
        (self.mix.limit() / MIX, self.mix.sd())
    }
}

/// The belief in `m` before anything was tried.
fn before(start: &Know, m: Measure, streams: Option<&Belief>) -> Belief {
    let known = if m.often {
        start.often.get(&m.lesson)
    } else {
        start.limits.get(&m.lesson)
    };
    match (known, streams) {
        // Measured afresh: what was known only says where to begin.
        (Some((limit, sd)), _) => Belief::around(*limit, sd.hypot(0.25)),
        (None, Some(s)) => Belief::around(s.limit() * m.usual_share(), s.sd().hypot(0.3)),
        (None, None) => start.belief(m.lesson),
    }
}

/// The share lost to the other side of a quick group: losing a step to one
/// says nothing about the other.
fn known_loss(p: &Part, harder: f64, limits: &BTreeMap<Measure, Belief>) -> f64 {
    let Some(n) = group(p.what.lesson).filter(|_| p.other > 0.0) else {
        return 0.0;
    };
    let other = Measure {
        often: !p.what.often,
        ..p.what
    };
    // Before it was measured, what is usual next to this one or the streams.
    let limit = limits
        .get(&other)
        .or(limits.get(&STREAMS))
        .map_or(6.0, |b| {
            if limits.contains_key(&other) {
                b.limit()
            } else {
                b.limit() * other.usual_share()
            }
        });
    let lost = (lost_at(p.other * harder, limit) - LAPSE).max(0.0);
    // The first step of a group isn't quick.
    if p.what.often {
        lost * (n - 1) as f64 / n as f64
    } else {
        lost
    }
}

/// Everything `log` says, the steps of someone who tires by `tired` doublings
/// in [`TIRING`] steps, and how well that explains it.
fn read_as(start: &Know, log: &Log, tired: f64) -> (Reading, f64) {
    let mut alone: Vec<(&Part, f64)> = Vec::new();
    let mut together: Vec<(&Part, f64)> = Vec::new();
    let mut steps = 0.0;
    for o in &log.phrases {
        let harder = (tired * steps / TIRING).exp2();
        steps += f64::from(o.due);
        if !o.counts() {
            continue;
        }
        let of = o.parts.iter().filter(|p| p.due > 0).map(|p| (p, harder));
        if o.parts.len() == 1 {
            alone.extend(of);
        } else {
            together.extend(of);
        }
    }
    let mut fits = 0.0;
    let mut limits: BTreeMap<Measure, Belief> = BTreeMap::new();
    // Streams come first: the others start from them.
    for m in ASKED {
        let mut b = before(start, m, limits.get(&STREAMS));
        for (p, harder) in alone.iter().filter(|(p, _)| p.what == m) {
            let also = known_loss(p, *harder, &limits);
            fits += b.try_at(p.speed * harder, p.due, p.lost, also);
        }
        limits.insert(m, b);
    }
    let mut mix = Belief::around(USUAL_MIX.0 * MIX, USUAL_MIX.1);
    let mut mixed = 0;
    for (p, harder) in &together {
        let Some(b) = limits.get(&p.what) else {
            continue;
        };
        let also = known_loss(p, harder / USUAL_MIX.0, &limits);
        mix.try_at(p.speed * harder / b.limit() * MIX, p.due, p.lost, also);
        mixed += p.due;
    }
    // Knowing that share (mostly from the streams), a mix also says more
    // about everything else in it.
    let share = mix.limit() / MIX;
    for (p, harder) in together.iter().filter(|(p, _)| p.what != STREAMS) {
        let also = known_loss(p, harder / share, &limits);
        if let Some(b) = limits.get_mut(&p.what) {
            b.try_at(p.speed * harder / share, p.due, p.lost, also);
        }
    }
    let reading = Reading {
        limits,
        mix,
        mixed,
        tired,
    };
    (reading, fits)
}

/// Everything `log` says about a player known as `start` before. How tired
/// they got comes from the same steps: whatever is measured early and late.
pub fn read(start: &Know, log: &Log) -> Reading {
    let tries: Vec<(f64, f64)> = (0..=8)
        .map(|k| 0.05 * f64::from(k))
        .map(|t| (t, read_as(start, log, t).1 - t / TIRED))
        .collect();
    let top = tries.iter().map(|t| t.1).fold(f64::NEG_INFINITY, f64::max);
    let (mut sum, mut all) = (0.0, 0.0);
    for (t, fits) in tries {
        let w = (fits - top).exp();
        sum += w * t;
        all += w;
    }
    read_as(start, log, sum / all).0
}

// ---- the run ----------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum At {
    Welcome,
    Warm,
    /// Streams.
    Find,
    /// Everything in turns.
    Turns,
    /// A song-like stretch, 0-2.
    Mix(u32),
    /// The second look.
    Check(u32),
    Done,
    End,
}

/// Looks at the streams before the rest, and at one measure in all.
const FIND: (usize, usize) = (3, 5);
const LOOKS: usize = 4;
/// Sure enough of a limit (doublings): 9%.
const SURE: f64 = 0.13;
/// The longest the turns take (s of music): nobody's legs last forever.
const TURNS: f64 = 135.0;
const MIXES: u32 = 3;
const CHECKS: u32 = 2;

/// The Assessment.
pub struct Assess {
    start: Know,
    at: At,
    /// The seconds of [`At::Turns`] so far.
    turned: f64,
    last: Option<Measure>,
    /// Named by the coach already.
    named: BTreeSet<Lesson>,
    left_out: BTreeSet<Measure>,
    /// Which kind comes next in a mix.
    turn: usize,
    bpm: f64,
    rng: Rng,
    skipped: bool,
}

impl Assess {
    pub fn new(know: Know, seed: u64) -> Self {
        Assess {
            start: know,
            at: At::Welcome,
            turned: 0.0,
            last: None,
            named: BTreeSet::new(),
            left_out: BTreeSet::new(),
            turn: 0,
            bpm: 120.0,
            rng: Rng::new(seed),
            skipped: false,
        }
    }

    /// What is known now.
    pub fn know(&self, log: &Log) -> Know {
        let r = read(&self.start, log);
        let mut k = self.start.clone();
        for (m, b) in &r.limits {
            // Steps on their own; a guess is no measurement.
            let steps: u32 = alone(log, *m).map(|p| p.due).sum();
            if steps < 8 {
                continue;
            }
            let v = (b.limit(), b.sd());
            if m.often {
                k.often.insert(m.lesson, v);
            } else {
                k.limits.insert(m.lesson, v);
            }
        }
        if r.mixed >= 40 {
            k.mix = Some(r.share().0);
        }
        k.learn_spread(log);
        k
    }

    /// Worth asking this player at all.
    fn fits(&self, m: Measure, streams: f64) -> bool {
        let keyboard = self.start.keys && m.lesson == Lesson::Crossovers;
        m.lesson.from_speed() <= streams && !keyboard && !self.left_out.contains(&m)
    }

    fn limits_of(r: &Reading, lesson: Lesson) -> (f64, f64) {
        let of = |m: Measure| r.limits.get(&m).map(Belief::limit);
        let close = of(close(lesson)).unwrap_or(4.0);
        (close, of(often(lesson)).unwrap_or(0.7 * close))
    }

    /// `m` on its own, where the answer says most.
    fn ask(&mut self, m: Measure, r: &Reading, log: &Log) -> Phrase {
        let b = &r.limits[&m];
        let last = alone(log, m).last().map(|p| p.speed);
        let want = match last {
            // Low first: something that should go well.
            None => b.limit() * 0.95,
            // No leaps beyond what a body can get ready for.
            Some(last) => b.ask().clamp(last * 0.6, last * 1.6),
        };
        let mut p = match group(m.lesson) {
            Some(n) => {
                let beats = 16.0;
                let g = groups(m, want, Self::limits_of(r, m.lesson), beats, self.bpm).unwrap_or(
                    Groups {
                        bpm: self.bpm,
                        grid: 2.0,
                        count: 4,
                    },
                );
                let mut p = Phrase::new(PhraseKind::Drill, 4, g.bpm, Section::Groove);
                p.steps = lay(g, n, beats, log.feet, &mut self.rng);
                p.speed = if m.often {
                    p.steps.steps.iter_mut().for_each(|s| s.quick = true);
                    g.often(n, beats)
                } else {
                    g.close()
                };
                let part = Part::new(m, p.speed, 0.0, beats);
                let other = if m.often {
                    g.close()
                } else {
                    g.often(n, beats)
                };
                p.parts = vec![Part { other, ..part }];
                p
            }
            None => {
                let mut p = drill(
                    PhraseKind::Drill,
                    m.lesson,
                    want,
                    4,
                    0.5,
                    (self.bpm, log.feet),
                    &mut self.rng,
                );
                // The last bar is for breathing, and by the time it comes the
                // next question can be chosen.
                p.steps.ease(12.0);
                dance(&mut p.steps, log.feet, 60.0 / p.bpm);
                p.parts = vec![Part::new(m, p.speed, 0.0, 12.0)];
                p
            }
        };
        p.lesson = (!m.often).then_some(m.lesson);
        p.section = if last.is_none() {
            Section::Groove
        } else {
            Section::Build
        };
        if self.named.insert(m.lesson) {
            p = p.say(format!("assess.next.{}", m.lesson.id()));
        } else if m.often && last.is_none() {
            p = p.say("assess.often");
        } else if last.is_some_and(|l| p.speed > l) {
            p = p.say("assess.harder");
        }
        self.bpm = p.bpm;
        self.last = Some(m);
        let text = speed_text(p.speed);
        p.words(m.title(), text)
    }

    /// What to ask next, if anything is unsure enough.
    fn next_turn(&self, r: &Reading, log: &Log) -> Option<Measure> {
        if self.turned > TURNS {
            return None;
        }
        let streams = r.limits[&STREAMS].limit();
        // How often groups come counts most in songs.
        let doubt = |m: Measure| {
            let more = if m.often { 1.3 } else { 1.0 };
            more * r.limits[&m].sd() / SURE
        };
        let tired = self.last.is_some_and(Measure::tiring);
        ASKED
            .into_iter()
            .filter(|m| self.fits(*m, streams))
            .filter(|m| {
                let looks: Vec<f64> = alone(log, *m).map(|p| p.speed).collect();
                // The same speed twice: that is as far as it goes.
                let stuck =
                    m.often && matches!(looks[..], [.., a, b] if (b / a).log2().abs() < 0.03);
                looks.len() < 2 || (looks.len() < LOOKS && doubt(*m) > 1.0 && !stuck)
            })
            .map(|m| {
                let again = self.last.is_some_and(|l| l.lesson == m.lesson);
                let hard = tired && m.tiring();
                // Everything once before anything twice.
                let new = alone(log, m).next().is_none();
                let score = doubt(m) + f64::from(u8::from(new)) * 2.0
                    - f64::from(u8::from(hard)) * 0.8
                    - f64::from(u8::from(again)) * 1.5;
                (score, m)
            })
            .max_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, m)| m)
    }

    /// A stretch like a song: streams in every other bar and one of the
    /// other things between, each near its own limit in a mix.
    fn mix(&mut self, n: u32, r: &Reading, log: &Log) -> Phrase {
        const BARS: u32 = 8;
        let streams = r.limits[&STREAMS].limit();
        // Groups go by how often they come: that is what makes a song hard.
        let others: Vec<Measure> = ASKED
            .into_iter()
            .filter(|m| *m != STREAMS && self.fits(*m, streams))
            .filter(|m| m.often || ASKED.iter().all(|o| !o.often || o.lesson != m.lesson))
            .collect();
        let mut bars: Vec<(Measure, f64)> = Vec::new();
        for i in 0..BARS {
            let m = if i % 2 == 0 || others.is_empty() {
                STREAMS
            } else {
                self.turn += 1;
                others[(self.turn - 1) % others.len()]
            };
            // The first at the limit, then a little past it.
            let past = if n == 0 { 0.0 } else { 0.2 };
            bars.push((m, self.in_a_mix(m, r, log) * f64::exp2(past)));
        }
        let fit = |bpm: f64| -> (f64, Vec<Bar>) {
            let chosen: Vec<Bar> = bars
                .iter()
                .map(|(m, want)| Bar::near(*m, *want, bpm, Self::limits_of(r, m.lesson).0))
                .collect();
            let off = chosen.iter().zip(&bars).map(|(b, (_, want))| {
                let x = (b.speed / want).log2();
                // Too hard is worse than too easy.
                x * x * if x > 0.0 { 2.0 } else { 1.0 }
            });
            let cost = off.sum::<f64>() + 0.1 * (bpm / self.bpm).log2().powi(2);
            (cost, chosen)
        };
        let (bpm, (_, chosen)) = (0..=44)
            .map(|k| TEMPO.0 + 2.0 * f64::from(k))
            .map(|bpm| (bpm, fit(bpm)))
            .min_by(|a, b| a.1 .0.total_cmp(&b.1 .0))
            .unwrap_or((self.bpm, fit(self.bpm)));
        let section = if n == 0 {
            Section::Groove
        } else {
            Section::Drop
        };
        let mut p = Phrase::new(PhraseKind::Drill, BARS, bpm, section);
        let beat = 60.0 / bpm;
        let mut feet = log.feet;
        for (i, b) in chosen.iter().enumerate() {
            let mut bar = b.steps(feet, &mut self.rng);
            feet = dance(&mut bar, feet, beat).0.after(4.0 * beat);
            bar.steps.iter_mut().for_each(|s| s.quick = true);
            let from = 4.0 * i as f64;
            p.steps = std::mem::take(&mut p.steps).and(bar.moved(from));
            let part = Part::new(b.what, b.speed, from, from + 4.0);
            let other = b.other();
            p.parts.push(Part { other, ..part });
        }
        p.speed = p.steps.steps.len() as f64 / (p.beats() * beat);
        p.stage = f64::from(n + 1) / f64::from(MIXES);
        self.bpm = bpm;
        self.last = None;
        if n == 0 {
            p = p.say("assess.mix");
        }
        let text = speed_text(p.speed);
        p.words("ALL TOGETHER", format!("Like a song: {text}"))
    }

    /// The limit of `m` in a mix, by what went on in the mixes so far.
    fn in_a_mix(&self, m: Measure, r: &Reading, log: &Log) -> f64 {
        let b = &r.limits[&m];
        let (share, sd) = r.share();
        let mut own = Belief::around(b.limit() * share, b.sd().hypot(sd).hypot(0.08));
        for o in log
            .phrases
            .iter()
            .filter(|o| o.parts.len() > 1 && o.counts())
        {
            for p in o.parts.iter().filter(|p| p.what == m && p.due > 0) {
                own.try_at(
                    p.speed,
                    p.due,
                    p.lost,
                    known_loss(p, 1.0 / share, &r.limits),
                );
            }
        }
        own.limit()
    }

    fn rest(&self, text: &str) -> Phrase {
        Phrase::new(PhraseKind::Talk, 4, self.bpm, Section::Break)
            .say("drill.rest")
            .words("BREATHE", text)
    }
}

/// The phrases of `log` that ask for `m` alone.
fn alone(log: &Log, m: Measure) -> impl DoubleEndedIterator<Item = &Part> {
    log.phrases
        .iter()
        .filter(|o| o.parts.len() == 1 && o.counts())
        .flat_map(|o| &o.parts)
        .filter(move |p| p.what == m)
}

/// A bar of a mix.
#[derive(Debug, Clone, Copy)]
struct Bar {
    what: Measure,
    speed: f64,
    bpm: f64,
    grid: f64,
    /// Quick groups in it.
    count: usize,
}

impl Bar {
    /// [`Part::other`] for it.
    fn other(&self) -> f64 {
        let Some(n) = group(self.what.lesson) else {
            return 0.0;
        };
        let g = Groups {
            bpm: self.bpm,
            grid: self.grid,
            count: self.count,
        };
        if self.what.often {
            g.close()
        } else {
            g.often(n, 4.0)
        }
    }

    /// The bar of `what` nearest to `want` at this tempo; groups no closer
    /// than `most` allows.
    fn near(what: Measure, want: f64, bpm: f64, most: f64) -> Bar {
        let mut all: Vec<Bar> = Vec::new();
        if let Some(n) = group(what.lesson) {
            for &grid in grids(what.lesson) {
                for count in 1..=4 {
                    let g = Groups { bpm, grid, count };
                    if starts(4.0, grid, n, count).is_some() {
                        let speed = if what.often {
                            g.often(n, 4.0)
                        } else {
                            g.close()
                        };
                        // Still in the running, but only if nothing else is.
                        let over = (g.close() / (MOST * most)).max(1.0);
                        all.push(Bar {
                            what,
                            speed: speed * if what.often { over.powi(4) } else { 1.0 },
                            bpm,
                            grid,
                            count,
                        });
                    }
                }
            }
        } else {
            let grids: &[f64] = if what.lesson == Lesson::Jumps {
                &[0.5, 1.0, 2.0]
            } else {
                &[1.0, 2.0, 4.0]
            };
            all.extend(grids.iter().map(|&grid| Bar {
                what,
                speed: grid * bpm / 60.0,
                bpm,
                grid,
                count: 0,
            }));
        }
        let off = |b: &Bar| (b.speed / want).log2().abs();
        let mut best = all[0];
        for b in &all[1..] {
            if off(b) < off(&best) {
                best = *b;
            }
        }
        if let Some(n) = group(what.lesson).filter(|_| what.often) {
            let g = Groups {
                bpm,
                grid: best.grid,
                count: best.count,
            };
            best.speed = g.often(n, 4.0);
        }
        best
    }

    fn steps(&self, feet: Stance, rng: &mut Rng) -> Pattern {
        match group(self.what.lesson) {
            Some(n) => {
                let at = starts(4.0, self.grid, n, self.count).map_or(Vec::new(), |s| s.0);
                Pattern::groups(&at, n, self.grid, feet, rng)
            }
            None => Pattern::drill(self.what.lesson, 0.0, 4.0, self.grid, 0.5, feet, rng),
        }
    }
}

impl Plan for Assess {
    fn next(&mut self, log: &Log) -> Phrase {
        // Hammering the arrows answers nothing: the same question again.
        let mashed = !self.skipped && log.last().is_some_and(Outcome::mashing);
        self.skipped = false;
        if mashed {
            self.at = match self.at {
                At::Mix(n) => At::Mix(n.saturating_sub(1)),
                At::Check(n) => At::Check(n.saturating_sub(1)),
                at => at,
            };
        }
        let mut p = self.go(log);
        if mashed {
            p.say.insert(0, "mash".into());
        }
        p
    }

    fn skip(&mut self) {
        self.skipped = true;
        self.at = match self.at {
            At::Welcome | At::Warm => At::Find,
            At::Find => At::Turns,
            At::Turns => {
                // This one; the rest still comes.
                self.left_out.extend(self.last);
                At::Turns
            }
            At::Mix(_) => At::Check(0),
            At::Check(_) => At::Done,
            at => at,
        };
    }

    fn progress(&self) -> f32 {
        match self.at {
            At::Welcome => 0.0,
            At::Warm => 0.02,
            At::Find => 0.05,
            At::Turns => 0.15 + 0.45 * (self.turned / TURNS).min(1.0) as f32,
            At::Mix(n) => 0.62 + 0.25 * n as f32 / MIXES as f32,
            At::Check(n) => 0.88 + 0.1 * n as f32 / CHECKS as f32,
            At::Done | At::End => 1.0,
        }
    }
}

impl Assess {
    fn go(&mut self, log: &Log) -> Phrase {
        let r = read(&self.start, log);
        if self.at == At::Welcome {
            self.at = At::Warm;
            return Phrase::new(PhraseKind::Talk, 4, self.bpm, Section::Calm)
                .say("assess.welcome")
                .words(
                    "ASSESSMENT",
                    "It homes in on your limits. Missing some is the point.",
                );
        }
        if self.at == At::Warm {
            self.at = At::Find;
            let feet = (self.bpm, log.feet);
            let p = drill(
                PhraseKind::Drill,
                Lesson::Timing,
                2.0,
                4,
                0.0,
                feet,
                &mut self.rng,
            );
            self.bpm = p.bpm;
            return p
                .say("assess.next.timing")
                .words("TIMING", "Right on the beat");
        }
        if self.at == At::Find {
            let looks = alone(log, STREAMS).count();
            let unsure = r.limits[&STREAMS].sd() > SURE * 1.15;
            if looks < FIND.0 || (looks < FIND.1 && unsure) {
                return self.ask(STREAMS, &r, log);
            }
            self.at = At::Turns;
        }
        if self.at == At::Turns {
            if let Some(m) = self.next_turn(&r, log) {
                let p = self.ask(m, &r, log);
                self.turned += p.beats() * 60.0 / p.bpm;
                return p;
            }
            self.at = At::Mix(0);
            return self.rest("Next: all of it together");
        }
        if let At::Mix(n) = self.at {
            if n < MIXES {
                self.at = At::Mix(n + 1);
                return self.mix(n, &r, log);
            }
            self.at = At::Check(0);
            return self.rest("One last look");
        }
        if let At::Check(n) = self.at {
            if n < CHECKS {
                self.at = At::Check(n + 1);
                return self.ask(STREAMS, &r, log);
            }
            self.at = At::Done;
        }
        if self.at == At::Done {
            self.at = At::End;
            return Phrase::new(PhraseKind::Talk, 4, self.bpm, Section::Outro)
                .say("assess.done")
                .words("THAT'S IT", "Working out where you are");
        }
        Phrase::new(PhraseKind::End, 4, self.bpm, Section::Outro)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Someone whose limits are what they are, and who gets tired, stumbles
    /// and has more trouble in a mix, as people do.
    #[derive(Clone)]
    struct Player {
        limits: BTreeMap<Measure, f64>,
        mix: f64,
        /// The same thing is harder or easier for them in a mix.
        own: BTreeMap<Measure, f64>,
        tired: f64,
        stumbles: f64,
        rng: Rng,
    }

    impl Player {
        fn new(streams: f64, seed: u64) -> Player {
            let mut rng = Rng::new(seed * 7919 + 13);
            // Roughly normal, one doubling wide.
            let mut n = move || (0..6).map(|_| rng.unit() - 0.5).sum::<f64>() * 1.41;
            let limits = ASKED
                .into_iter()
                .map(|m| {
                    let own = if m == STREAMS { 0.0 } else { 0.25 * n() };
                    (m, streams * m.usual_share() * own.exp2())
                })
                .collect();
            Player {
                limits,
                mix: 0.88 * (0.12 * n()).exp2(),
                own: ASKED.map(|m| (m, (0.08 * n()).exp2())).into(),
                tired: 0.0,
                stumbles: 0.0,
                rng: Rng::new(seed),
            }
        }

        /// Plays what `p` asks for after `steps` steps.
        fn play(&mut self, p: &Phrase, steps: f64) -> Outcome {
            let mut o = p.outcome();
            let mut trips = if self.rng.chance(self.stumbles) { 6 } else { 0 };
            let from = self.rng.below(p.steps.steps.len().max(1));
            for (i, s) in p.steps.steps.iter().enumerate() {
                let mut lost = 0.015;
                if let Some(part) = p.parts.iter().find(|x| (x.from..x.to).contains(&s.beat)) {
                    let l = part.what.lesson;
                    let able = (-self.tired * steps / TIRING).exp2()
                        * if p.parts.len() > 1 {
                            self.mix * self.own[&part.what]
                        } else {
                            1.0
                        };
                    let mut kept = 1.0;
                    if let Some(n) = group(l) {
                        // Both sides of a group can go wrong, by the steps
                        // as they really are.
                        let of: Vec<f64> = (p.steps.steps.iter().map(|s| s.beat))
                            .filter(|b| (part.from..part.to).contains(b))
                            .collect();
                        let near = of.windows(2).map(|w| w[1] - w[0]).fold(9.0, f64::min);
                        let speed = p.bpm / 60.0 / near;
                        let flow = of.len() as f64 * p.bpm / 60.0 / (part.to - part.from);
                        assert_eq!(of.len() % n, 0);
                        if s.quick {
                            kept *= 1.0 - lost_at(speed, self.limits[&close(l)] * able);
                        }
                        if let Some(limit) = self.limits.get(&often(l)) {
                            kept *= 1.0 - lost_at(flow, limit * able);
                        }
                    } else {
                        kept = 1.0 - lost_at(part.speed, self.limits[&part.what] * able);
                    }
                    lost = 1.0 - kept;
                }
                let mut bad = self.rng.chance(lost);
                if trips > 0 && i >= from {
                    trips -= 1;
                    bad = true;
                }
                o.due += 1;
                o.presses += 1;
                o.lost += u32::from(bad);
                if !bad {
                    o.offsets.push(10.0);
                }
                if s.quick {
                    o.quick_row(s.beat, bad);
                }
            }
            o
        }
    }

    /// The last seconds of a phrase aren't judged when the next is chosen.
    fn run(start: &Know, player: &mut Player, seed: u64) -> (Know, Vec<Phrase>, Log, f64) {
        let mut plan = Assess::new(start.clone(), seed);
        let mut log = Log::default();
        let mut phrases: Vec<Phrase> = Vec::new();
        let mut full: Option<Outcome> = None;
        let mut steps = 0.0;
        loop {
            let p = plan.next(&log);
            if let Some(o) = full.take() {
                steps += f64::from(o.due);
                *log.phrases.last_mut().unwrap() = o;
            }
            let beat = 60.0 / p.bpm;
            let mut same = p.steps.clone();
            let (feet, changed) = dance(&mut same, log.feet, beat);
            assert_eq!(changed, 0, "{}", p.title);
            log.feet = feet.after(p.beats() * beat);
            let o = player.play(&p, steps);
            // Judged so far: about what came before the last 3.5 s.
            let share = (1.0 - 3.5 / (p.beats() * beat)).max(0.0);
            let mut mid = o.clone();
            let part = |n: u32| (f64::from(n) * share).round() as u32;
            for x in &mut mid.parts {
                let seen = ((p.beats() * share - x.from) / (x.to - x.from)).clamp(0.0, 1.0);
                x.due = (f64::from(x.due) * seen).round() as u32;
                x.lost = (f64::from(x.lost) * seen).round() as u32;
            }
            (mid.due, mid.lost) = (part(o.due), part(o.lost));
            log.phrases.push(mid);
            full = Some(o);
            let end = p.kind == PhraseKind::End;
            phrases.push(p);
            assert!(phrases.len() < 60);
            if end {
                break;
            }
        }
        let time = phrases.iter().map(|p| p.beats() * 60.0 / p.bpm).sum();
        (plan.know(&log), phrases, log, time)
    }

    #[test]
    fn finds_every_limit_in_a_few_minutes() {
        for (tired, stumbles) in [(0.0, 0.0), (0.15, 0.1)] {
            for streams in [1.8, 3.0, 5.0, 9.5] {
                let mut off: BTreeMap<String, Vec<f64>> = BTreeMap::new();
                for seed in 1..=20 {
                    let mut who = Player::new(streams, seed);
                    who.tired = tired;
                    who.stumbles = stumbles;
                    let (k, _, _, secs) = run(&Know::default(), &mut who, seed);
                    assert!((120.0..360.0).contains(&secs), "{streams}: {secs:.0} s");
                    for m in ASKED {
                        let of = if m.often { &k.often } else { &k.limits };
                        if let Some((v, _)) = of.get(&m.lesson) {
                            off.entry(format!("{:?} {}", m.lesson, m.often))
                                .or_default()
                                .push((v / who.limits[&m]).log2());
                        }
                    }
                    let mix = k.mix.expect("a mix was played");
                    off.entry("mix".into())
                        .or_default()
                        .push((mix / who.mix).log2());
                }
                for (what, v) in off {
                    // Too few reached it to say.
                    if v.len() < 10 {
                        continue;
                    }
                    let rms = (v.iter().map(|x| x * x).sum::<f64>() / v.len() as f64).sqrt();
                    // A quarter of a doubling is a level or so.
                    let most = if what == "Streams false" { 0.2 } else { 0.33 };
                    assert!(rms < most, "{what} at {streams}, tired {tired}: {rms:.2}");
                }
            }
        }
    }

    #[test]
    fn someone_known_starts_near_their_limits() {
        let mut who = Player::new(7.5, 3);
        let (known, first, _, _) = run(&Know::default(), &mut who.clone(), 3);
        let (_, again, _, _) = run(&known, &mut who, 4);
        let finds = |p: &[Phrase]| {
            let of = p.iter().skip_while(|p| p.title != "STREAMS");
            of.take_while(|p| p.title == "STREAMS").count()
        };
        assert!(finds(&again) <= finds(&first));
        let from = again.iter().find(|p| p.title == "STREAMS").unwrap().speed;
        assert!(from > 5.0, "{from}");
    }

    #[test]
    fn hammering_repeats_the_question() {
        let mut plan = Assess::new(Know::default(), 1);
        let mut log = Log::default();
        let mut titles = Vec::new();
        for _ in 0..12 {
            let p = plan.next(&log);
            titles.push(p.title.clone());
            let mut o = p.outcome();
            for s in &p.steps.steps {
                o.arrow_due[0] += 1;
                o.due += 1;
                o.presses += 4;
                o.tries += 4;
                o.stray += 2;
                if s.quick {
                    o.quick_row(s.beat, false);
                }
            }
            log.phrases.push(o);
        }
        assert!(plan.know(&log).limits.is_empty(), "{titles:?}");
    }
}
