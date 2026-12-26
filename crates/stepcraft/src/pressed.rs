//! What a player's arrows are really pressed on during a song: the side of
//! their profile ([`stepcraft_config::sides`]) the result belongs to.

use stepcraft_config::bindings::DeviceKey;
use stepcraft_config::{PlayStyle, SideAnswers};
use stepcraft_input::DeviceInfo;

use crate::app::RawPress;
use crate::playlog::{DeviceLog, PressKind, PressLog};
use crate::sides::kind_of;

/// Counts what one player presses during a song.
#[derive(Debug, Clone, Default)]
pub struct PressedOn {
    keyboard: usize,
    pad: usize,
    encoder: usize,
    gamepad: usize,
    /// Every device used and how often, for the play log.
    devices: Vec<(DeviceKey, DeviceLog)>,
}

impl PressedOn {
    /// Counts the presses that are player `player`'s (1-4).
    pub fn count(&mut self, player: u8, presses: &[RawPress], devices: &[DeviceInfo]) {
        for p in presses.iter().filter(|p| p.players.contains(&player)) {
            let info = devices.iter().find(|d| d.key == p.device);
            let kind = kind_of(&p.device, info.map(|d| d.role));
            *match kind {
                "keyboard" => &mut self.keyboard,
                "pad" => &mut self.pad,
                "encoder" => &mut self.encoder,
                _ => &mut self.gamepad,
            } += 1;
            match self.devices.iter_mut().find(|(key, _)| *key == p.device) {
                Some((_, d)) => {
                    d.presses += 1;
                    d.stamp = p.stamp.key().into();
                }
                None => {
                    let log = DeviceLog {
                        kind: kind.into(),
                        name: info.map(|d| d.name.clone()).unwrap_or_default(),
                        id: info.map_or(String::new(), |d| format!("{:04X}:{:04X}", d.vid, d.pid)),
                        presses: 1,
                        stamp: p.stamp.key().into(),
                    };
                    self.devices.push((p.device.clone(), log));
                }
            }
        }
    }

    /// Every device used.
    pub fn devices(&self) -> Vec<DeviceLog> {
        self.devices.iter().map(|(_, d)| d.clone()).collect()
    }

    /// The kind with nearly all presses (a stray Start on another device
    /// doesn't matter), `mixed`, or empty when nothing was pressed.
    pub fn name(&self) -> &'static str {
        let kinds = [
            (self.keyboard, "keyboard"),
            (self.pad, "pad"),
            (self.encoder, "encoder"),
            (self.gamepad, "gamepad"),
        ];
        let total: usize = kinds.iter().map(|k| k.0).sum();
        if total == 0 {
            return "";
        }
        kinds
            .iter()
            .find(|k| k.0 * 10 >= total * 9)
            .map_or("mixed", |k| k.1)
    }

    /// The device with the most presses.
    fn main(&self) -> Option<&DeviceLog> {
        let all = self.devices.iter().map(|(_, d)| d);
        all.max_by_key(|d| d.presses)
    }

    /// The side a song belongs to, and what to ask the player about it.
    /// `now` is the side the profile was on, `looks` what the presses look
    /// like ([`looks_like`]).
    ///
    /// A dance pad is one. Anything else counts as a keyboard (Lee, Dec 26,
    /// 2026: "xbox controllers and gamepads like that fall into keyboard
    /// results"), unless this device was said to be a dance pad again and
    /// again: a pad's encoder can pose as a controller or a keyboard. Then the
    /// presses decide, or the side the profile is on where they don't tell.
    pub fn side(
        &self,
        now: PlayStyle,
        looks: Option<PlayStyle>,
        answers: &SideAnswers,
    ) -> (PlayStyle, Option<Ask>) {
        let Some(main) = self.main() else {
            return (now, None);
        };
        if main.kind == "pad" {
            return (PlayStyle::Pad, None);
        }
        let device = device_id(&main.kind, &main.id, &main.name);
        let (side, unsure) = if answers.may_be_pad(&device) {
            (looks.unwrap_or(now), false)
        } else {
            let doubt = looks == Some(PlayStyle::Pad) || answers.pads.contains_key(&device);
            (PlayStyle::Keyboard, doubt)
        };
        let ask = (side != now || unsure).then(|| Ask {
            side,
            device,
            kind: main.kind.clone(),
            looks,
        });
        (side, ask)
    }
}

/// A question about the side a result was saved to.
#[derive(Debug, Clone, PartialEq)]
pub struct Ask {
    /// The side it was saved to.
    pub side: PlayStyle,
    /// The device, as [`SideAnswers`] knows it.
    pub device: String,
    /// `keyboard`, `gamepad` or `encoder`.
    pub kind: String,
    pub looks: Option<PlayStyle>,
}

/// How [`SideAnswers`] knows a device. Keyboards can't be told apart.
pub fn device_id(kind: &str, id: &str, name: &str) -> String {
    if kind == "keyboard" {
        return kind.into();
    }
    let parts = [kind, id, name];
    let parts = parts.into_iter().filter(|p| !p.is_empty());
    parts.collect::<Vec<_>>().join(" ")
}

/// Presses needed to tell fingers from feet.
const ENOUGH: usize = 40;
/// A press says something about hands or feet only with this long (ms) until
/// the next one: in fast steps feet are as short as fingers.
const ROOM: f64 = 280.0;
/// Fingers are off a key again within this long (ms, the median press) ...
const FINGERS: f64 = 110.0;
/// ... and feet rest on a panel at least this long (the median, and a quarter
/// of the presses may be shorter than the second one).
const FEET: (f64, f64) = (180.0, 120.0);

/// What the presses of a song look like: fingers or feet, by how long the
/// arrows were held on steps with time to spare. `None` where it can't tell.
/// `holds` are the holds' columns and times, `real` turns song time into real
/// seconds.
///
/// How far off the hits were says nothing: over 60 of Lee's plays, those on a
/// keyboard and on a dance pad spread just as much.
///
/// An estimate by Claude Opus 5.6, Dec 26, 2026, made before any play on a
/// dance pad had its presses logged (play log v9): the limits are set wide
/// apart, and between them it says nothing. With some logged plays of both
/// kinds, check them (`replay.presses` in the play log).
pub fn looks_like(
    presses: &[PressLog],
    holds: &[(u8, f64, f64)],
    real: impl Fn(f64) -> f64,
) -> Option<PlayStyle> {
    let on_hold = |c: u8, down: f64, up: f64| {
        let mut on = holds.iter().filter(|h| h.0 == c);
        on.any(|h| down <= h.2 && up >= h.1)
    };
    let mut lengths: Vec<f64> = Vec::new();
    for (i, p) in presses.iter().enumerate() {
        if p.kind != PressKind::Down {
            continue;
        }
        let after = &presses[i + 1..];
        let up = after.iter().find(|q| q.column == p.column);
        let Some(up) = up.filter(|q| q.kind == PressKind::Up) else {
            continue;
        };
        // The other foot of a jump lands with this one.
        let next = after
            .iter()
            .filter(|q| q.kind == PressKind::Down)
            .map(|q| (real(q.t) - real(p.t)) * 1000.0)
            .find(|ms| *ms > 60.0);
        if next.is_some_and(|ms| ms < ROOM) || on_hold(p.column, p.t, up.t) {
            continue;
        }
        lengths.push((real(up.t) - real(p.t)) * 1000.0);
    }
    if lengths.len() < ENOUGH {
        return None;
    }
    lengths.sort_by(f64::total_cmp);
    let at = |share: f64| lengths[(lengths.len() as f64 * share) as usize];
    if at(0.5) <= FINGERS {
        Some(PlayStyle::Keyboard)
    } else if at(0.5) >= FEET.0 && at(0.25) >= FEET.1 {
        Some(PlayStyle::Pad)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn input_kind_ignores_strays() {
        let on = |keyboard, pad| PressedOn {
            keyboard,
            pad,
            ..PressedOn::default()
        };
        assert_eq!(on(0, 0).name(), "");
        assert_eq!(on(1, 300).name(), "pad");
        assert_eq!(on(300, 0).name(), "keyboard");
        assert_eq!(on(150, 150).name(), "mixed");
    }

    fn press(device: DeviceKey, player: u8) -> RawPress {
        RawPress {
            device,
            control: stepcraft_config::bindings::Control::Key("Left".into()),
            label: String::new(),
            stamp: stepcraft_input::Stamp::Arrival,
            players: vec![player],
        }
    }

    #[test]
    fn a_players_devices_are_listed_once() {
        let mut on = PressedOn::default();
        let keys = |p| press(DeviceKey::Keyboard, p);
        on.count(1, &[keys(1), keys(2), keys(1)], &[]);
        let d = on.devices();
        assert_eq!(
            (
                d.len(),
                d[0].kind.as_str(),
                d[0].presses,
                d[0].stamp.as_str()
            ),
            (1, "keyboard", 2, "arrival")
        );
    }

    fn on(kind: &str, presses: u32) -> PressedOn {
        let log = DeviceLog {
            kind: kind.into(),
            name: String::new(),
            id: String::new(),
            presses,
            stamp: String::new(),
        };
        PressedOn {
            devices: vec![(DeviceKey::Keyboard, log)],
            ..PressedOn::default()
        }
    }

    use PlayStyle::{Keyboard, Pad};

    #[test]
    fn the_device_says_which_side() {
        let none = SideAnswers::default();
        // Nothing pressed: as the profile is.
        assert_eq!(PressedOn::default().side(Pad, None, &none), (Pad, None));
        // A dance pad is never asked about.
        for now in [Pad, Keyboard] {
            assert_eq!(on("pad", 9).side(now, None, &none), (Pad, None));
        }
        for kind in ["keyboard", "gamepad", "encoder"] {
            let (side, ask) = on(kind, 9).side(Pad, None, &none);
            assert_eq!((side, ask.unwrap().side), (Keyboard, Keyboard));
            assert_eq!(on(kind, 9).side(Keyboard, None, &none), (Keyboard, None));
            // Held like a dance pad's panels.
            let (side, ask) = on(kind, 9).side(Keyboard, Some(Pad), &none);
            assert!(side == Keyboard && ask.is_some());
        }
        // Another device's stray presses don't matter.
        let mut both = on("pad", 300);
        both.devices.extend(on("keyboard", 2).devices);
        assert_eq!(both.side(Pad, None, &none).0, Pad);
    }

    #[test]
    fn a_device_often_denied_goes_by_the_presses() {
        let mut a = SideAnswers::default();
        a.told("gamepad", Pad);
        // Said once: asked again, also when nothing else is odd.
        assert!(on("gamepad", 9).side(Keyboard, None, &a).1.is_some());
        a.told("gamepad", Pad);
        a.told("gamepad", Pad);
        let side = |now, looks| on("gamepad", 9).side(now, looks, &a);
        assert_eq!(side(Pad, None), (Pad, None));
        assert_eq!(side(Pad, Some(Pad)), (Pad, None));
        assert_eq!(side(Keyboard, None), (Keyboard, None));
        assert!(matches!(side(Pad, Some(Keyboard)), (Keyboard, Some(_))));
        assert!(matches!(side(Keyboard, Some(Pad)), (Pad, Some(_))));
        // Other devices aren't affected.
        assert_eq!(on("keyboard", 9).side(Pad, None, &a).0, Keyboard);
    }

    #[test]
    fn fingers_and_feet() {
        let song = |every: f64, held: f64| -> Vec<PressLog> {
            (0..60)
                .flat_map(|i| {
                    let t = f64::from(i) * every;
                    let c = (i % 4) as u8;
                    [
                        PressLog::new(t, c, PressKind::Down, 0.0),
                        PressLog::new(t + held, c, PressKind::Up, 0.0),
                    ]
                })
                .collect()
        };
        let of = |p: &[PressLog]| looks_like(p, &[], |t| t);
        assert_eq!(of(&song(0.4, 0.08)), Some(Keyboard));
        assert_eq!(of(&song(0.4, 0.25)), Some(Pad));
        assert_eq!(of(&song(0.4, 0.14)), None);
        // Fast steps, too few of them, or only holds: it can't tell.
        assert_eq!(of(&song(0.15, 0.08)), None);
        assert_eq!(of(&song(0.4, 0.25)[..60]), None);
        let all: Vec<_> = (0..4).map(|c| (c, 0.0, 30.0)).collect();
        assert_eq!(looks_like(&song(0.4, 0.25), &all, |t| t), None);
        // At double speed they are held half as long.
        assert_eq!(
            looks_like(&song(0.8, 0.16), &[], |t| t / 2.0),
            Some(Keyboard)
        );
    }
}
