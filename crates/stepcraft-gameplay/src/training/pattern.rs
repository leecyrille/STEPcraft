//! Steps for training, each with the foot it is for, so the pair of feet on
//! screen can show how it is done. Arrows are numbered left 0, down 1, up 2,
//! right 3; times are beats from the start of the phrase.

use super::{Lesson, Rng};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Foot {
    Left,
    Right,
}

impl Foot {
    pub fn other(self) -> Foot {
        match self {
            Foot::Left => Foot::Right,
            Foot::Right => Foot::Left,
        }
    }
    pub fn index(self) -> usize {
        match self {
            Foot::Left => 0,
            Foot::Right => 1,
        }
    }
}

/// One row: up to two arrows, each with its foot.
#[derive(Debug, Clone, PartialEq)]
pub struct Step {
    pub beat: f64,
    pub arrows: Vec<(u8, Foot)>,
    /// How long it is held, in beats (0: a tap).
    pub hold: f64,
    /// It comes quickly after the one before: it says something about speed.
    pub quick: bool,
}

/// The steps of a phrase, in time order.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Pattern {
    pub steps: Vec<Step>,
    /// Bombs: beat and arrow.
    pub bombs: Vec<(f64, u8)>,
}

/// Steps per beat used, slowest first.
pub const GRIDS: [f64; 5] = [0.5, 1.0, 2.0, 3.0, 4.0];
/// Tempos the drills use.
pub const TEMPO: (f64, f64) = (88.0, 176.0);

/// The tempo and steps per beat for `speed` steps a second, near tempo
/// `now`. Triplets only when `triplets`.
pub fn tempo_for(speed: f64, now: f64, triplets: bool) -> (f64, f64) {
    let cost = |bpm: f64| (bpm / now).log2().abs();
    GRIDS
        .into_iter()
        .filter(|g| triplets || *g != 3.0)
        .map(|g| (speed * 60.0 / g, g))
        .map(|(bpm, g)| (bpm, bpm.clamp(TEMPO.0, TEMPO.1), g))
        .min_by(|a, b| {
            // Out of reach costs far more than a jump in tempo.
            let c = |x: &(f64, f64, f64)| 8.0 * (x.0 / x.1).log2().abs() + cost(x.1);
            c(a).total_cmp(&c(b))
        })
        .map_or((now, 1.0), |(_, bpm, g)| (bpm, g))
}

/// Walks a pair of feet over the pad, one after the other, never crossing.
struct Walk {
    /// Where each foot is.
    at: [u8; 2],
    next: Foot,
}

impl Walk {
    fn new(rng: &mut Rng) -> Self {
        Walk {
            at: [0, 3],
            next: if rng.chance(0.5) {
                Foot::Left
            } else {
                Foot::Right
            },
        }
    }

    /// Where `foot` may go: on its own side or the middle, not onto the
    /// other foot.
    fn choices(&self, foot: Foot) -> impl Iterator<Item = u8> {
        let own = [[0, 1, 2], [3, 1, 2]][foot.index()];
        let other = self.at[foot.other().index()];
        own.into_iter().filter(move |c| *c != other)
    }

    /// The next step: `new` arrows are likelier than the one the foot is on,
    /// and from down straight to up (or back) with one foot is a long way.
    fn step(&mut self, rng: &mut Rng, easy: bool) -> (u8, Foot) {
        let foot = self.next;
        let here = self.at[foot.index()];
        let weigh = |c: u8| match (here, c) {
            (a, b) if a == b => 0.25,
            (1, 2) | (2, 1) => {
                if easy {
                    0.0
                } else {
                    0.25
                }
            }
            _ => 1.0,
        };
        let options: Vec<(u8, f64)> = self.choices(foot).map(|c| (c, weigh(c))).collect();
        let total: f64 = options.iter().map(|o| o.1).sum();
        let mut pick = rng.unit() * total;
        let mut to = options[0].0;
        for (c, w) in &options {
            if *w > 0.0 {
                to = *c;
            }
            pick -= w;
            if pick < 0.0 {
                break;
            }
        }
        self.at[foot.index()] = to;
        self.next = foot.other();
        (to, foot)
    }

    fn put(&mut self, foot: Foot, arrow: u8) {
        self.at[foot.index()] = arrow;
        self.next = foot.other();
    }
}

fn tap(beat: f64, arrow: (u8, Foot), quick: bool) -> Step {
    Step {
        beat,
        arrows: vec![arrow],
        hold: 0.0,
        quick,
    }
}

/// The pairs of arrows a jump uses, the left foot's first.
const JUMPS: [(u8, u8); 5] = [(0, 3), (0, 2), (0, 1), (1, 3), (2, 3)];

impl Pattern {
    /// Gives every step a new arrow, one foot after the other (after steps
    /// were taken out). For patterns of single steps.
    pub fn walk_again(&mut self, rng: &mut Rng) {
        let mut w = Walk::new(rng);
        for s in &mut self.steps {
            s.arrows = vec![w.step(rng, true)];
        }
        let mut last = f64::NEG_INFINITY;
        for s in &mut self.steps {
            s.quick = s.beat - last < 0.75;
            last = s.beat;
        }
    }

    /// No steps in the last beat (the music holds its breath there before
    /// the drop).
    pub fn breathe(&mut self, beats: f64) {
        self.steps.retain(|s| s.beat < beats - 1.01);
        self.bombs.retain(|b| b.0 < beats - 1.01);
        for s in &mut self.steps {
            s.hold = s.hold.min(beats - 1.0 - s.beat).max(0.0);
        }
    }

    /// `beats` beats for `lesson` with `grid` steps a beat, from beat
    /// `from`. `busy` (0-1) mixes in more of what makes it hard.
    pub fn drill(
        lesson: Lesson,
        from: f64,
        beats: f64,
        grid: f64,
        busy: f64,
        rng: &mut Rng,
    ) -> Pattern {
        let gap = 1.0 / grid;
        let slots = (beats * grid).round() as usize;
        let at = |i: usize| from + i as f64 * gap;
        let mut w = Walk::new(rng);
        let easy = busy < 0.5;
        let mut p = Pattern::default();
        // Groups of `n` quick steps, then a rest up to a whole beat.
        let groups = |p: &mut Pattern, w: &mut Walk, rng: &mut Rng, n: usize| {
            let every = ((n as f64 * gap + 0.75).ceil() * grid) as usize;
            for start in (0..slots).step_by(every.max(1)) {
                if start + n > slots {
                    break;
                }
                for k in 0..n {
                    let s = w.step(rng, true);
                    p.steps.push(tap(at(start + k), s, k > 0));
                }
            }
        };
        match lesson {
            Lesson::Timing | Lesson::Streams | Lesson::Stamina => {
                for i in 0..slots {
                    let s = w.step(rng, easy);
                    p.steps.push(tap(at(i), s, true));
                }
            }
            Lesson::Doubles => groups(&mut p, &mut w, rng, 2),
            Lesson::Triples => groups(&mut p, &mut w, rng, 3),
            Lesson::Bursts => groups(&mut p, &mut w, rng, if busy > 0.6 { 7 } else { 5 }),
            Lesson::Repeats => {
                let n = if busy > 0.6 { 4 } else { 2 };
                let mut i = 0;
                while i < slots {
                    let (c, f) = w.step(rng, true);
                    for k in 0..n.min(slots - i) {
                        p.steps.push(tap(at(i + k), (c, f), k > 0));
                    }
                    i += n;
                }
            }
            Lesson::Jumps => {
                let mut last = 0;
                for i in 0..slots {
                    // Single steps between the jumps once it gets busy.
                    if busy > 0.6 && i % 4 == 2 {
                        let s = w.step(rng, true);
                        p.steps.push(tap(at(i), s, true));
                        continue;
                    }
                    let mut k = if easy && i % 2 == 0 {
                        0
                    } else {
                        rng.below(JUMPS.len())
                    };
                    if k == last && !easy {
                        k = (k + 1) % JUMPS.len();
                    }
                    last = k;
                    let (l, r) = JUMPS[k];
                    w.at = [l, r];
                    p.steps.push(Step {
                        beat: at(i),
                        arrows: vec![(l, Foot::Left), (r, Foot::Right)],
                        hold: 0.0,
                        quick: true,
                    });
                }
            }
            Lesson::Crossovers => {
                // One foot leads across: left, down, right (left foot, in
                // front), up; or its mirror image.
                let bar = ((4.0 * grid) as usize).max(4);
                let mut mirrored = rng.chance(0.5);
                let mut i = 0;
                while i < slots {
                    let lead = if mirrored { Foot::Right } else { Foot::Left };
                    let side = |c: u8| if mirrored { 3 - c } else { c };
                    let (mid, back) = if rng.chance(0.5) { (1, 2) } else { (2, 1) };
                    w.next = lead;
                    // Coming from the other lead leaves a foot where this
                    // one starts only if both sides match: start clean.
                    let across = [side(0), mid, side(3), back];
                    let plain = [side(0), mid, side(0), back];
                    let mut k = 0;
                    while k < bar && i < slots {
                        let four = if busy > 0.6 || k < 4 { across } else { plain };
                        let c = four[k % 4];
                        let f = if k % 2 == 0 { lead } else { lead.other() };
                        w.put(f, c);
                        p.steps.push(tap(at(i), (c, f), true));
                        i += 1;
                        k += 1;
                    }
                    if busy > 0.4 && rng.chance(0.5) && i < slots {
                        // Swap the lead: the last foot down is the other
                        // one, on down or up, so a step of the lead home
                        // and one across the pad turn it round.
                        let c = side(0);
                        w.put(lead, c);
                        p.steps.push(tap(at(i), (c, lead), true));
                        i += 1;
                        mirrored = !mirrored;
                    }
                }
            }
            Lesson::Holds => {
                // One foot stays down for two beats, the other keeps going.
                let mut b = 0.0;
                while b + 4.0 <= beats + 1e-6 {
                    let (c, f) = w.step(rng, true);
                    p.steps.push(Step {
                        beat: from + b,
                        arrows: vec![(c, f)],
                        hold: 2.0,
                        quick: false,
                    });
                    let free = f.other();
                    let n = (2.0 * grid) as usize;
                    let first = if easy { n } else { 1 };
                    for k in first..=n {
                        let to: Vec<u8> = w.choices(free).collect();
                        let to = to[rng.below(to.len())];
                        w.at[free.index()] = to;
                        p.steps
                            .push(tap(from + b + k as f64 * gap, (to, free), k > 1));
                    }
                    w.next = f;
                    if !easy {
                        let s = w.step(rng, true);
                        p.steps.push(tap(from + b + 3.0, s, false));
                    }
                    b += 4.0;
                }
            }
            Lesson::Offbeat => {
                // Rhythms of a bar in half beats, more between the beats as
                // it gets busy.
                const RHYTHMS: [[u8; 8]; 5] = [
                    [1, 0, 1, 0, 1, 1, 1, 0],
                    [1, 0, 0, 1, 0, 0, 1, 0],
                    [1, 0, 1, 1, 0, 1, 1, 0],
                    [0, 1, 0, 1, 0, 1, 1, 0],
                    [1, 1, 0, 1, 1, 0, 1, 1],
                ];
                let top = 2.0 + busy.clamp(0.0, 1.0) * 3.0;
                let mut b = 0.0;
                while b + 4.0 <= beats + 1e-6 {
                    let r = RHYTHMS[rng.below(top as usize)];
                    for (k, on) in r.into_iter().enumerate() {
                        if on == 1 {
                            let s = w.step(rng, true);
                            p.steps.push(tap(from + b + k as f64 * 0.5, s, k % 2 == 1));
                        }
                    }
                    b += 4.0;
                }
            }
            Lesson::Bombs => {
                // The arrow a foot is on blows up just as the other foot
                // lands: it has to be in the air by then.
                for i in 0..slots {
                    let before = w.at;
                    let (c, f) = w.step(rng, true);
                    p.steps.push(tap(at(i), (c, f), true));
                    let other = before[f.other().index()];
                    let often = if easy { 4 } else { 2 };
                    if i > 0 && i % often == often - 1 && other != c && i + 1 < slots {
                        p.bombs.push((at(i) + gap * 0.5, other));
                        // It lands somewhere else next.
                        let safe: Vec<u8> = w.choices(w.next).filter(|k| *k != other).collect();
                        w.at[w.next.index()] = safe[rng.below(safe.len())];
                    }
                }
            }
        }
        // Nothing on or past the end: the next phrase starts there.
        p.steps.retain(|s| s.beat < from + beats - 1e-6);
        p.bombs.retain(|b| b.0 < from + beats - 1e-6);
        p
    }

    /// Steps on the notes the music plays (the final songs): the strongest
    /// notes that keep at least `min_gap` beats apart, the melody's rise and
    /// fall pointing the way, long notes held, accents as jumps.
    pub fn from_hints(
        hints: &[Hint],
        min_gap: f64,
        holds: bool,
        jumps: bool,
        rng: &mut Rng,
    ) -> Pattern {
        // Strongest first; equal ones in time order.
        let mut order: Vec<&Hint> = hints.iter().collect();
        order.sort_by(|a, b| {
            b.weight()
                .total_cmp(&a.weight())
                .then(a.beat.total_cmp(&b.beat))
        });
        let mut picked: Vec<&Hint> = Vec::new();
        for h in order {
            if picked
                .iter()
                .all(|p| (p.beat - h.beat).abs() >= min_gap - 1e-6)
            {
                picked.push(h);
            }
        }
        picked.sort_by(|a, b| a.beat.total_cmp(&b.beat));
        let mut w = Walk::new(rng);
        let mut p = Pattern::default();
        let mut busy_until = f64::NEG_INFINITY;
        let mut last: Option<(&Hint, u8)> = None;
        for (i, h) in picked.iter().enumerate() {
            let after = picked.get(i + 1).map_or(f64::INFINITY, |n| n.beat - h.beat);
            let before = last.map_or(f64::INFINITY, |(l, _)| h.beat - l.beat);
            if jumps
                && h.strength > 0.9
                && h.beat.rem_euclid(4.0) < 1e-6
                && after.min(before) >= 1.0 - 1e-6
                && h.beat >= busy_until
            {
                let (l, r) = JUMPS[rng.below(JUMPS.len())];
                w.at = [l, r];
                p.steps.push(Step {
                    beat: h.beat,
                    arrows: vec![(l, Foot::Left), (r, Foot::Right)],
                    hold: 0.0,
                    quick: before < 1.0,
                });
                last = Some((h, r));
                continue;
            }
            let foot = w.next;
            // Up the scale goes right and up, down it left and down.
            let up = last.map_or(0, |(l, _)| (h.pitch - l.pitch).signum());
            let line = [0u8, 1, 2, 3];
            let here = last.map_or(1, |(_, c)| c) as i32;
            let want = (here + i32::from(up)).clamp(0, 3);
            let mut options: Vec<u8> = w.choices(foot).collect();
            options.sort_by_key(|c| {
                let away = (i32::from(line[usize::from(*c)]) - want).abs() * 2;
                let same = i32::from(*c == w.at[foot.index()]) * 2;
                away + same + rng.below(2) as i32
            });
            let c = options[0];
            w.put(foot, c);
            let hold = if holds && h.length >= 1.5 && h.beat >= busy_until && after >= 1.0 {
                (h.length.min(4.0)).min(after - 0.5)
            } else {
                0.0
            };
            if hold > 0.0 {
                busy_until = h.beat + hold;
            }
            p.steps.push(Step {
                beat: h.beat,
                arrows: vec![(c, foot)],
                hold: if hold >= 1.0 { hold } else { 0.0 },
                quick: before < 1.0,
            });
            last = Some((h, c));
        }
        p
    }

    /// The same steps `beats` later.
    pub fn moved(&self, beats: f64) -> Pattern {
        let mut p = self.clone();
        p.steps.iter_mut().for_each(|s| s.beat += beats);
        p.bombs.iter_mut().for_each(|b| b.0 += beats);
        p
    }

    /// These steps and then those of `other`.
    pub fn and(mut self, other: Pattern) -> Pattern {
        self.steps.extend(other.steps);
        self.bombs.extend(other.bombs);
        self.steps.sort_by(|a, b| a.beat.total_cmp(&b.beat));
        self.bombs.sort_by(|a, b| a.0.total_cmp(&b.0));
        self
    }
}

/// A note the music plays, as a place for a step.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Hint {
    pub beat: f64,
    /// 0-1.
    pub strength: f64,
    /// The melody (else drums and bass).
    pub melody: bool,
    pub pitch: i8,
    /// In beats.
    pub length: f64,
}

impl Hint {
    /// How much it asks for a step: on the beat beats between beats, the
    /// melody beats the rest.
    fn weight(&self) -> f64 {
        let on = |every: f64| (self.beat / every - (self.beat / every).round()).abs() < 1e-3;
        let grid = if on(1.0) {
            0.5
        } else if on(0.5) {
            0.2
        } else {
            0.0
        };
        self.strength + grid + if self.melody { 0.3 } else { 0.0 }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn feet_alternate(p: &Pattern) -> bool {
        p.steps
            .windows(2)
            .filter(|w| w[0].arrows.len() == 1 && w[1].arrows.len() == 1)
            .all(|w| w[0].arrows[0].1 != w[1].arrows[0].1)
    }

    #[test]
    fn every_drill_is_sound() {
        for lesson in Lesson::ALL {
            for busy in [0.0, 0.5, 1.0] {
                for grid in [1.0, 2.0, 3.0, 4.0] {
                    for seed in 1..40 {
                        let mut rng = Rng::new(seed);
                        let p = Pattern::drill(lesson, 4.0, 16.0, grid, busy, &mut rng);
                        let tag = format!("{lesson:?} {busy} {grid} {seed}");
                        assert!(p.steps.len() >= 4, "{tag}");
                        for s in &p.steps {
                            assert!((4.0..20.0).contains(&s.beat), "{tag}");
                            assert!((1..=2).contains(&s.arrows.len()));
                            assert!(s.arrows.iter().all(|a| a.0 < 4));
                        }
                        for w in p.steps.windows(2) {
                            assert!(w[1].beat > w[0].beat + 0.2, "{tag}: {w:?}");
                        }
                        // A bomb never sits on an arrow due at that moment.
                        for b in &p.bombs {
                            assert!(!p.steps.iter().any(|s| (s.beat - b.0).abs() < 0.1
                                && s.arrows.iter().any(|a| a.0 == b.1)));
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn streams_walk_one_foot_then_the_other_without_crossing() {
        for seed in 1..60 {
            let mut rng = Rng::new(seed);
            let p = Pattern::drill(Lesson::Streams, 0.0, 16.0, 4.0, 1.0, &mut rng);
            assert_eq!(p.steps.len(), 64);
            assert!(feet_alternate(&p));
            let mut at = [0u8, 3];
            for s in &p.steps {
                let (c, f) = s.arrows[0];
                assert_ne!(c, at[f.other().index()], "both feet on one arrow");
                assert_ne!((c, f), (3, Foot::Left));
                assert_ne!((c, f), (0, Foot::Right));
                at[f.index()] = c;
            }
        }
    }

    #[test]
    fn crossovers_cross() {
        let mut rng = Rng::new(3);
        for busy in [0.0, 1.0] {
            let p = Pattern::drill(Lesson::Crossovers, 0.0, 16.0, 2.0, busy, &mut rng);
            assert!(p
                .steps
                .iter()
                .any(|s| matches!(s.arrows[0], (3, Foot::Left) | (0, Foot::Right))));
        }
    }

    #[test]
    fn tempo_follows_speed_and_stays_near() {
        let (bpm, g) = tempo_for(2.0, 120.0, false);
        assert_eq!((bpm, g), (120.0, 1.0));
        let (bpm, g) = tempo_for(8.0, 120.0, false);
        assert!((bpm * g / 60.0 - 8.0).abs() < 1e-9 && g == 4.0);
        for k in 0..60 {
            let speed = 1.5 * 1.04f64.powi(k);
            let (bpm, g) = tempo_for(speed, 130.0, false);
            assert!(
                (bpm * g / 60.0 / speed - 1.0).abs() < 0.02 || speed > 11.7,
                "{speed}"
            );
            assert!((TEMPO.0..=TEMPO.1).contains(&bpm));
        }
    }

    #[test]
    fn songs_follow_the_music() {
        let hints: Vec<Hint> = (0..64)
            .map(|i| Hint {
                beat: i as f64 * 0.25,
                strength: if i % 16 == 0 { 1.0 } else { 0.5 },
                melody: i % 4 == 0,
                pitch: (i % 7) as i8,
                length: if i % 16 == 8 { 2.0 } else { 0.25 },
            })
            .collect();
        let mut rng = Rng::new(5);
        let p = Pattern::from_hints(&hints, 1.0, true, true, &mut rng);
        assert_eq!(p.steps.len(), 16);
        assert!(p.steps.iter().all(|s| s.beat.fract() == 0.0));
        assert!(p.steps.iter().any(|s| s.arrows.len() == 2));
        assert!(p.steps.windows(2).all(|w| w[1].beat - w[0].beat >= 1.0));
        let none = Pattern::from_hints(&[], 1.0, true, true, &mut rng);
        assert!(none.steps.is_empty());
    }
}
