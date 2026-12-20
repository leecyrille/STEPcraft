//! Pacto Game Signals (PGS) v1: what is happening in the game, as JSON
//! over UDP, for the Pacto Tech Utility (see [`encode_state`] and
//! [`encode_event`] for the fields). Games send signals, never LED colours: the utility decides
//! what each one looks like on its cabinet.
//!
//! Two kinds of datagram: `state` (everything at once, sent on change and
//! as a keepalive; [`encode_state`]) and `event` (one thing that just
//! happened, with a counting `seq`; [`encode_event`]).

use std::sync::OnceLock;
use std::time::Instant;

use serde::Serialize;

use crate::state::LightState;

/// Protocol major version (`pgs`).
pub const VERSION: u32 = 1;
/// This game, as `src`.
pub const SOURCE: &str = "stepcraft";
/// The game's version, as `ver`.
pub const GAME_VERSION: &str = env!("CARGO_PKG_VERSION");
/// Largest datagram the protocol allows, bytes.
pub const MAX_DATAGRAM: usize = 1200;
/// `ahead_ms` for a panel with no note within [`AHEAD_WINDOW_MS`].
pub const NO_NOTE: i32 = -1;
/// How far ahead `ahead_ms` looks, ms.
pub const AHEAD_WINDOW_MS: i32 = 2000;
/// Longest `title` / `artist` sent with `song_start`, characters.
const MAX_TEXT: usize = 160;

static EPOCH: OnceLock<Instant> = OnceLock::new();

/// Start the `t` clock (the first call wins; [`crate::Lights::new`] calls
/// it when the game starts).
pub fn start_clock() {
    EPOCH.get_or_init(Instant::now);
}

/// Milliseconds since the game started (`t`).
pub fn uptime_ms() -> u64 {
    EPOCH.get_or_init(Instant::now).elapsed().as_millis() as u64
}

/// Which screen the game is on.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum GameScreen {
    /// Nobody playing, the game showing itself off.
    Attract,
    /// Main menu, play style, presets.
    #[default]
    Menu,
    /// Song select and player options.
    Select,
    Gameplay,
    Results,
    /// Settings and the offset tester.
    Settings,
}

/// A pad panel.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Panel {
    Left,
    Down,
    Up,
    Right,
}

impl Panel {
    /// Left, Down, Up, Right for 0-3 (a column's index on its pad).
    pub fn from_index(i: usize) -> Option<Panel> {
        [Panel::Left, Panel::Down, Panel::Up, Panel::Right]
            .get(i)
            .copied()
    }
}

/// A tap judgment: `w1` (marvelous) .. `w5` (boo), `miss`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Grade {
    W1,
    W2,
    W3,
    W4,
    W5,
    Miss,
}

/// What kind of full combo: every step `w1`, `w2` or better, `w3` or
/// better, or any combo-keeping full combo (`fc`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FullComboKind {
    W1,
    W2,
    W3,
    Fc,
}

/// `music`: what the music is doing. Unknown parts stay absent.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Music {
    /// 8 log-spaced bands, 40 Hz to 16 kHz, smoothed and auto-levelled, 0..1.
    pub bands: Option<[f32; 8]>,
    /// Overall loudness, 0..1.
    pub level: Option<f32>,
    /// Where we are in the current beat, 0..1 (0 = on the beat), from the
    /// chart's timing.
    pub beat: Option<f32>,
    /// Current BPM.
    pub bpm: Option<f32>,
}

/// `song`: the song being played (gameplay only).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SongSignals {
    /// 0..1 through the song.
    pub progress: f32,
    /// The song's BPM.
    pub bpm: Option<f32>,
}

/// One entry of `players`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PlayerSignals {
    /// The pads (1-4) this player stands on: one, or two in doubles. Sent
    /// as a number for one pad, a list for more.
    pub pads: Vec<u8>,
    /// Life bar, 0..1.
    pub life: f32,
    pub combo: u32,
    pub danger: bool,
    pub failed: bool,
    /// Per panel (left, down, up, right), ms until that panel's next note,
    /// or [`NO_NOTE`]; four per pad in [`PlayerSignals::pads`] order.
    pub ahead_ms: Vec<i32>,
}

/// Everything a `state` datagram carries besides the baseline lamps
/// (`cab` and `pads` come from the [`LightState`] being shown).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct GameSignals {
    pub screen: Option<GameScreen>,
    /// Per pad, the panels a foot is on right now (Left, Down, Up, Right,
    /// Start), as in [`LightState::pads`].
    pub held: [[bool; 5]; 4],
    pub music: Music,
    pub song: Option<SongSignals>,
    pub players: Vec<PlayerSignals>,
}

/// One thing that just happened.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "ev", rename_all = "snake_case")]
pub enum Event {
    /// Every beat of the chart's timing; `downbeat` on the first beat of a
    /// measure.
    Beat { downbeat: bool },
    /// A tap judged. `pad` (1-4) says which pad the panel is on.
    Judgment {
        player: u8,
        pad: u8,
        panel: Panel,
        grade: Grade,
        combo: u32,
    },
    /// A hold or roll ended, held to the end (`ok`) or let go.
    Hold {
        player: u8,
        pad: u8,
        panel: Panel,
        ok: bool,
    },
    /// A mine stepped on.
    Mine { player: u8, pad: u8, panel: Panel },
    /// The screen changed.
    Screen { screen: GameScreen },
    /// Gameplay started (see [`Event::song_start`]).
    SongStart {
        title: String,
        artist: String,
        bpm: f32,
    },
    /// Gameplay ended; `grade` has one entry per player.
    SongEnd { cleared: bool, grade: Vec<String> },
    /// A full combo, confirmed at the end.
    FullCombo { player: u8, kind: FullComboKind },
    /// A menu cursor moved.
    MenuMove { player: u8 },
    /// A menu choice confirmed.
    MenuPick { player: u8 },
    /// The game is quitting.
    Bye,
}

impl Event {
    /// `song_start`, with long titles cut so the datagram stays small.
    pub fn song_start(title: &str, artist: &str, bpm: f32) -> Event {
        let cut = |s: &str| s.chars().take(MAX_TEXT).collect::<String>();
        Event::SongStart {
            title: cut(title),
            artist: cut(artist),
            bpm,
        }
    }
}

/// Lamps as bits, the first lamp in bit 0.
pub fn bits(lamps: &[bool]) -> u8 {
    lamps
        .iter()
        .take(8)
        .enumerate()
        .fold(0, |b, (i, &on)| if on { b | (1 << i) } else { b })
}

/// A number with three decimals at most (0 for NaN), so datagrams stay
/// short and readable.
fn r3(x: f32) -> f64 {
    if x.is_finite() {
        (f64::from(x) * 1000.0).round() / 1000.0
    } else {
        0.0
    }
}

#[derive(Serialize)]
struct Head {
    pgs: u32,
    src: &'static str,
    ver: &'static str,
    t: u64,
    #[serde(rename = "type")]
    kind: &'static str,
}

impl Head {
    fn new(kind: &'static str, t: u64) -> Head {
        Head {
            pgs: VERSION,
            src: SOURCE,
            ver: GAME_VERSION,
            t,
            kind,
        }
    }
}

#[derive(Serialize)]
struct MusicOut {
    #[serde(skip_serializing_if = "Option::is_none")]
    bands: Option<[f64; 8]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    level: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    beat: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    bpm: Option<f64>,
}

impl MusicOut {
    fn is_empty(&self) -> bool {
        self.bands.is_none() && self.level.is_none() && self.beat.is_none() && self.bpm.is_none()
    }
}

#[derive(Serialize)]
struct SongOut {
    progress: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    bpm: Option<f64>,
}

#[derive(Serialize)]
#[serde(untagged)]
enum PadOut<'a> {
    One(u8),
    Many(&'a [u8]),
}

#[derive(Serialize)]
struct PlayerOut<'a> {
    pad: PadOut<'a>,
    life: f64,
    combo: u32,
    danger: bool,
    failed: bool,
    ahead_ms: &'a [i32],
}

#[derive(Serialize)]
struct StateOut<'a> {
    #[serde(flatten)]
    head: Head,
    #[serde(skip_serializing_if = "Option::is_none")]
    screen: Option<GameScreen>,
    cab: u8,
    pads: [u8; 4],
    held: [u8; 4],
    #[serde(skip_serializing_if = "MusicOut::is_empty")]
    music: MusicOut,
    #[serde(skip_serializing_if = "Option::is_none")]
    song: Option<SongOut>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    players: Vec<PlayerOut<'a>>,
}

#[derive(Serialize)]
struct EventOut<'a> {
    #[serde(flatten)]
    head: Head,
    seq: u64,
    #[serde(flatten)]
    ev: &'a Event,
}

/// A `state` datagram: the lamps being shown plus the game's signals, at
/// `t` ms since the game started.
pub fn encode_state(lights: &LightState, s: &GameSignals, t: u64) -> Vec<u8> {
    let m = &s.music;
    let out = StateOut {
        head: Head::new("state", t),
        screen: s.screen,
        cab: bits(&lights.cabinet),
        pads: lights.pads.map(|p| bits(&p)),
        held: s.held.map(|p| bits(&p)),
        music: MusicOut {
            bands: m.bands.map(|b| b.map(|x| r3(x.clamp(0.0, 1.0)))),
            level: m.level.map(|x| r3(x.clamp(0.0, 1.0))),
            beat: m.beat.map(|x| r3(x.clamp(0.0, 1.0))),
            bpm: m.bpm.map(r3),
        },
        song: s.song.as_ref().map(|g| SongOut {
            progress: r3(g.progress.clamp(0.0, 1.0)),
            bpm: g.bpm.map(r3),
        }),
        players: s
            .players
            .iter()
            .map(|p| PlayerOut {
                pad: match p.pads.as_slice() {
                    [one] => PadOut::One(*one),
                    many => PadOut::Many(many),
                },
                life: r3(p.life.clamp(0.0, 1.0)),
                combo: p.combo,
                danger: p.danger,
                failed: p.failed,
                ahead_ms: &p.ahead_ms,
            })
            .collect(),
    };
    serde_json::to_vec(&out).unwrap_or_default()
}

/// An `event` datagram with sequence number `seq`, at `t` ms since the
/// game started.
pub fn encode_event(ev: &Event, seq: u64, t: u64) -> Vec<u8> {
    let out = EventOut {
        head: Head::new("event", t),
        seq,
        ev,
    };
    serde_json::to_vec(&out).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::{button, cabinet};
    use serde_json::{json, Value};

    fn parse(b: &[u8]) -> Value {
        serde_json::from_slice(b).unwrap()
    }

    #[test]
    fn state_fields_and_bitmasks() {
        let mut l = LightState::OFF;
        l.cabinet[cabinet::MARQUEE_UR] = true;
        l.cabinet[cabinet::BASS_L] = true;
        l.pads[0][button::LEFT] = true;
        l.pads[0][button::UP] = true;
        l.pads[3][button::START] = true;
        let mut held = [[false; 5]; 4];
        held[0][button::UP] = true;
        let s = GameSignals {
            screen: Some(GameScreen::Gameplay),
            held,
            music: Music {
                bands: Some([0.9, 0.7, 0.4, 0.3, 0.2, 0.2, 0.1, 0.05]),
                level: Some(0.62),
                beat: Some(0.25),
                bpm: Some(140.0),
            },
            song: Some(SongSignals {
                progress: 0.41,
                bpm: Some(140.0),
            }),
            players: vec![PlayerSignals {
                pads: vec![1],
                life: 0.83,
                combo: 112,
                danger: false,
                failed: false,
                ahead_ms: vec![420, NO_NOTE, 180, NO_NOTE],
            }],
        };
        let v = parse(&encode_state(&l, &s, 123_456));
        assert_eq!(
            v,
            json!({
                "pgs": 1, "src": "stepcraft", "ver": GAME_VERSION, "t": 123456, "type": "state",
                "screen": "gameplay",
                "cab": 0b010010,
                "pads": [0b00101, 0, 0, 0b10000],
                "held": [0b00100, 0, 0, 0],
                "music": { "bands": [0.9, 0.7, 0.4, 0.3, 0.2, 0.2, 0.1, 0.05],
                           "level": 0.62, "beat": 0.25, "bpm": 140.0 },
                "song": { "progress": 0.41, "bpm": 140.0 },
                "players": [
                    { "pad": 1, "life": 0.83, "combo": 112, "danger": false, "failed": false,
                      "ahead_ms": [420, -1, 180, -1] }
                ]
            })
        );
    }

    #[test]
    fn unknown_parts_stay_absent() {
        let v = parse(&encode_state(&LightState::OFF, &GameSignals::default(), 5));
        let o = v.as_object().unwrap();
        for k in ["screen", "music", "song", "players"] {
            assert!(!o.contains_key(k), "{k} in {v}");
        }
        assert_eq!(v["cab"], 0);
        assert_eq!(v["pads"], json!([0, 0, 0, 0]));
        let s = GameSignals {
            music: Music {
                level: Some(f32::NAN),
                beat: Some(1.7),
                ..Music::default()
            },
            ..GameSignals::default()
        };
        let v = parse(&encode_state(&LightState::OFF, &s, 5));
        assert_eq!(v["music"], json!({ "level": 0.0, "beat": 1.0 }));
    }

    #[test]
    fn doubles_lists_both_pads() {
        let s = GameSignals {
            players: vec![PlayerSignals {
                pads: vec![1, 2],
                ahead_ms: vec![-1; 8],
                ..PlayerSignals::default()
            }],
            ..GameSignals::default()
        };
        let v = parse(&encode_state(&LightState::OFF, &s, 0));
        assert_eq!(v["players"][0]["pad"], json!([1, 2]));
        assert_eq!(v["players"][0]["ahead_ms"].as_array().unwrap().len(), 8);
    }

    #[test]
    fn the_biggest_state_fits_one_datagram() {
        let s = GameSignals {
            screen: Some(GameScreen::Gameplay),
            held: [[true; 5]; 4],
            music: Music {
                bands: Some([0.123456; 8]),
                level: Some(0.987654),
                beat: Some(0.555555),
                bpm: Some(1234.5678),
            },
            song: Some(SongSignals {
                progress: 0.333333,
                bpm: Some(1234.5678),
            }),
            players: (1..=4)
                .map(|p| PlayerSignals {
                    pads: vec![p, p],
                    life: 0.333333,
                    combo: 99_999,
                    danger: true,
                    failed: true,
                    ahead_ms: vec![1999; 8],
                })
                .collect(),
        };
        let b = encode_state(&LightState::ALL, &s, u64::from(u32::MAX));
        assert!(b.len() < MAX_DATAGRAM, "{} bytes", b.len());
        let long = "x".repeat(5000);
        let e = encode_event(&Event::song_start(&long, &long, 140.0), u64::MAX, u64::MAX);
        assert!(e.len() < MAX_DATAGRAM, "{} bytes", e.len());
    }

    #[test]
    fn events() {
        let v = parse(&encode_event(
            &Event::Judgment {
                player: 1,
                pad: 1,
                panel: Panel::Up,
                grade: Grade::W1,
                combo: 113,
            },
            812,
            123_460,
        ));
        assert_eq!(
            v,
            json!({ "pgs": 1, "src": "stepcraft", "ver": GAME_VERSION, "t": 123460, "type": "event",
                    "seq": 812, "ev": "judgment", "player": 1, "pad": 1, "panel": "up",
                    "grade": "w1", "combo": 113 })
        );
        let ev = |e: Event| parse(&encode_event(&e, 1, 2));
        assert_eq!(ev(Event::Bye)["ev"], "bye");
        assert_eq!(ev(Event::Beat { downbeat: true })["downbeat"], true);
        assert_eq!(
            ev(Event::Screen {
                screen: GameScreen::Select
            })["screen"],
            "select"
        );
        let end = ev(Event::SongEnd {
            cleared: true,
            grade: vec!["AA".into(), "E".into()],
        });
        assert_eq!(end["ev"], "song_end");
        assert_eq!(end["grade"], json!(["AA", "E"]));
        let fc = ev(Event::FullCombo {
            player: 2,
            kind: FullComboKind::Fc,
        });
        assert_eq!(
            (fc["ev"].clone(), fc["kind"].clone()),
            (json!("full_combo"), json!("fc"))
        );
        assert_eq!(ev(Event::MenuPick { player: 3 })["ev"], "menu_pick");
        assert_eq!(ev(Event::MenuMove { player: 3 })["ev"], "menu_move");
        let m = ev(Event::Mine {
            player: 1,
            pad: 2,
            panel: Panel::Left,
        });
        assert_eq!(
            (m["pad"].clone(), m["panel"].clone()),
            (json!(2), json!("left"))
        );
        let h = ev(Event::Hold {
            player: 1,
            pad: 1,
            panel: Panel::Right,
            ok: false,
        });
        assert_eq!(h["ok"], false);
        let s = ev(Event::song_start("Song", "Artist", 150.0));
        assert_eq!(
            (s["title"].clone(), s["bpm"].clone()),
            (json!("Song"), json!(150.0))
        );
        for e in [Grade::W2, Grade::W3, Grade::W4, Grade::W5, Grade::Miss] {
            let v = serde_json::to_value(e).unwrap();
            assert!(["w2", "w3", "w4", "w5", "miss"].contains(&v.as_str().unwrap()));
        }
    }

    #[test]
    fn bits_follow_the_lamp_order() {
        assert_eq!(bits(&[true, false, true]), 0b101);
        assert_eq!(bits(&[false; 6]), 0);
        assert_eq!(bits(&[true; 6]), 0b111111);
        assert_eq!(Panel::from_index(2), Some(Panel::Up));
        assert_eq!(Panel::from_index(4), None);
    }
}
