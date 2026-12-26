//! Which foot goes where: finds the best way for a pair of feet through any
//! row of arrows, within what a body can do. Every phrase of training goes
//! through [`dance`], so a new lesson only has to say which arrows it wants.
//!
//! The limits, from how step authors and players describe good footwork:
//! - Each step starts from where both feet already are; a foot stays where
//!   it landed until it is needed.
//! - Feet take turns. The same foot moves twice in a row only with
//!   [`MOVE_TWICE`] seconds to do it (repeats of one arrow are fine).
//! - Two feet never share an arrow, and a foot on a hold stays there.
//! - The hips turn at most a quarter turn a step and never as far as facing
//!   away from the screen. So a crossover is entered over the front or back
//!   arrow and comes back out the way it went in; it never becomes a spin.
//! - Both feet land uncrossed in a jump.

use super::pattern::{Foot, Pattern};

/// The least time (s) for one foot to do two arrows in a row: a beat at the
/// fastest tempo training uses.
pub const MOVE_TWICE: f64 = 0.33;
/// The furthest the hips turn from the screen, and in one step (eighths of a
/// turn).
const TURN_MOST: i8 = 3;
const TURN_STEP: i8 = 2;

/// Where both feet are.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Stance {
    /// The arrow under the left and the right foot.
    pub at: [u8; 2],
    /// The foot that stepped last (none: both, or nobody has yet).
    pub last: Option<Foot>,
    /// When (s, from the start of the phrase; before it: negative).
    pub time: f64,
}

impl Default for Stance {
    fn default() -> Self {
        Stance {
            at: [0, 3],
            last: None,
            time: f64::NEG_INFINITY,
        }
    }
}

/// Where the hips point with the feet on these arrows, in eighths of a turn
/// clockwise from the screen (4: facing away).
pub fn turn(at: [u8; 2]) -> i8 {
    const AT: [(i8, i8); 4] = [(-1, 0), (0, -1), (0, 1), (1, 0)];
    let [l, r] = at.map(|a| AT[usize::from(a % 4)]);
    match ((r.0 - l.0).signum(), (r.1 - l.1).signum()) {
        (1, 0) => 0,
        (1, -1) => 1,
        (0, -1) => 2,
        (-1, -1) => 3,
        (-1, 0) => 4,
        (-1, 1) => -3,
        (0, 1) => -2,
        (1, 1) => -1,
        // Both on one arrow.
        _ => 4,
    }
}

impl Stance {
    pub fn crossed(&self) -> bool {
        turn(self.at).abs() > 2
    }

    /// Whether the body gets from here to there in one step.
    fn turns_to(&self, to: [u8; 2]) -> bool {
        let (a, b) = (turn(self.at), turn(to));
        to[0] != to[1] && b.abs() <= TURN_MOST && (b - a).abs() <= TURN_STEP
    }

    /// Whether `foot` can step on `arrow` from here.
    pub fn reaches(&self, foot: Foot, arrow: u8) -> bool {
        let mut to = self.at;
        to[foot.index()] = arrow;
        self.turns_to(to)
    }

    /// Whether both feet can jump to these arrows, the left foot's first.
    pub fn jumps_to(&self, to: [u8; 2]) -> bool {
        turn(to).abs() <= 2 && self.turns_to(to)
    }

    pub fn put(&mut self, foot: Foot, arrow: u8) {
        self.at[foot.index()] = arrow;
        self.last = Some(foot);
    }

    pub fn jump(&mut self, to: [u8; 2]) {
        self.at = to;
        self.last = None;
    }

    /// The same stance, `seconds` later.
    pub fn after(mut self, seconds: f64) -> Self {
        self.time -= seconds;
        self
    }
}

/// How much effort a move is; the best way has the least in all.
fn effort(from: &Stance, to: &Stance, gap: f64) -> f64 {
    let hips = f64::from(turn(to.at).abs());
    let turned = f64::from((turn(to.at) - turn(from.at)).abs());
    let mut e = 0.15 * hips * hips + 0.2 * turned;
    for f in 0..2 {
        let (a, b) = (from.at[f], to.at[f]);
        if a != b {
            // Past the middle to the arrow opposite is the longest way.
            e += if a + b == 3 { 1.5 } else { 1.0 };
        }
    }
    if let (Some(a), Some(b)) = (from.last, to.last) {
        if a == b && from.at != to.at {
            e += 3.0 + MOVE_TWICE / gap.max(0.05);
        }
    }
    e
}

#[derive(Clone)]
struct Way {
    stance: Stance,
    /// Until when each foot is on a hold.
    held: [f64; 2],
    effort: f64,
    /// The way it came from, in the row before.
    from: usize,
}

/// Every stance that can do a row of `arrows` at `time`, from `w`.
fn moves(w: &Way, arrows: &[u8], time: f64) -> Vec<Stance> {
    const EPS: f64 = 1e-6;
    let free = |f: Foot| w.held[f.index()] <= time + EPS;
    let gap = time - w.stance.time;
    let mut out = Vec::new();
    match *arrows {
        [a] => {
            for f in [Foot::Left, Foot::Right] {
                let same = w.stance.at[f.index()] == a;
                let hurried = w.stance.last == Some(f) && !same && gap < MOVE_TWICE - EPS;
                if free(f) && !hurried && w.stance.reaches(f, a) {
                    let mut s = w.stance;
                    s.put(f, a);
                    out.push(s);
                }
            }
        }
        [a, b] if free(Foot::Left) && free(Foot::Right) => {
            for to in [[a, b], [b, a]] {
                if w.stance.jumps_to(to) {
                    let mut s = w.stance;
                    s.jump(to);
                    out.push(s);
                }
            }
        }
        _ => {}
    }
    out.iter_mut().for_each(|s| s.time = time);
    out
}

/// Finds the feet for `p`, from `start`, with `beat` seconds a beat. The feet
/// the pattern asks for are kept where they are possible. An arrow no foot
/// can get to is swapped for one that can be reached. Returns where the feet
/// end up and how many rows it had to change.
pub fn dance(p: &mut Pattern, start: Stance, beat: f64) -> (Stance, usize) {
    let mut ways: Vec<Vec<Way>> = vec![vec![Way {
        stance: start,
        held: [f64::NEG_INFINITY; 2],
        effort: 0.0,
        from: 0,
    }]];
    let asked: Vec<Vec<(u8, Foot)>> = p.steps.iter().map(|s| s.arrows.clone()).collect();
    let open = std::mem::take(&mut p.open);
    for s in &mut p.steps {
        let time = s.beat * beat;
        let before = &ways[ways.len() - 1];
        let go = |arrows: &[u8], wish: &[(u8, Foot)]| {
            let mut next: Vec<Way> = Vec::new();
            for (from, w) in before.iter().enumerate() {
                for stance in moves(w, arrows, time) {
                    let mut effort = w.effort + effort(&w.stance, &stance, time - w.stance.time);
                    let mut held = w.held.map(|h| if h > time { h } else { f64::NEG_INFINITY });
                    for f in [Foot::Left, Foot::Right] {
                        if stance.last.is_none_or(|l| l == f) {
                            let a = stance.at[f.index()];
                            // Another foot than asked for costs more than
                            // any one move.
                            if !open && !wish.contains(&(a, f)) {
                                effort += 12.0;
                            }
                            if s.hold > 0.0 {
                                held[f.index()] = time + s.hold * beat;
                            }
                        }
                    }
                    let way = Way {
                        stance,
                        held,
                        effort,
                        from,
                    };
                    match next
                        .iter_mut()
                        .find(|o| o.stance == way.stance && o.held == way.held)
                    {
                        Some(o) if o.effort <= way.effort => {}
                        Some(o) => *o = way,
                        None => next.push(way),
                    }
                }
            }
            next
        };
        let mut arrows: Vec<u8> = s.arrows.iter().map(|a| a.0).collect();
        let mut next = go(&arrows, &s.arrows);
        if next.is_empty() {
            // Nobody can do that: the easiest row there is instead.
            let singles = (0..4u8).map(|a| vec![a]);
            let pairs = [vec![0, 3], vec![0, 1], vec![0, 2], vec![1, 3], vec![2, 3]];
            let instead: Vec<Vec<u8>> = if arrows.len() == 2 {
                pairs.into_iter().chain(singles).collect()
            } else {
                singles.collect()
            };
            let best = instead
                .into_iter()
                .map(|a| (go(&a, &[]), a))
                .filter(|(w, a)| !w.is_empty() && a.len() == arrows.len().min(2))
                .min_by(|a, b| least(&a.0).1.total_cmp(&least(&b.0).1));
            if let Some((w, a)) = best {
                (next, arrows) = (w, a);
            }
        }
        if next.is_empty() {
            // Not even that (both feet are busy): leave the row out.
            arrows.clear();
            next = before
                .iter()
                .enumerate()
                .map(|(from, w)| Way { from, ..w.clone() })
                .collect();
        }
        s.arrows = arrows.into_iter().map(|a| (a, Foot::Left)).collect();
        ways.push(next);
    }
    // Back along the best way.
    let mut k = least(&ways[ways.len() - 1]).0;
    let end = ways[ways.len() - 1][k].stance;
    for (i, s) in p.steps.iter_mut().enumerate().rev() {
        let w = &ways[i + 1][k];
        for a in &mut s.arrows {
            if w.stance.at[1] == a.0 {
                a.1 = Foot::Right;
            }
        }
        s.arrows.sort_by_key(|a| a.1.index());
        k = w.from;
    }
    let sorted = |a: &[(u8, Foot)]| {
        let mut v: Vec<u8> = a.iter().map(|a| a.0).collect();
        v.sort_unstable();
        v
    };
    let changed = p
        .steps
        .iter()
        .zip(&asked)
        .filter(|(s, a)| sorted(&s.arrows) != sorted(a))
        .count();
    p.steps.retain(|s| !s.arrows.is_empty());
    (end, changed)
}

fn least(ways: &[Way]) -> (usize, f64) {
    ways.iter()
        .enumerate()
        .map(|(i, w)| (i, w.effort))
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .unwrap_or((0, 0.0))
}

/// What is wrong with the feet in `p`, if anything: the limits above, checked
/// one step after the other. For tests of new lessons.
pub fn fault(p: &Pattern, start: Stance, beat: f64) -> Option<String> {
    let mut now = start;
    let mut held = [f64::NEG_INFINITY; 2];
    for s in &p.steps {
        let time = s.beat * beat;
        let bad = |what: &str| {
            Some(format!(
                "{what} at beat {}: {now:?} to {:?}",
                s.beat, s.arrows
            ))
        };
        if s.arrows.iter().any(|a| held[a.1.index()] > time + 1e-6) {
            return bad("moves a foot that is holding");
        }
        let was = now;
        match *s.arrows.as_slice() {
            [(a, f)] => {
                if !now.reaches(f, a) {
                    return bad("the body doesn't turn that way");
                }
                let moved = now.at[f.index()] != a;
                if moved && now.last == Some(f) && time - was.time < MOVE_TWICE - 1e-6 {
                    return bad("one foot twice, too quickly");
                }
                now.put(f, a);
            }
            [(l, Foot::Left), (r, Foot::Right)] => {
                if !now.jumps_to([l, r]) {
                    return bad("no way to land that jump");
                }
                now.jump([l, r]);
            }
            _ => return bad("not a step"),
        }
        now.time = time;
        for a in &s.arrows {
            held[a.1.index()] = time + s.hold * beat;
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn feet(arrows: &[u8], gap: f64) -> (String, Pattern, usize) {
        let rows: Vec<(f64, &[u8])> = arrows
            .iter()
            .enumerate()
            .map(|(i, a)| (i as f64, std::slice::from_ref(a)))
            .collect();
        let mut p = Pattern::of(&rows);
        let (_, changed) = dance(&mut p, Stance::default(), gap);
        assert_eq!(fault(&p, Stance::default(), gap), None);
        let f = p
            .steps
            .iter()
            .map(|s| ["l", "r"][s.arrows[0].1.index()])
            .collect();
        (f, p, changed)
    }

    #[test]
    fn a_crossover_goes_in_and_out_the_same_way() {
        // Left, down, right, down, left: the left foot crosses and returns.
        assert_eq!(feet(&[0, 1, 3, 1, 0], 0.2).0, "lrlrl");
        assert_eq!(feet(&[3, 2, 0, 2, 3], 0.2).0, "rlrlr");
        // The other foot on the far side can't change from back to front:
        // the hips would have to go all the way round.
        let crossed = Stance {
            at: [3, 1],
            last: Some(Foot::Left),
            time: 0.0,
        };
        assert!(crossed.crossed());
        assert!(crossed.reaches(Foot::Right, 1));
        assert!(!crossed.reaches(Foot::Right, 2) && !crossed.reaches(Foot::Right, 0));
        // And there is no crossing straight from left to right.
        assert!(!Stance::default().reaches(Foot::Left, 3));
    }

    #[test]
    fn a_spin_is_not_danced_as_one() {
        // Left, down, right, up over and over with alternating feet goes
        // round and round.
        let spin = [0, 1, 3, 2, 0, 1, 3, 2, 0, 1, 3, 2];
        let (_, _, changed) = feet(&spin, 0.15);
        assert!(changed > 0);
        // With time to spare, one foot takes two steps instead.
        assert_eq!(feet(&spin, 0.6).2, 0);
    }

    #[test]
    fn feet_take_turns_and_holds_stay_down() {
        assert_eq!(feet(&[0, 1, 2, 3, 2, 1, 0, 3], 0.2).0, "lrlrlrlr");
        let mut p = Pattern::of(&[(0.0, &[0]), (1.0, &[3]), (2.0, &[2]), (3.0, &[1])]);
        p.steps[0].hold = 4.0;
        let (_, changed) = dance(&mut p, Stance::default(), 0.5);
        assert_eq!(changed, 0);
        assert!(p.steps[1..].iter().all(|s| s.arrows[0].1 == Foot::Right));
    }

    #[test]
    fn anything_at_all_ends_up_possible() {
        use crate::training::Rng;
        for seed in 1..400 {
            let mut rng = Rng::new(seed);
            let mut p = Pattern::default();
            for i in 0..40 {
                let a = rng.below(4) as u8;
                let mut row = vec![a];
                if rng.chance(0.2) {
                    row.push((a + 1 + rng.below(3) as u8) % 4);
                }
                p = p.and(Pattern::of(&[(f64::from(i), &row)]));
                if rng.chance(0.1) {
                    p.steps[i as usize].hold = rng.unit() * 4.0;
                }
            }
            let beat = [0.1, 0.3, 0.6][seed as usize % 3];
            dance(&mut p, Stance::default(), beat);
            assert!(p.steps.len() > 25, "{seed}: {}", p.steps.len());
            assert_eq!(fault(&p, Stance::default(), beat), None, "{seed}");
        }
    }
}
