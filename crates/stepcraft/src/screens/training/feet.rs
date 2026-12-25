//! The pair of feet on the pad: where each one is at any moment. They act
//! out what is taught: a foot stays on its arrow until it is needed again,
//! then goes straight to the next one, never back to the middle (except away
//! from a bomb).

use stepcraft_gameplay::training::Foot;

/// The longest a foot is in the air (s).
const TRAVEL: f64 = 0.46;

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
    turn: f32,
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
fn spot(foot: usize, arrow: u8) -> ([f32; 2], f32) {
    let s = side(foot);
    match arrow {
        0 => ([-0.92, 0.0], if foot == 0 { -0.18 } else { -0.8 }),
        1 => ([0.2 * s, -0.8], 0.22 * s),
        2 => ([0.2 * s, 0.8], 0.12 * s),
        _ => ([0.92, 0.0], if foot == 1 { 0.18 } else { 0.8 }),
    }
}

fn middle(foot: usize) -> [f32; 2] {
    [0.24 * side(foot), 0.0]
}

impl Default for Feet {
    fn default() -> Self {
        let start = |foot: usize, arrow: u8| {
            let (pos, turn) = spot(foot, arrow);
            vec![Plant {
                at: f64::NEG_INFINITY,
                until: f64::NEG_INFINITY,
                pos,
                turn,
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
        for m in moves {
            for &(arrow, foot) in &m.arrows {
                let foot = foot.index();
                let (pos, turn) = spot(foot, arrow);
                self.plants[foot].push(Plant {
                    at: m.time,
                    until: m.end.max(m.time),
                    pos,
                    turn,
                    arrow: Some(arrow),
                });
                if m.time < wrong_until {
                    let back = m.time + 0.42;
                    self.plants[foot].push(Plant {
                        at: back,
                        until: back,
                        pos: middle(foot),
                        turn: 0.08 * side(foot),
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
                self.plants[foot].insert(
                    i,
                    Plant {
                        at,
                        until: time + 0.12,
                        pos: middle(foot),
                        turn: 0.08 * side(foot),
                        arrow: None,
                    },
                );
            }
        }
    }

    /// Forgets the steps from `time` on.
    pub fn cut(&mut self, time: f64) {
        for p in &mut self.plants {
            p.retain(|p| p.at < time);
        }
        self.wrong.retain(|w| w.0 < time);
    }

    pub fn pose(&self, foot: usize, t: f64) -> Pose {
        let plants = &self.plants[foot];
        let i = plants.partition_point(|p| p.at <= t).max(1);
        let here = plants[i - 1];
        let rest = Pose {
            pos: here.pos,
            height: 0.0,
            turn: here.turn,
            on: here.arrow,
        };
        let Some(next) = plants.get(i) else {
            return rest;
        };
        let free = next.at - here.until.max(here.at);
        let travel = TRAVEL.min(free * 0.8);
        let u = 1.0 - (next.at - t) / travel.max(1e-6);
        if u <= 0.0 {
            return rest;
        }
        // Across first, then straight down onto it.
        let k = smooth((u / 0.85).min(1.0)) as f32;
        let far = (here.pos[0] - next.pos[0]).hypot(here.pos[1] - next.pos[1]);
        let lift = (0.22 + 0.16 * far) * (travel / TRAVEL).sqrt() as f32;
        Pose {
            pos: [
                here.pos[0] + (next.pos[0] - here.pos[0]) * k,
                here.pos[1] + (next.pos[1] - here.pos[1]) * k,
            ],
            height: (std::f64::consts::PI * u).sin() as f32 * lift,
            turn: here.turn + (next.turn - here.turn) * k,
            on: None,
        }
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
        assert_eq!(f.pose(0, 1.6).pos, middle(0));
        assert!(f.wrong(1.7) > 0.9);

        let mut f = Feet::default();
        f.add(&[step(1.0, 0, Foot::Left)], &[(3.0, 0)], 0.0);
        assert_eq!(f.pose(0, 2.0).on, Some(0));
        assert_eq!(f.pose(0, 3.0).pos, middle(0));
    }
}
