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
    /// `now` is the side the profile was on, `chosen` whether it was picked by
    /// hand for this song, `fingers` whether the presses can only be fingers
    /// ([`only_fingers`]).
    ///
    /// A dance pad is one. Anything else counts as a keyboard (Lee, Dec 26,
    /// 2026: "xbox controllers and gamepads like that fall into keyboard
    /// results"), however long its arrows are held, unless this device was
    /// said to be a dance pad again and again: a pad's encoder can pose as a
    /// controller or a keyboard. Then the side the profile is on stays, except
    /// where the presses can only be fingers.
    ///
    /// A change of side is asked about until someone said that this device is
    /// a keyboard, and after that only when they had chosen the other side.
    pub fn side(
        &self,
        now: PlayStyle,
        chosen: bool,
        fingers: bool,
        answers: &SideAnswers,
    ) -> (PlayStyle, Option<Ask>) {
        let Some(main) = self.main() else {
            return (now, None);
        };
        if main.kind == "pad" {
            return (PlayStyle::Pad, None);
        }
        let device = device_id(&main.kind, &main.id, &main.name);
        let side = if answers.may_be_pad(&device) && !fingers {
            now
        } else {
            PlayStyle::Keyboard
        };
        let unsure = side == PlayStyle::Keyboard && answers.pads.contains_key(&device);
        let known = answers.keyboards.contains(&device) && !chosen;
        let ask = (side != now && !known || unsure).then(|| Ask {
            side,
            device,
            kind: main.kind.clone(),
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

/// Presses needed to say anything.
const ENOUGH: usize = 40;
/// A press says something only with this long (ms) until the next one: in fast
/// steps feet are as short as fingers.
const ROOM: f64 = 280.0;
/// Fingers that tap are off a key again within this long (ms, the median
/// press).
const FINGERS: f64 = 110.0;

/// Whether a song was tapped the way only fingers do: arrows let go at once on
/// steps with time to spare. Long presses say nothing: feet rest on a panel,
/// but fingers also hold a key until the next step. `holds` are the holds'
/// columns and times, `real` turns song time into real seconds.
///
/// How far off the hits were says nothing either: over 60 of Lee's plays,
/// those on a keyboard and on a dance pad spread just as much.
///
/// An estimate by Claude Opus 5.6, Dec 26, 2026. The first version also took a
/// median of 180 ms or more for feet. The first two logged keyboard songs
/// (Lee, the same day) had 225 and 218 ms, so that went. No play on a dance pad
/// has its presses logged yet: check [`FINGERS`] against `replay.presses` in
/// the play log once there are some.
pub fn only_fingers(
    presses: &[PressLog],
    holds: &[(u8, f64, f64)],
    real: impl Fn(f64) -> f64,
) -> bool {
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
        // The other arrow of a jump comes with this one.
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
        return false;
    }
    lengths.sort_by(f64::total_cmp);
    lengths[lengths.len() / 2] <= FINGERS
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
        assert_eq!(
            PressedOn::default().side(Pad, false, false, &none),
            (Pad, None)
        );
        for fingers in [false, true] {
            // A dance pad is never asked about.
            for now in [Pad, Keyboard] {
                assert_eq!(on("pad", 9).side(now, false, fingers, &none), (Pad, None));
            }
            // The rest is a keyboard, also with the keys held between steps:
            // only a change of side is asked about.
            for kind in ["keyboard", "gamepad", "encoder"] {
                let (side, ask) = on(kind, 9).side(Pad, false, fingers, &none);
                assert_eq!((side, ask.unwrap().side), (Keyboard, Keyboard));
                let stays = on(kind, 9).side(Keyboard, false, fingers, &none);
                assert_eq!(stays, (Keyboard, None));
            }
        }
        // Another device's stray presses don't matter.
        let mut both = on("pad", 300);
        both.devices.extend(on("keyboard", 2).devices);
        assert_eq!(both.side(Pad, false, false, &none).0, Pad);
    }

    #[test]
    fn a_device_often_denied_keeps_the_side() {
        let mut a = SideAnswers::default();
        a.told("gamepad", Pad);
        // Said once: asked again, also when nothing else is odd.
        let (side, ask) = on("gamepad", 9).side(Pad, false, false, &a);
        assert!(side == Keyboard && ask.is_some());
        assert!(on("gamepad", 9)
            .side(Keyboard, false, false, &a)
            .1
            .is_some());
        a.told("gamepad", Pad);
        a.told("gamepad", Pad);
        let side = |now, fingers| on("gamepad", 9).side(now, false, fingers, &a);
        assert_eq!(side(Pad, false), (Pad, None));
        assert!(matches!(side(Pad, true), (Keyboard, Some(_))));
        // Back from the keyboard: only the player can say so.
        assert!(matches!(side(Keyboard, false), (Keyboard, Some(_))));
        // Other devices aren't affected.
        assert_eq!(on("keyboard", 9).side(Pad, false, false, &a).0, Keyboard);
        // One "it was a keyboard" and it is one again.
        a.told("gamepad", Keyboard);
        assert_eq!(
            on("gamepad", 9).side(Keyboard, false, false, &a),
            (Keyboard, None)
        );
    }

    #[test]
    fn a_confirmed_keyboard_is_not_asked_about_again() {
        let mut a = SideAnswers::default();
        assert!(on("keyboard", 9).side(Pad, false, false, &a).1.is_some());
        a.told("keyboard", Keyboard);
        assert_eq!(
            on("keyboard", 9).side(Pad, false, false, &a),
            (Keyboard, None)
        );
        // Unless they had just picked the dance pad side by hand.
        assert!(on("keyboard", 9).side(Pad, true, false, &a).1.is_some());
        // Each device has to be confirmed.
        assert!(on("gamepad", 9).side(Pad, false, false, &a).1.is_some());
        a.told("keyboard", Pad);
        assert!(on("keyboard", 9).side(Pad, false, false, &a).1.is_some());
    }

    #[test]
    fn only_short_taps_are_fingers() {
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
        let of = |p: &[PressLog]| only_fingers(p, &[], |t| t);
        assert!(of(&song(0.4, 0.08)));
        // Held for a while, or until the next step: feet or fingers.
        for held in [0.14, 0.22, 0.4, 0.45] {
            assert!(!of(&song(0.4, held)));
        }
        // Fast steps, too few of them, or only holds: it can't tell.
        assert!(!of(&song(0.15, 0.08)));
        assert!(!of(&song(0.4, 0.08)[..60]));
        let all: Vec<_> = (0..4).map(|c| (c, 0.0, 30.0)).collect();
        assert!(!only_fingers(&song(0.4, 0.08), &all, |t| t));
        // At double speed they are held half as long.
        assert!(only_fingers(&song(0.8, 0.16), &[], |t| t / 2.0));
    }
}
