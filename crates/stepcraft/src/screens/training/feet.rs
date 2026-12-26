//! The pair of feet on the pad: where each one is at any moment. They act
//! out what is taught: a foot stays on its arrow until it is needed again,
//! then goes straight to the next one, never back to the middle (except away
//! from a bomb). Which foot steps where is worked out before
//! (`stepcraft_gameplay::training::footwork`); here the way between two steps
//! is: the near edge of an arrow, round the other foot if it is in the way,
//! quicker for a short way, and the hips and both feet turning along.

use stepcraft_gameplay::training::Foot;

/// How long a foot is in the air (s) when there is time: to lift it, and for
/// each arrow's width it goes.
const LIFT: f64 = 0.2;
const TRAVEL: f64 = 0.2;
/// How close a foot passes by the other one.
const APART: f32 = 0.36;
/// How far a foot leans towards where it goes next.
const LEAN: f32 = 0.1;
/// How much of the hips' turn the feet make, and how far they point out.
const ALONG: f32 = 0.55;
const OUT: f32 = 0.16;

/// A step for the feet, in song seconds.
#[derive(Debug, Clone, PartialEq)]
pub struct Move {
    pub time: f64,
    /// Held until then.
    pub end: f64,
    pub arrows: Vec<(u8, Foot)>,
}

/// A foot comes down here and stays at least until `until`.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Plant {
    at: f64,
    until: f64,
    pos: [f32; 2],
    arrow: Option<u8>,
}

/// Where a foot is: across and forward (in arrows from the middle), height,
/// turn, and the arrow it stands on.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pose {
    pub pos: [f32; 2],
    pub height: f32,
    pub turn: f32,
    pub on: Option<u8>,
}

pub struct Feet {
    plants: [Vec<Plant>; 2],
    /// While they show how not to do it.
    wrong: Vec<(f64, f64)>,
}

fn side(foot: usize) -> f32 {
    if foot == 0 {
        -1.0
    } else {
        1.0
    }
}

/// Where a foot stands on an arrow: heel on the back one, toes on the front
/// one, so the other never has far to go.
fn spot(foot: usize, arrow: u8) -> [f32; 2] {
    match arrow {
        0 => [-0.92, 0.0],
        1 => [0.2 * side(foot), -0.8],
        2 => [0.2 * side(foot), 0.8],
        _ => [0.92, 0.0],
    }
}

/// `spot`, a little towards where the foot goes next.
fn lean(foot: usize, arrow: u8, next: Option<u8>) -> [f32; 2] {
    let a = spot(foot, arrow);
    let Some(next) = next.filter(|n| *n != arrow) else {
        return a;
    };
    let b = spot(foot, next);
    let far = apart(a, b).max(1e-3);
    [0, 1].map(|k| a[k] + (b[k] - a[k]) / far * LEAN)
}

fn apart(a: [f32; 2], b: [f32; 2]) -> f32 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

/// Where the hips point with the feet here, clockwise from the screen.
fn hips(left: [f32; 2], right: [f32; 2]) -> f32 {
    (left[1] - right[1]).atan2(right[0] - left[0])
}

impl Default for Feet {
    fn default() -> Self {
        let start = |foot: usize, arrow: u8| {
            vec![Plant {
                at: f64::NEG_INFINITY,
                until: f64::NEG_INFINITY,
                pos: spot(foot, arrow),
                arrow: Some(arrow),
            }]
        };
        Feet {
            plants: [start(0, 0), start(1, 3)],
            wrong: Vec::new(),
        }
    }
}

impl Feet {
    /// Adds steps after the ones there. Until `wrong_until` both feet go
    /// back to the middle after every step.
    pub fn add(&mut self, moves: &[Move], bombs: &[(f64, u8)], wrong_until: f64) {
        for (i, m) in moves.iter().enumerate() {
            for &(arrow, whose) in &m.arrows {
                let foot = whose.index();
                let next = moves[i + 1..]
                    .iter()
                    .flat_map(|n| &n.arrows)
                    .find(|a| a.1 == whose);
                self.plants[foot].push(Plant {
                    at: m.time,
                    until: m.end.max(m.time),
                    pos: lean(foot, arrow, next.map(|n| n.0)),
                    arrow: Some(arrow),
                });
                if m.time < wrong_until {
                    let back = m.time + 0.42;
                    self.plants[foot].push(Plant {
                        at: back,
                        until: back,
                        pos: self.middle(foot, m.time),
                        arrow: None,
                    });
                    if foot == 0 || self.wrong.is_empty() {
                        self.wrong.push((back - 0.1, back + 0.7));
                    }
                }
            }
        }
        for &(time, arrow) in bombs {
            for foot in 0..2 {
                let i = self.plants[foot].partition_point(|p| p.at < time);
                let Some(stands) = i.checked_sub(1).map(|k| self.plants[foot][k]) else {
                    continue;
                };
                if stands.arrow != Some(arrow) {
                    continue;
                }
                // Off it in time, and no sooner.
                let at = (time - 0.12).max(stands.until + 0.1);
                if self.plants[foot].get(i).is_some_and(|n| n.at < at + 0.15) {
                    continue;
                }
                let pos = self.middle(foot, time);
                self.plants[foot].insert(
                    i,
                    Plant {
                        at,
                        // Only for the blast: the next step may be close.
                        until: time,
                        pos,
                        arrow: None,
                    },
                );
            }
        }
    }

    /// Next to the middle of the pad, on the foot's own side of the body.
    fn middle(&self, foot: usize, t: f64) -> [f32; 2] {
        let turn = hips(self.planted(0, t).pos, self.planted(1, t).pos);
        let out = 0.24 * side(foot);
        [out * turn.cos(), -out * turn.sin()]
    }

    /// Where a foot came down last.
    fn planted(&self, foot: usize, t: f64) -> Plant {
        let plants = &self.plants[foot];
        plants[plants.partition_point(|p| p.at <= t).max(1) - 1]
    }

    pub fn pose(&self, foot: usize, t: f64) -> Pose {
        let (pos, height, on) = self.place(foot, t);
        let other = self.place(1 - foot, t).0;
        let turn = if foot == 0 {
            hips(pos, other)
        } else {
            hips(other, pos)
        };
        Pose {
            pos,
            height,
            turn: turn * ALONG + OUT * side(foot),
            on,
        }
    }

    /// Where a foot is, how high, and the arrow it stands on.
    fn place(&self, foot: usize, t: f64) -> ([f32; 2], f32, Option<u8>) {
        let plants = &self.plants[foot];
        let i = plants.partition_point(|p| p.at <= t).max(1);
        let here = plants[i - 1];
        let rest = (here.pos, 0.0, here.arrow);
        let Some(next) = plants.get(i) else {
            return rest;
        };
        let far = apart(here.pos, next.pos);
        let free = next.at - here.until.max(here.at);
        let wants = LIFT + TRAVEL * f64::from(far);
        let travel = wants.min(free * 0.8);
        let u = 1.0 - (next.at - t) / travel.max(1e-6);
        if u <= 0.0 {
            return rest;
        }
        // Across first, then straight down onto it.
        let k = smooth((u / 0.85).min(1.0)) as f32;
        let round = self.round(foot, here.pos, next.pos, next.at);
        let swing = (std::f32::consts::PI * k).sin();
        let pos = [0, 1].map(|c| here.pos[c] + (next.pos[c] - here.pos[c]) * k + round[c] * swing);
        let lift = (0.22 + 0.16 * far) * (travel / wants).sqrt() as f32;
        (pos, (std::f64::consts::PI * u).sin() as f32 * lift, None)
    }

    /// How far aside a foot swings on its way, not to go through the other
    /// one, which stands there until `at`.
    fn round(&self, foot: usize, a: [f32; 2], b: [f32; 2], at: f64) -> [f32; 2] {
        let far = apart(a, b);
        let other = self.planted(1 - foot, at - 1e-3).pos;
        if far < 1e-3 {
            return [0.0; 2];
        }
        let along = [(b[0] - a[0]) / far, (b[1] - a[1]) / far];
        let to = [other[0] - a[0], other[1] - a[1]];
        let part = (to[0] * along[0] + to[1] * along[1]) / far;
        // How far the other foot is to the left of the way.
        let off = along[0] * to[1] - along[1] * to[0];
        if !(0.1..0.9).contains(&part) || off.abs() >= APART {
            return [0.0; 2];
        }
        let by = (off.abs() - APART) * if off < 0.0 { -1.0 } else { 1.0 }
            / (std::f32::consts::PI * part).sin().max(0.5);
        [-along[1] * by, along[0] * by]
    }

    /// How strongly the middle is marked as the wrong place now, 0-1.
    pub fn wrong(&self, t: f64) -> f32 {
        self.wrong
            .iter()
            .map(|(a, b)| ((t - a) / 0.12).min((b - t) / 0.25).clamp(0.0, 1.0) as f32)
            .fold(0.0, f32::max)
    }
}

fn smooth(x: f64) -> f64 {
    let x = x.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn step(time: f64, arrow: u8, foot: Foot) -> Move {
        Move {
            time,
            end: time,
            arrows: vec![(arrow, foot)],
        }
    }

    #[test]
    fn feet_wait_on_their_arrows() {
        let mut f = Feet::default();
        f.add(
            &[
                step(1.0, 1, Foot::Left),
                step(2.0, 2, Foot::Right),
                step(3.0, 0, Foot::Left),
            ],
            &[],
            0.0,
        );
        // On time, and still there long after the other foot has landed.
        assert_eq!(f.pose(0, 1.0).on, Some(1));
        assert_eq!(f.pose(0, 2.3).on, Some(1));
        assert_eq!(f.pose(1, 2.0).on, Some(2));
        assert_eq!(f.pose(1, 99.0).on, Some(2));
        // In the air on the way.
        let p = f.pose(0, 2.8);
        assert!(p.on.is_none() && p.height > 0.1, "{p:?}");
        assert_eq!(f.wrong(1.5), 0.0);
    }

    #[test]
    fn back_to_the_middle_only_when_it_is_wrong_or_a_bomb() {
        let mut f = Feet::default();
        f.add(&[step(1.0, 0, Foot::Left)], &[], 5.0);
        assert_eq!(f.pose(0, 1.6).pos, [-0.24, 0.0]);
        assert!(f.wrong(1.7) > 0.9);

        let mut f = Feet::default();
        f.add(&[step(1.0, 0, Foot::Left)], &[(3.0, 0)], 0.0);
        assert_eq!(f.pose(0, 2.0).on, Some(0));
        assert_eq!(f.pose(0, 3.0).pos, [-0.24, 0.0]);
    }
    /// The limits of a body, for whatever steps a lesson has: feet never go
    /// through each other and the hips turn smoothly, never right round.
    #[test]
    fn feet_move_like_a_body() {
        use stepcraft_gameplay::training::{dance, Lesson, Pattern, Rng, Stance};
        for lesson in Lesson::ALL {
            for seed in 1..15 {
                let mut rng = Rng::new(seed);
                let start = Stance::default();
                let mut p = Pattern::drill(lesson, 4.0, 32.0, 2.0, 1.0, start, &mut rng);
                dance(&mut p, start, 0.5);
                let moves: Vec<Move> = p
                    .steps
                    .iter()
                    .map(|s| Move {
                        time: s.beat * 0.5,
                        end: (s.beat + s.hold) * 0.5,
                        arrows: s.arrows.clone(),
                    })
                    .collect();
                let bombs: Vec<(f64, u8)> = p.bombs.iter().map(|b| (b.0 * 0.5, b.1)).collect();
                let mut f = Feet::default();
                f.add(&moves, &bombs, 0.0);
                let mut before = None;
                for i in 0..1800 {
                    let t = 1.5 + f64::from(i) * 0.01;
                    let (a, b) = (f.place(0, t).0, f.place(1, t).0);
                    let tag = format!("{lesson:?} {seed} {t:.2} {a:?} {b:?}");
                    assert!(apart(a, b) > 0.25, "through each other: {tag}");
                    let turn = hips(a, b);
                    assert!(turn.abs() < 2.6, "facing away: {tag}");
                    if let Some(was) = before {
                        assert!(
                            f32::abs(turn - was) < 0.5,
                            "a jerk from {was} to {turn}: {tag}"
                        );
                    }
                    before = Some(turn);
                }
            }
        }
    }
}
