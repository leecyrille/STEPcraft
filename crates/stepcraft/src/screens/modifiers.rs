//! Modifiers: opened by pressing Start twice on a song (see the wheel
//! and results).
//!
//! One player gets the full board: a COMMON section (Song speed, Speed, When
//! you fail, Remove), an "Advanced modifiers" row that opens the other
//! twelve rows, and OK. Pick-one rows show their options as buttons,
//! stackable rows (Remove, Effect, Appearance, Hide, Insert) as checkboxes
//! tagged STACKS, number rows (Song speed, Speed, Mini, Lane dim) as
//! ◀ value ▶ steppers. The focused row opens explainer cards for every one
//! of its options at once, each with a live, muted preview: a tiny notefield
//! drawn by the real engine with that option on (see [`crate::preview`]).
//! The Speed cards play a pattern whose tempo doubles and halves so X, C and
//! M visibly differ. On the Song speed and Speed rows the song's own busiest
//! part loops down the right side with its music (see [`crate::busiest`]).
//!
//! Two to four players get one column each (every row, no cards); each
//! player moves their own cursor.
//!
//! Controls: Up/Down change row (wrapping, Up from the top lands on OK);
//! Left/Right change a value (holding repeats on steppers) or move along a
//! stackable row; Start toggles a stackable option, opens Advanced, readies
//! the player on OK, and anywhere else jumps to OK. The song starts once
//! every player is ready. Back un-readies, else returns to the wheel.
//! Mouse: hover a row or option to explain it, click to pick or toggle,
//! click OK to start, right click goes back.
//!
//! Choices are saved to each player's preset when leaving (launcher menu);
//! the traditional menu keeps them per player slot until the game restarts.
//! Song speed is shared by everyone and stays on for the session: it is back
//! to 100% when players are picked again or the game restarts.

use std::cell::RefCell;

use serde_json::{json, Map, Value};
use stepcraft_chart::{load_song_file, Song};
use stepcraft_config::bindings::Action;
use stepcraft_config::mods::{
    Accel, Appearance, Effect, Hide, Insert, Modifiers, Perspective, Remove, Scroll, Turn,
    MAX_LANE_DIM, MINI_RANGE,
};
use stepcraft_config::{FailSetting, SpeedMod};
use stepcraft_gameplay::mods::transform_notes;
use stepcraft_gameplay::{ChartStyle, SpeedMod as PlaySpeed};
use stepcraft_render::{Align, Color, Frame, Rect, Renderer, TextureId};

use super::{Next, PlayRequest};
use crate::app::{Ctx, Input};
use crate::busiest::{self, Busiest};
use crate::images::{decode_file, Decode};
use crate::preview::{ModPreview, Pattern, PreviewSpec, Scratch};
use crate::theme::{self, pal, player_color, H, W};
use crate::ui::{self, Cap, Dir};

const REPEAT_DELAY: f64 = 0.40;
const REPEAT_EVERY: f64 = 0.06;

const PANEL: Rect = Rect {
    x: 64.0,
    y: 148.0,
    w: W - 128.0,
    h: H - 148.0 - 92.0,
};
const PAD_X: f32 = 22.0;
const LABEL_W: f32 = 250.0;
const GAP: f32 = 10.0;
const HEAD_H: f32 = 46.0;

const CELL: Color = Color::hex(0x121218);
const CELL_FOCUS: Color = Color::hex(0x1F1E28);
const CELL_ROW: Color = Color::hex(0x1A1A22);
const EDGE: Color = Color::hex(0x24242C);
const INK: Color = Color::hex(0x07070B);
const OK_GREEN: Color = Color::hex(0x5BE37A);
const LAVENDER: Color = Color::hex(0xC9CCF0);
const CARD_GAP: f32 = 8.0;
const CARD_TEXT: f32 = 13.5;

/// The explainer under the focused row, measured.
struct Explainer {
    cards: Vec<(String, String)>,
    /// Each card's text in lines (or the one-line explainer's, alone).
    wrapped: Vec<Vec<String>>,
    lines: usize,
    cw: f32,
    /// Preview height (0 = no previews).
    ph: f32,
    h: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Row {
    Speed,
    Fail,
    FastSlow,
    Rate,
    Remove,
    Advanced,
    Accel,
    Effect,
    Mini,
    Appearance,
    Hide,
    Turn,
    Insert,
    Holds,
    Scroll,
    Perspective,
    NoteSkin,
    LaneDim,
    Ok,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    /// ◀ value ▶.
    Stepper,
    /// Pick one option.
    One,
    /// Stackable checkboxes.
    Many,
    /// The Advanced row.
    Toggle,
    Ok,
}

const ADVANCED: [Row; 12] = [
    Row::Accel,
    Row::Effect,
    Row::Mini,
    Row::Appearance,
    Row::Hide,
    Row::Turn,
    Row::Insert,
    Row::Holds,
    Row::Scroll,
    Row::Perspective,
    Row::NoteSkin,
    Row::LaneDim,
];

/// Every row, in the 2-4 player order.
const ALL_ROWS: [Row; 18] = [
    Row::Rate,
    Row::Speed,
    Row::Accel,
    Row::Effect,
    Row::Mini,
    Row::Appearance,
    Row::Hide,
    Row::Turn,
    Row::Remove,
    Row::Insert,
    Row::Holds,
    Row::Scroll,
    Row::Perspective,
    Row::NoteSkin,
    Row::LaneDim,
    Row::Fail,
    Row::FastSlow,
    Row::Ok,
];

impl Row {
    fn kind(self) -> Kind {
        match self {
            Row::Speed | Row::Rate | Row::Mini | Row::LaneDim => Kind::Stepper,
            Row::Remove | Row::Effect | Row::Appearance | Row::Hide | Row::Insert => Kind::Many,
            Row::Advanced => Kind::Toggle,
            Row::Ok => Kind::Ok,
            _ => Kind::One,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Row::Speed => "Speed",
            Row::Fail => "When you fail",
            Row::FastSlow => "FAST / SLOW",
            Row::Rate => "Song speed",
            Row::Remove => "Remove",
            Row::Advanced => "Advanced",
            Row::Accel => "Accel",
            Row::Effect => "Effect",
            Row::Mini => "Mini",
            Row::Appearance => "Appearance",
            Row::Hide => "Hide",
            Row::Turn => "Turn",
            Row::Insert => "Insert",
            Row::Holds => "Holds",
            Row::Scroll => "Scroll",
            Row::Perspective => "Perspective",
            Row::NoteSkin => "Noteskin",
            Row::LaneDim => "Lane dim",
            Row::Ok => "OK",
        }
    }

    /// What the row does (the help line and the card-less explainer).
    fn about(self) -> &'static str {
        match self {
            Row::Speed => "C keeps arrow speed constant through tempo changes. X multiplies the song BPM. M sets the fastest the arrows will go.",
            Row::Fail => "What happens when your life runs out.",
            Row::FastSlow => "Says whether each step was early or late, and by how much.",
            Row::Rate => "Slows the song down to practice it, or speeds it up. The pitch stays the same, and so does your arrow speed (except X). Everyone plays at the same speed. It goes back to 100% next session.",
            Row::Remove => "Takes notes out of the chart.",
            Row::Advanced => "More ways to change the arrows and the screen. Open it with Start.",
            Row::Accel => "Changes how arrows speed up or slow down as they rise.",
            Row::Effect => "Moves, spins and bends the arrows and columns.",
            Row::Mini => "Shrinks the playfield (negative numbers grow it).",
            Row::Appearance => "Hides arrows on part of their way up.",
            Row::Hide => "Turns off parts of the screen.",
            Row::Turn => "Rearranges the steps.",
            Row::Insert => "Adds notes to the chart.",
            Row::Holds => "Turns holds into rolls.",
            Row::Scroll => "Changes which way arrows travel.",
            Row::Perspective => "Tilts the playfield.",
            Row::NoteSkin => "Arrow style.",
            Row::LaneDim => "Darkens the background behind your lanes.",
            Row::Ok => "Start here when you're ready. The song starts once everyone is ready.",
        }
    }

    /// The preview loop that shows this row's options best.
    fn pattern(self) -> Pattern {
        match self {
            Row::Speed => Pattern::Tempo,
            Row::Remove => Pattern::Busy,
            Row::Insert => Pattern::Sparse,
            Row::Holds => Pattern::Holds,
            _ => Pattern::Stream,
        }
    }
}

/// One option's explainer text.
fn option_about(row: Row, label: &str) -> &'static str {
    match (row, label) {
        (Row::FastSlow, "Off") => "Only the judgment.",
        (Row::FastSlow, "On") => "FAST on the right when you step early, SLOW on the left when late. The further out, the further off the beat.",
        (Row::Fail, "Drop level") => {
            "Switch to the next easier chart and keep going (once a song, not near the end). Still counts as a fail."
        }
        (Row::Fail, "Slow down 20%") => {
            "The song slows down and you get half your life back, again if you still struggle. Not a fail; scored as an easier song."
        }
        (Row::Fail, "Immediately") => {
            "The song stops the moment your life runs out, like the arcade."
        }
        (Row::Fail, "At end of song") => {
            "Keep playing to the end even at zero life; the result shows a fail."
        }
        (Row::Fail, "Off") => "Never fail: play to the end and it counts as a pass.",
        (Row::Remove, "Little") => "Keeps only the main beats (quarter and eighth notes).",
        (Row::Remove, "No Jumps") => "Two-arrow jumps become single steps.",
        (Row::Remove, "No Hands") => "Removes three- and four-arrow hands.",
        (Row::Remove, "No Quads") => "Removes four-arrow quads.",
        (Row::Remove, "No Holds") => "Holds become plain taps.",
        (Row::Remove, "No Rolls") => "Rolls become plain taps.",
        (Row::Remove, "No Mines") => "Takes out all mines.",
        (Row::Remove, "No Stretch") => "Removes wide stretch jumps across both pads.",
        (Row::Accel, "Normal") => "No change.",
        (Row::Accel, "Boost") => "Arrows speed up as they near the receptors.",
        (Row::Accel, "Brake") => "Arrows slow down as they near the receptors.",
        (Row::Accel, "Wave") => "Arrows surge and slow in waves.",
        (Row::Accel, "Expand") => "Arrow speed swells and shrinks over time.",
        (Row::Accel, "Boomerang") => "Arrows rise past the receptors, then come back down.",
        (Row::Effect, "Drunk") => "Columns sway side to side.",
        (Row::Effect, "Dizzy") => "Arrows spin as they rise.",
        (Row::Effect, "Confusion") => "The receptors spin too.",
        (Row::Effect, "Tiny") => "Arrows shrink.",
        (Row::Effect, "Flip") => "Columns mirrored left to right.",
        (Row::Effect, "Invert") => "Left swaps with Down, Up with Right.",
        (Row::Effect, "Tornado") => "Columns weave across each other.",
        (Row::Effect, "Tipsy") => "Arrows bob up and down with the beat.",
        (Row::Effect, "Bumpy") => "Arrows bob toward and away from you.",
        (Row::Effect, "Beat") => "Arrows pulse sideways on each beat.",
        (Row::Appearance, "Hidden") => {
            "Arrows vanish just before the receptors, so you read ahead."
        }
        (Row::Appearance, "Sudden") => "Arrows appear late, close to the receptors.",
        (Row::Appearance, "Stealth") => "Arrows are invisible. Pure memory and rhythm.",
        (Row::Appearance, "Blink") => "Arrows flash on and off.",
        (Row::Appearance, "R.Vanish") => {
            "Arrows vanish mid-screen, then reappear near the receptors."
        }
        (Row::Hide, "Dark") => "Hides the receptor arrows.",
        (Row::Hide, "Blind") => "Hides the judgment and combo text.",
        (Row::Hide, "Cover") => "Blacks out the background and visualizer behind your lanes.",
        (Row::Turn, "Off") => "Steps as written.",
        (Row::Turn, "Mirror") => "Flips the chart: left and right, up and down.",
        (Row::Turn, "Left") => "Rotates the chart a quarter turn left.",
        (Row::Turn, "Right") => "Rotates the chart a quarter turn right.",
        (Row::Turn, "Shuffle") => "Swaps columns in a random but fixed way.",
        (Row::Turn, "Soft Shuffle") => "A gentler shuffle that keeps the chart's feel.",
        (Row::Turn, "Super Shuffle") => "Every note goes to a random column. Unpredictable.",
        (Row::Insert, "Wide") => "Adds jumps on the beat.",
        (Row::Insert, "Big") => "Adds notes between beats.",
        (Row::Insert, "Quick") => "Adds fast in-between notes.",
        (Row::Insert, "BMRize") => "Big and Quick together.",
        (Row::Insert, "Skippy") => "Adds quick grace notes before steps.",
        (Row::Insert, "Echo") => "Repeats steps half a beat later.",
        (Row::Insert, "Stomp") => "Turns single steps into jumps.",
        (Row::Insert, "Mines") => "Adds mines between steps.",
        (Row::Insert, "Planted") => "Adds holds you keep pressed while stepping.",
        (Row::Insert, "Floored") => "Like Planted, with more holds.",
        (Row::Insert, "Twister") => "Adds holds that force crossovers.",
        (Row::Holds, "Normal") => "Holds stay holds.",
        (Row::Holds, "Holds to rolls") => "Holds become rolls you tap repeatedly.",
        (Row::Scroll, "Standard") => "Arrows travel up the screen.",
        (Row::Scroll, "Reverse") => "Arrows travel down, receptors at the bottom.",
        (Row::Scroll, "Split") => "Left two columns go up, right two go down.",
        (Row::Scroll, "Alternate") => "Every other column scrolls the other way.",
        (Row::Scroll, "Cross") => "The middle columns reverse.",
        (Row::Scroll, "Centered") => "Receptors sit in the middle of the screen.",
        (Row::Perspective, "Overhead") => "Flat, straight-on view. Easiest to read.",
        (Row::Perspective, "Hallway") => "Tilted back, like looking down a hallway.",
        (Row::Perspective, "Distant") => "Tilted the other way, the far arrows bigger.",
        (Row::Perspective, "Incoming") => "Tilted and skewed toward you.",
        (Row::Perspective, "Space") => "Tilted back and skewed toward the middle.",
        _ => "",
    }
}

/// The three speed types under the Speed row.
const SPEED_TYPES: [(&str, &str, &str, &str); 3] = [
    (
        "X",
        "Multiplier",
        "1.5X",
        "Song BPM times the number. Arrows speed up and slow down with the music, as the step designer meant.",
    ),
    (
        "C",
        "Constant",
        "C300",
        "Arrows always move at the same speed, even when the tempo changes. The easiest to read. C150 is a friendly start.",
    ),
    (
        "M",
        "Max",
        "M300",
        "Like X, picked so the fastest part of the song scrolls at this speed. Slower parts still slow down.",
    ),
];

/// One player's choices.
#[derive(Debug, Clone, PartialEq)]
struct Pick {
    speed: SpeedMod,
    fail: FailSetting,
    fast_slow: bool,
    mods: Modifiers,
    noteskin: Option<String>,
}

#[derive(Debug, Clone, Copy)]
struct Repeat {
    action: Action,
    next: f64,
}

#[derive(Debug, Clone, Copy, Default)]
struct Cursor {
    /// Index into [`ModifiersScreen::rows`].
    row: usize,
    /// Option under the cursor on a stackable row (and the hovered card).
    opt: usize,
    ready: bool,
    repeat: Option<Repeat>,
}

/// Something the mouse can hit, recorded while drawing.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Hit {
    Chip {
        row: usize,
        opt: usize,
    },
    Card {
        row: usize,
        opt: usize,
    },
    Step {
        row: usize,
        dir: i32,
    },
    Cell {
        row: usize,
        player: usize,
    },
    Toggle {
        row: usize,
    },
    /// The explainer covers whatever is beneath it.
    Cover,
}

/// One explainer card's live preview.
struct CardPreview {
    preview: ModPreview,
    skin: String,
    dark: bool,
}

pub struct ModifiersScreen {
    request: PlayRequest,
    players: usize,
    picks: Vec<Pick>,
    /// Song speed, one for everyone ([`Ctx::song_speed`]).
    song_speed: f64,
    /// The picks as they were when the screen opened (save only changes).
    original: Vec<Pick>,
    cursors: [Cursor; 4],
    advanced: bool,
    traditional: bool,
    /// Note skins to pick from: (name, label).
    skins: Vec<(String, String)>,
    /// Remove options for this chart (No Stretch only on doubles).
    removes: Vec<Remove>,
    /// Previews for P1's focused row (one player only), and what they were
    /// built for.
    previews: Vec<CardPreview>,
    preview_key: Option<(Row, SpeedMod, String)>,
    scratch: RefCell<Scratch>,
    /// The song's steps, for its busiest part.
    simfile: Option<Song>,
    busiest: Busiest,
    hits: RefCell<Vec<(Rect, Hit)>>,
    banner: Option<(TextureId, [u32; 2])>,
}

/// Speeds Left/Right step through: 0.25X-8X in 0.25 steps, then C100-C1000
/// in 50s, then M100-M1000 in 50s. A speed between steps (typed in a file or
/// by MCP) moves to the next one in the direction pressed.
pub fn step_speed(cur: SpeedMod, dir: i32) -> SpeedMod {
    let list: Vec<SpeedMod> = (1..=32)
        .map(|i| SpeedMod::X(i as f32 * 0.25))
        .chain((2..=20).map(|i| SpeedMod::C(i * 50)))
        .chain((2..=20).map(|i| SpeedMod::M(i * 50)))
        .collect();
    let key = |s: &SpeedMod| match *s {
        SpeedMod::X(x) => x as f64,
        SpeedMod::C(c) => 1000.0 + f64::from(c),
        SpeedMod::M(m) => 3000.0 + f64::from(m),
    };
    let k = key(&cur);
    let i = if dir > 0 {
        list.iter().position(|s| key(s) > k + 1e-6)
    } else {
        list.iter().rposition(|s| key(s) < k - 1e-6)
    };
    i.map_or(cur, |i| list[i])
}

fn wrap_step(i: usize, n: usize, dir: i32) -> usize {
    if n == 0 {
        return 0;
    }
    (i as i32 + dir).rem_euclid(n as i32) as usize
}

impl ModifiersScreen {
    pub fn new(ctx: &mut Ctx, renderer: &mut Renderer, request: PlayRequest) -> Self {
        let session = ctx.session.clone();
        let players = session.as_ref().map_or(1, |s| s.presets.len()).clamp(1, 4);
        let traditional = session.as_ref().is_some_and(|s| s.traditional);
        let fast_slow = ctx.store.settings().video.fast_slow;
        let picks: Vec<Pick> = (0..players)
            .map(|p| {
                let preset = session
                    .as_ref()
                    .and_then(|s| s.presets.get(p))
                    .cloned()
                    .unwrap_or_else(stepcraft_config::Launchers::fallback_default);
                Pick {
                    speed: preset.speed_mod,
                    fail: preset.fail,
                    fast_slow: preset.fast_slow.unwrap_or(fast_slow),
                    noteskin: session
                        .as_ref()
                        .and_then(|s| s.noteskin(p))
                        .map(str::to_string)
                        .or(preset.noteskin.clone()),
                    mods: preset.mods,
                }
            })
            .collect();
        let skins = ctx
            .store
            .noteskins()
            .into_iter()
            .map(|k| (k.name, k.label))
            .collect();
        let meta = ctx.library.songs.get(request.song);
        let doubles = meta.is_some_and(|m| {
            let idx = request.charts.first().copied();
            m.summary
                .charts
                .iter()
                .any(|c| Some(c.index) == idx && c.style == ChartStyle::Double)
        });
        let removes = Remove::ALL
            .iter()
            .copied()
            .filter(|r| doubles || *r != Remove::NoStretch)
            .collect();
        let banner = meta.and_then(|m| m.banner.as_deref()).and_then(|p| {
            match decode_file(
                p,
                Decode::Fit {
                    max_w: 600,
                    max_h: 188,
                },
            ) {
                Ok(img) => {
                    let size = [img.width, img.height];
                    Some((renderer.create_texture(&img), size))
                }
                Err(e) => {
                    log::debug!("modifiers banner: {e:#}");
                    None
                }
            }
        });
        let simfile = meta.and_then(|m| match load_song_file(&m.file) {
            Ok(mut song) => {
                crate::timing::correct(&ctx.timing, m, &mut song);
                Some(song)
            }
            Err(e) => {
                log::warn!("modifiers: {}: {e}", m.file.display());
                None
            }
        });
        let mut s = ModifiersScreen {
            request,
            players,
            original: picks.clone(),
            picks,
            song_speed: ctx.song_speed,
            cursors: [Cursor::default(); 4],
            advanced: false,
            traditional,
            skins,
            removes,
            previews: Vec::new(),
            preview_key: None,
            scratch: RefCell::new(Scratch::default()),
            simfile,
            busiest: Busiest::default(),
            hits: RefCell::new(Vec::new()),
            banner,
        };
        for p in 0..players {
            s.cursors[p].opt = s.selected(Row::Speed, p);
        }
        s.sync_previews(ctx);
        s.sync_busiest(ctx);
        s
    }

    /// Frees the banner.
    pub fn leave(&mut self, renderer: &mut Renderer) {
        if let Some((t, _)) = self.banner.take() {
            renderer.free_texture(t);
        }
    }

    fn solo(&self) -> bool {
        self.players == 1
    }

    /// The rows on screen, top to bottom.
    fn rows(&self) -> Vec<Row> {
        if !self.solo() {
            return ALL_ROWS.to_vec();
        }
        let mut v = vec![
            Row::Rate,
            Row::Speed,
            Row::Fail,
            Row::FastSlow,
            Row::Remove,
            Row::Advanced,
        ];
        if self.advanced {
            v.extend(ADVANCED);
        }
        v.push(Row::Ok);
        v
    }

    fn skin_of(&self, ctx: &Ctx, p: usize) -> String {
        self.picks[p].noteskin.clone().unwrap_or_else(|| {
            ctx.store
                .settings()
                .gameplay
                .noteskin_for(p as u8 + 1)
                .to_string()
        })
    }

    fn skin_label(&self, name: &str) -> String {
        self.skins
            .iter()
            .find(|(n, _)| n.eq_ignore_ascii_case(name))
            .map_or_else(|| name.to_string(), |(_, l)| l.clone())
    }

    /// Option labels of a pick-one or stackable row.
    fn options(&self, row: Row) -> Vec<String> {
        fn labels<T: Copy>(all: &[T], f: impl Fn(T) -> &'static str) -> Vec<String> {
            all.iter().map(|v| f(*v).to_string()).collect()
        }
        match row {
            Row::Fail => FailSetting::ALL.iter().map(|f| f.label().into()).collect(),
            Row::FastSlow => vec!["Off".into(), "On".into()],
            Row::Remove => labels(&self.removes, Remove::label),
            Row::Accel => labels(Accel::ALL, Accel::label),
            Row::Effect => labels(Effect::ALL, Effect::label),
            Row::Appearance => labels(Appearance::ALL, Appearance::label),
            Row::Hide => labels(Hide::ALL, Hide::label),
            Row::Turn => labels(Turn::ALL, Turn::label),
            Row::Insert => labels(Insert::ALL, Insert::label),
            Row::Holds => vec!["Normal".into(), "Holds to rolls".into()],
            Row::Scroll => labels(Scroll::ALL, Scroll::label),
            Row::Perspective => labels(Perspective::ALL, Perspective::label),
            Row::NoteSkin => self.skins.iter().map(|(_, l)| l.clone()).collect(),
            _ => Vec::new(),
        }
    }

    /// The picked option of a pick-one row.
    fn selected(&self, row: Row, p: usize) -> usize {
        let pk = &self.picks[p];
        let at = |pos: Option<usize>| pos.unwrap_or(0);
        match row {
            Row::Fail => at(FailSetting::ALL.iter().position(|v| *v == pk.fail)),
            Row::FastSlow => usize::from(pk.fast_slow),
            Row::Accel => at(Accel::ALL.iter().position(|v| *v == pk.mods.accel)),
            Row::Turn => at(Turn::ALL.iter().position(|v| *v == pk.mods.turn)),
            Row::Holds => usize::from(pk.mods.holds_to_rolls),
            Row::Scroll => at(Scroll::ALL.iter().position(|v| *v == pk.mods.scroll)),
            Row::Perspective => at(Perspective::ALL
                .iter()
                .position(|v| *v == pk.mods.perspective)),
            Row::NoteSkin => {
                let cur = pk.noteskin.clone().unwrap_or_default();
                at(self
                    .skins
                    .iter()
                    .position(|(n, _)| n.eq_ignore_ascii_case(&cur)))
            }
            _ => 0,
        }
    }

    /// The NoteSkin row's selection needs the Settings fallback.
    fn selected_ctx(&self, ctx: &Ctx, row: Row, p: usize) -> usize {
        if row == Row::NoteSkin {
            let cur = self.skin_of(ctx, p);
            return self
                .skins
                .iter()
                .position(|(n, _)| n.eq_ignore_ascii_case(&cur))
                .unwrap_or(0);
        }
        self.selected(row, p)
    }

    fn set_one(&mut self, row: Row, p: usize, i: usize) {
        let pk = &mut self.picks[p];
        match row {
            Row::Fail => pk.fail = FailSetting::ALL[i.min(FailSetting::ALL.len() - 1)],
            Row::FastSlow => pk.fast_slow = i == 1,
            Row::Accel => pk.mods.accel = Accel::ALL[i.min(Accel::ALL.len() - 1)],
            Row::Turn => pk.mods.turn = Turn::ALL[i.min(Turn::ALL.len() - 1)],
            Row::Holds => pk.mods.holds_to_rolls = i == 1,
            Row::Scroll => pk.mods.scroll = Scroll::ALL[i.min(Scroll::ALL.len() - 1)],
            Row::Perspective => {
                pk.mods.perspective = Perspective::ALL[i.min(Perspective::ALL.len() - 1)]
            }
            Row::NoteSkin => {
                if let Some((n, _)) = self.skins.get(i) {
                    pk.noteskin = Some(n.clone());
                }
            }
            _ => {}
        }
    }

    fn is_on(&self, row: Row, p: usize, i: usize) -> bool {
        let m = &self.picks[p].mods;
        match row {
            Row::Remove => self.removes.get(i).is_some_and(|v| m.remove.contains(v)),
            Row::Effect => Effect::ALL.get(i).is_some_and(|v| m.effects.contains(v)),
            Row::Appearance => Appearance::ALL
                .get(i)
                .is_some_and(|v| m.appearance.contains(v)),
            Row::Hide => Hide::ALL.get(i).is_some_and(|v| m.hide.contains(v)),
            Row::Insert => Insert::ALL.get(i).is_some_and(|v| m.insert.contains(v)),
            _ => false,
        }
    }

    fn toggle(&mut self, row: Row, p: usize, i: usize) {
        fn flip<T: Ord + Copy>(set: &mut std::collections::BTreeSet<T>, v: Option<&T>) {
            if let Some(v) = v {
                if !set.remove(v) {
                    set.insert(*v);
                }
            }
        }
        let removes = self.removes.clone();
        let m = &mut self.picks[p].mods;
        match row {
            Row::Remove => flip(&mut m.remove, removes.get(i)),
            Row::Effect => flip(&mut m.effects, Effect::ALL.get(i)),
            Row::Appearance => flip(&mut m.appearance, Appearance::ALL.get(i)),
            Row::Hide => flip(&mut m.hide, Hide::ALL.get(i)),
            Row::Insert => flip(&mut m.insert, Insert::ALL.get(i)),
            _ => {}
        }
    }

    /// A stepper's value as shown.
    fn step_value(&self, row: Row, p: usize) -> String {
        let pk = &self.picks[p];
        match row {
            Row::Speed => pk.speed.to_string(),
            Row::Rate => crate::speed::label(self.song_speed),
            Row::Mini => format!("{}%", pk.mods.mini),
            Row::LaneDim => format!("{}%", pk.mods.lane_dim),
            _ => String::new(),
        }
    }

    fn step(&mut self, row: Row, p: usize, dir: i32) {
        match row {
            Row::Speed => self.picks[p].speed = step_speed(self.picks[p].speed, dir),
            Row::Rate => self.song_speed = crate::speed::step(self.song_speed, dir),
            Row::Mini => {
                let m = &mut self.picks[p].mods.mini;
                *m = (*m + dir * 5).clamp(*MINI_RANGE.start(), *MINI_RANGE.end());
            }
            Row::LaneDim => {
                let m = &mut self.picks[p].mods.lane_dim;
                *m = (i32::from(*m) + dir * 5).clamp(0, i32::from(MAX_LANE_DIM)) as u8;
            }
            _ => {}
        }
    }

    /// One-line value for a player's cell (2-4 players).
    fn cell_value(&self, ctx: &Ctx, row: Row, p: usize) -> String {
        let c = &self.cursors[p];
        match row.kind() {
            Kind::Stepper => self.step_value(row, p),
            Kind::One => {
                let opts = self.options(row);
                let i = self.selected_ctx(ctx, row, p);
                opts.get(i).cloned().unwrap_or_default()
            }
            Kind::Many => {
                let opts = self.options(row);
                let rows = self.rows();
                if rows.get(c.row) == Some(&row) && !c.ready {
                    let o = opts.get(c.opt).cloned().unwrap_or_default();
                    if self.is_on(row, p, c.opt) {
                        format!("{o}  \u{2713}")
                    } else {
                        o
                    }
                } else {
                    let on: Vec<String> = (0..opts.len())
                        .filter(|i| self.is_on(row, p, *i))
                        .map(|i| opts[i].clone())
                        .collect();
                    if on.is_empty() {
                        "Off".into()
                    } else {
                        on.join(", ")
                    }
                }
            }
            Kind::Ok => {
                if c.ready {
                    "READY \u{2713}".into()
                } else {
                    "OK".into()
                }
            }
            Kind::Toggle => String::new(),
        }
    }

    // ---- state changes ---------------------------------------------------

    /// Puts player `p`'s cursor on row `i`, with the option cursor on the
    /// picked option (pick-one rows) or the first one.
    fn focus(&mut self, ctx: &Ctx, p: usize, i: usize) {
        let rows = self.rows();
        let i = i.min(rows.len() - 1);
        if self.cursors[p].row != i {
            let row = rows[i];
            self.cursors[p].row = i;
            self.cursors[p].opt = match row.kind() {
                Kind::One => self.selected_ctx(ctx, row, p),
                _ => 0,
            };
        }
        self.cursors[p].ready = false;
    }

    fn ok_index(&self) -> usize {
        self.rows().len() - 1
    }

    fn all_ready(&self) -> bool {
        self.cursors.iter().take(self.players).all(|c| c.ready)
    }

    /// Pushes the picks into the session (gameplay reads it).
    fn apply(&self, ctx: &mut Ctx) {
        ctx.song_speed = self.song_speed;
        // The same as in Settings isn't a choice of its own.
        let usual = ctx.store.settings().video.fast_slow;
        let own = |on: bool| (on != usual).then_some(on);
        if self.traditional {
            for (p, pk) in self.picks.iter().enumerate() {
                let o = &mut ctx.player_options[p.min(3)];
                o.speed = Some(pk.speed);
                o.fail = Some(pk.fail);
                o.fast_slow = own(pk.fast_slow);
                o.noteskin = pk.noteskin.clone();
                o.mods = pk.mods.clone();
            }
            if let Some(mode) = ctx.session.as_ref().map(|s| s.mode) {
                ctx.session = Some(ctx.traditional_session(mode));
            }
            return;
        }
        if let Some(s) = ctx.session.as_mut() {
            for (p, pk) in self.picks.iter().enumerate() {
                if let Some(l) = s.presets.get_mut(p) {
                    l.speed_mod = pk.speed;
                    l.fail = pk.fail;
                    l.fast_slow = own(pk.fast_slow);
                    l.mods = pk.mods.clone();
                    l.noteskin = pk.noteskin.clone();
                }
            }
        }
        for p in 0..self.picks.len() {
            ctx.keep_guest(p);
        }
    }

    /// Saves changed picks to each player's preset (launcher menu). A preset
    /// two players share keeps the first player's choices.
    fn save(&self, ctx: &mut Ctx) {
        if self.traditional {
            return;
        }
        let Some(session) = ctx.session.clone() else {
            return;
        };
        let mut done: Vec<(&str, stepcraft_config::PlayStyle)> = Vec::new();
        for (p, pk) in self.picks.iter().enumerate() {
            let Some(l) = session.presets.get(p) else {
                continue;
            };
            // Kept by `apply`, until the game closes.
            let who = (l.name.as_str(), l.play_style);
            if l.guest() || done.contains(&who) {
                continue;
            }
            done.push(who);
            if &self.original[p] == pk {
                continue;
            }
            let mut patch = Map::new();
            // Saved to the side they play on.
            patch.insert("play_style".into(), json!(l.play_style.key()));
            patch.insert("speed_mod".into(), json!(pk.speed.to_string()));
            patch.insert("fail".into(), json!(pk.fail.key()));
            let usual = ctx.store.settings().video.fast_slow;
            let own = (pk.fast_slow != usual).then_some(pk.fast_slow);
            patch.insert("fast_slow".into(), json!(own));
            patch.insert("mods".into(), json!(pk.mods.to_list()));
            patch.insert(
                "noteskin".into(),
                pk.noteskin.clone().map_or(Value::Null, Value::from),
            );
            match ctx.store.launcher_update(&l.name, &patch) {
                Ok(_) => {
                    log::info!("modifiers saved to preset {:?}", l.name);
                    ctx.launchers_changed = true;
                }
                Err(e) => log::warn!("modifiers: couldn't save preset {:?}: {e}", l.name),
            }
        }
    }

    fn leave_to(&mut self, ctx: &mut Ctx, next: Next) -> Next {
        self.busiest.hide(ctx);
        self.apply(ctx);
        self.save(ctx);
        next
    }

    fn play(&mut self, ctx: &mut Ctx) -> Next {
        self.leave_to(ctx, Next::Play(self.request.clone()))
    }

    /// Start pressed by player `p`.
    fn start(&mut self, ctx: &mut Ctx, p: usize) -> Next {
        let rows = self.rows();
        let c = self.cursors[p];
        let row = rows[c.row.min(rows.len() - 1)];
        match row.kind() {
            Kind::Many => {
                self.toggle(row, p, c.opt);
                self.apply(ctx);
            }
            Kind::Toggle => {
                self.advanced = !self.advanced;
            }
            Kind::Ok => {
                self.cursors[p].ready = true;
                if self.all_ready() {
                    return self.play(ctx);
                }
            }
            Kind::One | Kind::Stepper => {
                let ok = self.ok_index();
                self.focus(ctx, p, ok);
            }
        }
        Next::Stay
    }

    /// Left/Right by player `p` (`dir` -1 / 1).
    fn side(&mut self, ctx: &mut Ctx, p: usize, dir: i32) {
        let rows = self.rows();
        let c = self.cursors[p];
        let row = rows[c.row.min(rows.len() - 1)];
        match row.kind() {
            Kind::Stepper => self.step(row, p, dir),
            Kind::One => {
                let n = self.options(row).len();
                let i = wrap_step(self.selected_ctx(ctx, row, p), n, dir);
                self.set_one(row, p, i);
                self.cursors[p].opt = i;
            }
            Kind::Many => {
                let n = self.options(row).len();
                self.cursors[p].opt = wrap_step(c.opt, n, dir);
            }
            Kind::Toggle | Kind::Ok => return,
        }
        self.cursors[p].ready = false;
        self.apply(ctx);
    }

    pub fn update(&mut self, ctx: &mut Ctx, inputs: &[Input]) -> Next {
        for i in inputs {
            let p = usize::from(i.player.max(1)) - 1;
            if p >= self.players {
                continue;
            }
            if !i.pressed {
                if self.cursors[p].repeat.is_some_and(|r| r.action == i.action) {
                    self.cursors[p].repeat = None;
                }
                continue;
            }
            let n = self.rows().len();
            match i.action {
                Action::Start => {
                    let next = self.start(ctx, p);
                    if !matches!(next, Next::Stay) {
                        return next;
                    }
                }
                Action::Back => {
                    if self.cursors[p].ready {
                        self.cursors[p].ready = false;
                    } else {
                        return self.leave_to(ctx, Next::Wheel);
                    }
                }
                Action::Up => {
                    let r = wrap_step(self.cursors[p].row, n, -1);
                    self.focus(ctx, p, r);
                }
                Action::Down => {
                    let r = wrap_step(self.cursors[p].row, n, 1);
                    self.focus(ctx, p, r);
                }
                Action::Left | Action::Right => {
                    let dir = if i.action == Action::Left { -1 } else { 1 };
                    self.side(ctx, p, dir);
                    let rows = self.rows();
                    if rows[self.cursors[p].row].kind() == Kind::Stepper {
                        self.cursors[p].repeat = Some(Repeat {
                            action: i.action,
                            next: i.time + REPEAT_DELAY,
                        });
                    }
                }
                _ => {}
            }
        }
        for p in 0..self.players {
            if let Some(r) = self.cursors[p].repeat {
                if ctx.now >= r.next {
                    let dir = if r.action == Action::Left { -1 } else { 1 };
                    self.side(ctx, p, dir);
                    self.cursors[p].repeat = Some(Repeat {
                        next: r.next + REPEAT_EVERY,
                        ..r
                    });
                }
            }
        }
        let next = self.update_mouse(ctx);
        if !matches!(next, Next::Stay) {
            return next;
        }
        self.sync_previews(ctx);
        self.sync_busiest(ctx);
        for c in &mut self.previews {
            c.preview.update(ctx.now);
        }
        next
    }

    fn update_mouse(&mut self, ctx: &mut Ctx) -> Next {
        if ctx.pointer.take_right_click() {
            return self.leave_to(ctx, Next::Wheel);
        }
        let hit_at = |hits: &[(Rect, Hit)], pt: [f32; 2]| {
            hits.iter()
                .rev()
                .find(|(r, _)| r.contains(pt))
                .map(|(_, h)| *h)
        };
        if ctx.pointer.moved {
            if let Some(pos) = ctx.pointer.pos {
                let h = hit_at(&self.hits.borrow(), pos);
                match h {
                    Some(Hit::Chip { row, opt }) => {
                        self.focus(ctx, 0, row);
                        self.cursors[0].opt = opt;
                    }
                    Some(Hit::Card { opt, .. }) => self.cursors[0].opt = opt,
                    Some(Hit::Step { row, .. }) | Some(Hit::Toggle { row }) => {
                        self.focus(ctx, 0, row)
                    }
                    Some(Hit::Cell { row, player: 0 }) => self.focus(ctx, 0, row),
                    _ => {}
                }
            }
        }
        let Some((pt, held)) = ctx.pointer.take_press() else {
            return Next::Stay;
        };
        let h = hit_at(&self.hits.borrow(), pt);
        let rows = self.rows();
        // A held click repeats only on the ◀ ▶ steppers.
        if held && !matches!(h, Some(Hit::Step { .. })) {
            return Next::Stay;
        }
        match h {
            Some(Hit::Chip { row, opt }) | Some(Hit::Card { row, opt }) => {
                self.focus(ctx, 0, row);
                let r = rows[row];
                match r.kind() {
                    Kind::Many => self.toggle(r, 0, opt),
                    _ => self.set_one(r, 0, opt),
                }
                self.cursors[0].opt = opt;
                self.apply(ctx);
            }
            Some(Hit::Step { row, dir }) => {
                self.focus(ctx, 0, row);
                self.step(rows[row], 0, dir);
                self.apply(ctx);
            }
            Some(Hit::Toggle { row }) => {
                self.focus(ctx, 0, row);
                self.advanced = !self.advanced;
            }
            Some(Hit::Cell { row, player: 0 }) => {
                self.focus(ctx, 0, row);
                match rows[row].kind() {
                    Kind::Ok => return self.start(ctx, 0),
                    Kind::Many => {
                        let opt = self.cursors[0].opt;
                        self.toggle(rows[row], 0, opt);
                        self.apply(ctx);
                    }
                    _ => self.side(ctx, 0, 1),
                }
            }
            _ => {}
        }
        Next::Stay
    }

    /// Rebuilds the explainer previews when P1's focused row (or speed or
    /// skin) changed. One player only.
    fn sync_previews(&mut self, ctx: &Ctx) {
        if !self.solo() {
            self.previews.clear();
            return;
        }
        let rows = self.rows();
        let row = rows[self.cursors[0].row.min(rows.len() - 1)];
        let skin = self.skin_of(ctx, 0);
        let key = (row, self.picks[0].speed, skin.clone());
        if self.preview_key.as_ref() == Some(&key) {
            return;
        }
        self.preview_key = Some(key);
        self.previews.clear();
        let speed: PlaySpeed = self.picks[0]
            .speed
            .to_string()
            .parse()
            .unwrap_or(PlaySpeed::C(300.0));
        let card = |mods: Modifiers, speed: PlaySpeed, skin: String, dark: bool| CardPreview {
            preview: ModPreview::new(
                PreviewSpec {
                    pattern: row.pattern(),
                    mods,
                    speed,
                },
                ctx.now,
            ),
            skin,
            dark,
        };
        let plain = Modifiers::default;
        match row {
            Row::Speed => {
                for (_, _, value, _) in SPEED_TYPES {
                    let sp: PlaySpeed = value.parse().unwrap_or(PlaySpeed::C(300.0));
                    self.previews.push(card(plain(), sp, skin.clone(), false));
                }
            }
            Row::NoteSkin => {
                for (name, _) in &self.skins {
                    self.previews
                        .push(card(plain(), speed, name.clone(), false));
                }
            }
            Row::Hide => {
                for h in Hide::ALL {
                    self.previews
                        .push(card(plain(), speed, skin.clone(), *h == Hide::Dark));
                }
            }
            Row::Remove => {
                for r in self.removes.clone() {
                    let mut m = plain();
                    m.remove.insert(r);
                    self.previews.push(card(m, speed, skin.clone(), false));
                }
            }
            Row::Insert => {
                for v in Insert::ALL {
                    let mut m = plain();
                    m.insert.insert(*v);
                    self.previews.push(card(m, speed, skin.clone(), false));
                }
            }
            Row::Effect => {
                for v in Effect::ALL {
                    let mut m = plain();
                    m.effects.insert(*v);
                    self.previews.push(card(m, speed, skin.clone(), false));
                }
            }
            Row::Appearance => {
                for v in Appearance::ALL {
                    let mut m = plain();
                    m.appearance.insert(*v);
                    self.previews.push(card(m, speed, skin.clone(), false));
                }
            }
            Row::Accel | Row::Turn | Row::Holds | Row::Scroll | Row::Perspective => {
                for i in 0..self.options(row).len() {
                    let mut m = plain();
                    match row {
                        Row::Accel => m.accel = Accel::ALL[i],
                        Row::Turn => m.turn = Turn::ALL[i],
                        Row::Holds => m.holds_to_rolls = i == 1,
                        Row::Scroll => m.scroll = Scroll::ALL[i],
                        _ => m.perspective = Perspective::ALL[i],
                    }
                    self.previews.push(card(m, speed, skin.clone(), false));
                }
            }
            _ => {}
        }
    }

    /// The song's busiest part plays while someone is on a speed row: Song
    /// speed, or alone (when there is room to see the steps) Speed too.
    fn sync_busiest(&mut self, ctx: &Ctx) {
        let rows = self.rows();
        let on = self.cursors.iter().take(self.players).any(|c| {
            let row = rows[c.row.min(rows.len() - 1)];
            row == Row::Rate || (self.solo() && row == Row::Speed)
        });
        let (Some(song), true) = (&self.simfile, on) else {
            self.busiest.hide(ctx);
            return;
        };
        let meta = ctx.library.songs.get(self.request.song);
        let mode = ctx.session.as_ref().map(|s| s.mode).unwrap_or_default();
        let columns = ChartStyle::for_mode(mode).columns();
        let charts = &self.request.charts;
        let lanes = (0..self.players)
            .filter_map(|p| {
                Some(busiest::Lane {
                    player: p + 1,
                    chart: *charts.get(p).or(charts.first())?,
                    speed: self.picks[p].speed.to_string().parse().unwrap_or_default(),
                    mods: self.picks[p].mods.clone(),
                    skin: self.skin_of(ctx, p),
                })
            })
            .collect();
        let shown = busiest::Shown {
            lanes,
            columns,
            rate: self.song_speed,
            part: None,
            music: meta.and_then(|m| m.music.clone()),
        };
        self.busiest.show(ctx, shown, |l| {
            let chart = song.charts.get(l.chart)?;
            let mut notes = chart.notes.clone();
            transform_notes(&mut notes, columns, &l.mods, 0x5EED);
            Some((notes, chart.timing(song).clone()))
        });
        self.busiest.update(ctx);
    }

    // ---- layout ----------------------------------------------------------

    /// Room taken on the right by the song's busiest part.
    fn side_w(&self) -> f32 {
        if self.solo() && !self.busiest.is_empty() {
            busiest::PANEL_W + 20.0
        } else {
            0.0
        }
    }

    fn row_h(&self) -> f32 {
        match (self.solo(), self.advanced) {
            (true, true) => 33.0,
            (true, false) => 54.0,
            _ => 37.0,
        }
    }

    /// Each row's rectangle (label column included), top to bottom, with
    /// `room` px left free under row `after` (the explainer).
    fn row_rects(&self, after: Option<(usize, f32)>) -> Vec<(Row, Rect)> {
        let rows = self.rows();
        let h = self.row_h();
        let x = PANEL.x + PAD_X;
        let w = PANEL.w - PAD_X * 2.0 - self.side_w();
        let mut y = PANEL.y + 16.0 + HEAD_H + 6.0;
        let mut out = Vec::new();
        for r in rows {
            if self.solo() && (r == Row::Rate || r == Row::Accel) {
                y += 26.0; // section label
            }
            if matches!(
                (self.solo(), r),
                (true, Row::Advanced | Row::Ok) | (false, Row::Speed | Row::Ok)
            ) {
                y += 9.0; // divider
            }
            out.push((r, Rect::new(x, y, w, h)));
            y += h + 3.0;
            if let Some((a, room)) = after {
                if a + 1 == out.len() {
                    y += room + 12.0;
                }
            }
        }
        out
    }

    /// Where values go in a row (right of the label column).
    fn content(r: Rect) -> Rect {
        let x = r.x + LABEL_W + GAP;
        Rect::new(x, r.y, r.x + r.w - x, r.h)
    }

    fn cell_h(&self) -> f32 {
        self.row_h()
            - if self.solo() && self.advanced {
                6.0
            } else {
                8.0
            }
    }

    /// Player `p`'s column in a row.
    fn cell(&self, r: Rect, p: usize) -> Rect {
        let c = Self::content(r);
        let n = self.players as f32;
        let w = (c.w - GAP * (n - 1.0)) / n;
        let h = self.cell_h();
        Rect::new(c.x + p as f32 * (w + GAP), r.y + (r.h - h) * 0.5, w, h)
    }

    // ---- drawing ---------------------------------------------------------

    pub fn draw(&self, ctx: &Ctx, frame: &mut Frame<'_>) {
        self.hits.borrow_mut().clear();
        theme::backdrop(frame);
        self.draw_header(ctx, frame);
        ui::card(
            frame,
            PANEL,
            18.0,
            Color::rgba(0.0, 0.0, 0.0, 0.8),
            EDGE,
            0.0,
        );
        ui::gradient_border(frame, PANEL, 18.0, 1.5, &ui::ring_quiet());
        self.draw_heads(ctx, frame);
        let solo = self.solo();
        let rows = self.rows();
        let fi = self.cursors[0].row.min(rows.len() - 1);
        let w = PANEL.w - PAD_X * 2.0 - LABEL_W - GAP - self.side_w();
        let ex = solo.then(|| self.explainer(ctx, frame, rows[fi], w));
        // A closed board has room for the explainer in line.
        let room = ex.as_ref().filter(|_| !self.advanced).map(|e| (fi, e.h));
        let rects = self.row_rects(room);
        for (i, (row, r)) in rects.iter().enumerate() {
            self.draw_row(ctx, frame, i, *row, *r);
        }
        if let Some(ex) = &ex {
            let (row, r) = rects[fi];
            self.draw_explainer(ctx, frame, fi, row, r, &rects, ex);
        }
        if solo {
            let y = PANEL.y + 16.0 + HEAD_H + 6.0;
            let x = PANEL.x + PANEL.w - PAD_X - busiest::PANEL_W;
            let area = Rect::new(x, y, busiest::PANEL_W, PANEL.y + PANEL.h - 14.0 - y);
            let mode = ctx.session.as_ref().map(|s| s.mode).unwrap_or_default();
            let ahead = super::gameplay::arrows_ahead(1, ChartStyle::for_mode(mode).columns());
            self.busiest.draw(ctx, frame, area, 0..1, ahead);
        }
        self.draw_footer(ctx, frame);
    }

    fn draw_header(&self, ctx: &Ctx, frame: &mut Frame<'_>) {
        let f = &ctx.fonts;
        let br = Rect::new(64.0, 32.0, 300.0, 94.0);
        let meta = ctx.library.songs.get(self.request.song);
        frame.round_rect(br, 12.0, pal().card);
        if let Some((t, size)) = self.banner {
            ui::banner_sprite(frame, t, size, br, 1.0, false);
        } else if let Some(m) = meta {
            let t = theme::fit_text(frame, f.heavy, &m.summary.title, 24.0, br.w - 24.0);
            ui::label(
                frame,
                f.heavy,
                &t,
                br.x + br.w * 0.5,
                br.y + br.h * 0.5,
                24.0,
                pal().text,
                Align::Center,
            );
        }
        ui::gradient_border(frame, br, 12.0, 1.5, &ui::ring_quiet());
        let x = br.x + br.w + 24.0;
        ui::spaced(
            frame,
            f.xbold,
            "MODIFIERS",
            x,
            br.y + 14.0,
            16.0,
            4.0,
            pal().text,
            Align::Left,
        );
        if let Some(m) = meta {
            let t = theme::fit_text(frame, f.semi, &m.summary.title, 40.0, 760.0);
            ui::label(
                frame,
                f.semi,
                &t,
                x,
                br.y + 48.0,
                40.0,
                pal().text,
                Align::Left,
            );
            let line = format!(
                "{} \u{00B7} {} BPM",
                m.summary.artist,
                m.bpm_label_at(self.song_speed)
            );
            let line = theme::fit_text(frame, f.semi, &line, 20.0, 760.0);
            ui::label(
                frame,
                f.semi,
                &line,
                x,
                br.y + 82.0,
                20.0,
                pal().text,
                Align::Left,
            );
        }
        let (all, any) = ctx
            .session
            .as_ref()
            .map_or((false, false), |s| (s.all_guests(), s.has_guest()));
        let saved = if self.traditional {
            "Kept for each player until the game restarts"
        } else if ctx.kiosk {
            "Back to normal for the next players"
        } else if all {
            "Guest keeps these until the game restarts"
        } else if any {
            "Saved to each preset except Guest's"
        } else {
            "Saved to each player's preset"
        };
        ui::label(
            frame,
            f.body,
            "Opened with START twice on a song",
            W - 64.0,
            br.y + 32.0,
            18.0,
            pal().text,
            Align::Right,
        );
        ui::label(
            frame,
            f.body,
            &format!("{saved} \u{00B7} BACK returns to the wheel"),
            W - 64.0,
            br.y + 60.0,
            18.0,
            pal().text,
            Align::Right,
        );
    }

    fn draw_heads(&self, ctx: &Ctx, frame: &mut Frame<'_>) {
        let f = &ctx.fonts;
        let r = Rect::new(
            PANEL.x + PAD_X,
            PANEL.y + 16.0,
            PANEL.w - PAD_X * 2.0,
            HEAD_H,
        );
        let meta = ctx.library.songs.get(self.request.song);
        let session = ctx.session.as_ref();
        for p in 0..self.players {
            let mut c = self.cell(r, p);
            c.h = 40.0;
            c.y = r.y + 3.0;
            frame.round_rect(c, 9.0, CELL);
            let pc = player_color(p + 1);
            let tag = Rect::new(c.x, c.y, 56.0, c.h);
            frame.round_rect(tag, 9.0, pc);
            ui::label(
                frame,
                f.heavy,
                &format!("P{}", p + 1),
                tag.x + tag.w * 0.5,
                tag.y + tag.h * 0.5,
                20.0,
                ui::text_on(pc, 0.5),
                Align::Center,
            );
            let name = session
                .and_then(|s| s.presets.get(p))
                .map_or_else(|| format!("Player {}", p + 1), |l| l.name.clone());
            let chart = meta.and_then(|m| {
                let idx = *self.request.charts.get(p).or(self.request.charts.first())?;
                m.summary.charts.iter().find(|ch| ch.index == idx)
            });
            let x = tag.x + tag.w + 14.0;
            let name = theme::fit_text(frame, f.bold, &name, 20.0, c.w - 220.0);
            ui::label(
                frame,
                f.bold,
                &name,
                x,
                c.y + c.h * 0.5,
                20.0,
                pal().text,
                Align::Left,
            );
            if let Some(ch) = chart {
                let lv = ch.meter.to_string();
                let lw = frame.measure_text(f.xbold, &lv, 16.0)[0] + 14.0;
                let chip = Rect::new(c.x + c.w - lw - 10.0, c.y + 9.0, lw, 22.0);
                frame.round_rect(chip, 6.0, theme::difficulty_color(ch.difficulty));
                ui::label(
                    frame,
                    f.xbold,
                    &lv,
                    chip.x + chip.w * 0.5,
                    chip.y + chip.h * 0.5,
                    16.0,
                    ui::text_on(theme::difficulty_color(ch.difficulty), 0.5),
                    Align::Center,
                );
                // StepStream's rating follows the song speed as it is changed.
                let mut d = capitalize(ch.difficulty.as_str());
                let rated = crate::skill::chart_at(ch, self.song_speed);
                if let Some(r) = super::wheel::rating_text(&rated) {
                    d = format!("{d}  {r}");
                }
                ui::label(
                    frame,
                    f.semi,
                    &d,
                    chip.x - 10.0,
                    c.y + c.h * 0.5,
                    16.0,
                    pal().text,
                    Align::Right,
                );
            }
        }
    }

    fn draw_row(&self, ctx: &Ctx, frame: &mut Frame<'_>, i: usize, row: Row, r: Rect) {
        let f = &ctx.fonts;
        let solo = self.solo();
        if solo && (row == Row::Rate || row == Row::Accel) {
            let t = if row == Row::Rate {
                "COMMON"
            } else {
                "ADVANCED"
            };
            ui::spaced(
                frame,
                f.xbold,
                t,
                r.x,
                r.y - 14.0,
                14.0,
                4.0,
                LAVENDER,
                Align::Left,
            );
        }
        if matches!(
            (solo, row),
            (true, Row::Advanced | Row::Ok) | (false, Row::Speed | Row::Ok)
        ) {
            frame.rect(
                Rect::new(r.x, r.y - 6.0, r.w, 1.0),
                Color::hex(0x9EA3D8).with_alpha(0.35),
            );
        }
        let focus = solo && self.cursors[0].row == i;
        // Label column.
        if row.kind() != Kind::Toggle {
            let lx = r.x;
            let cy = r.y + r.h * 0.5;
            ui::label(
                frame,
                f.bold,
                row.label(),
                lx,
                cy,
                20.0,
                pal().text,
                Align::Left,
            );
            if row.kind() == Kind::Many {
                let w = frame.measure_text(f.bold, row.label(), 20.0)[0];
                let tag = Rect::new(lx + w + 10.0, cy - 10.0, 64.0, 20.0);
                frame.round_border(tag, 5.0, 1.5, Color::hex(0x9EA3D8));
                ui::label(
                    frame,
                    f.xbold,
                    "STACKS",
                    tag.x + tag.w * 0.5,
                    cy,
                    12.0,
                    LAVENDER,
                    Align::Center,
                );
            }
            // 2-4 players: the wrap hints from the board ("▲ wraps to OK").
            let note = match (solo, row) {
                (false, Row::Rate) => Some("\u{25B2} wraps to OK"),
                (false, Row::Ok) => Some("\u{25BC} wraps to Song speed"),
                _ => None,
            };
            if let Some(note) = note {
                let w = frame.measure_text(f.bold, row.label(), 20.0)[0];
                ui::label(
                    frame,
                    f.semi,
                    note,
                    lx + w + 10.0,
                    cy,
                    14.0,
                    pal().text,
                    Align::Left,
                );
            }
        }
        if !solo {
            if row == Row::Rate {
                let c = Self::content(r);
                let h = self.cell_h();
                let cr = Rect::new(c.x, r.y + (r.h - h) * 0.5, c.w, h);
                let on = (0..self.players).any(|p| self.cursors[p].row == i);
                let col = (0..self.players)
                    .find(|p| self.cursors[*p].row == i)
                    .map_or(EDGE, |p| player_color(p + 1));
                frame.round_rect(cr, 9.0, if on { CELL_FOCUS } else { CELL });
                frame.round_border(cr, 9.0, if on { 3.0 } else { 2.0 }, col);
                let v = format!(
                    "{}  (everyone, pitch kept, 100% next session)",
                    self.step_value(row, 0)
                );
                ui::label(
                    frame,
                    f.semi,
                    &v,
                    cr.x + cr.w * 0.5,
                    cr.y + cr.h * 0.5,
                    19.0,
                    pal().text,
                    Align::Center,
                );
                // The row is everyone's, so the border can't show who is on it.
                let here: Vec<usize> = (0..self.players)
                    .filter(|p| self.cursors[*p].row == i)
                    .collect();
                let cy = cr.y + cr.h * 0.5;
                ui::player_chips(frame, f, &here, cr.x + 40.0, cy, cr.h - 10.0);
                if on {
                    ui::tri(frame, [cr.x + 18.0, cy], 11.0, Dir::Left, col);
                    ui::tri(frame, [cr.x + cr.w - 18.0, cy], 11.0, Dir::Right, col);
                }
                for p in 0..self.players {
                    self.hits
                        .borrow_mut()
                        .push((cr, Hit::Cell { row: i, player: p }));
                }
                return;
            }
            for p in 0..self.players {
                self.draw_cell(ctx, frame, i, row, r, p);
            }
            return;
        }
        match row.kind() {
            Kind::Stepper => self.draw_stepper(ctx, frame, i, row, r, focus),
            Kind::One | Kind::Many => self.draw_chips(ctx, frame, i, row, r, focus),
            Kind::Toggle => {
                let h = self.cell_h();
                let b = Rect::new(r.x, r.y + (r.h - h) * 0.5, r.w, h);
                if focus {
                    frame.round_rect(b, 9.0, CELL_FOCUS);
                    frame.round_border(b, 9.0, 3.0, pal().accent);
                } else {
                    frame.round_rect(b, 9.0, Color::hex(0x15151C));
                    ui::dashed_border(frame, b, 9.0, 2.0, Color::hex(0x5A5A68));
                }
                let (t, note) = if self.advanced {
                    ("HIDE ADVANCED MODIFIERS", "")
                } else {
                    (
                        "ADVANCED MODIFIERS",
                        "Accel, effects, appearance, hide, turn, insert, holds, scroll, perspective, noteskin, mini, lane dim \u{00B7} 12 rows",
                    )
                };
                let cy = b.y + b.h * 0.5;
                ui::tri(
                    frame,
                    [b.x + 24.0, cy],
                    12.0,
                    if self.advanced { Dir::Up } else { Dir::Down },
                    pal().text,
                );
                ui::spaced(
                    frame,
                    f.xbold,
                    t,
                    b.x + 44.0,
                    cy,
                    18.0,
                    2.0,
                    pal().text,
                    Align::Left,
                );
                let tw = ui::spaced_width(frame, f.xbold, t, 18.0, 2.0);
                ui::label(
                    frame,
                    f.semi,
                    note,
                    b.x + 44.0 + tw + 16.0,
                    cy,
                    15.0,
                    pal().text,
                    Align::Left,
                );
                self.hits.borrow_mut().push((b, Hit::Toggle { row: i }));
            }
            Kind::Ok => self.draw_cell(ctx, frame, i, row, r, 0),
        }
    }

    fn draw_stepper(
        &self,
        ctx: &Ctx,
        frame: &mut Frame<'_>,
        i: usize,
        row: Row,
        r: Rect,
        focus: bool,
    ) {
        let f = &ctx.fonts;
        let c = Self::content(r);
        let h = self.cell_h();
        let b = Rect::new(c.x, r.y + (r.h - h) * 0.5, 300.0, h);
        frame.round_rect(b, 9.0, if focus { CELL_FOCUS } else { CELL });
        frame.round_border(
            b,
            9.0,
            if focus { 3.0 } else { 2.0 },
            if focus { pal().accent } else { EDGE },
        );
        let cy = b.y + b.h * 0.5;
        ui::tri(frame, [b.x + 22.0, cy], 12.0, Dir::Left, pal().accent);
        ui::tri(
            frame,
            [b.x + b.w - 22.0, cy],
            12.0,
            Dir::Right,
            pal().accent,
        );
        ui::label(
            frame,
            f.xbold,
            &self.step_value(row, 0),
            b.x + b.w * 0.5,
            cy,
            20.0,
            pal().text,
            Align::Center,
        );
        let hint = match row {
            Row::Speed => {
                "C keeps a constant speed \u{00B7} X multiplies the BPM \u{00B7} M sets a max"
            }
            Row::Rate => "Slower to practice, faster for a challenge \u{00B7} pitch kept \u{00B7} 100% again next session",
            Row::Mini => "Shrinks the playfield",
            _ => "Darkens the background behind your lanes",
        };
        let mut hx = b.x + b.w + 18.0;
        if row == Row::Speed {
            let t = "NEW? TRY C150";
            let tw = frame.measure_text(f.xbold, t, 15.0)[0] + 18.0;
            let pill = Rect::new(hx, cy - 13.0, tw, 26.0);
            frame.round_rect(pill, 7.0, OK_GREEN);
            ui::label(
                frame,
                f.xbold,
                t,
                pill.x + pill.w * 0.5,
                cy,
                15.0,
                Color::hex(0x0E0E12),
                Align::Center,
            );
            hx += tw + 14.0;
        }
        ui::label(frame, f.semi, hint, hx, cy, 15.0, pal().text, Align::Left);
        let mut hits = self.hits.borrow_mut();
        let half = b.w * 0.5;
        hits.push((
            Rect::new(b.x, b.y, half, b.h),
            Hit::Step { row: i, dir: -1 },
        ));
        hits.push((
            Rect::new(b.x + half, b.y, half, b.h),
            Hit::Step { row: i, dir: 1 },
        ));
    }

    fn draw_chips(
        &self,
        ctx: &Ctx,
        frame: &mut Frame<'_>,
        i: usize,
        row: Row,
        r: Rect,
        focus: bool,
    ) {
        let f = &ctx.fonts;
        let opts = self.options(row);
        let n = opts.len().max(1);
        let c = Self::content(r);
        let gap = 8.0;
        let w = (c.w - gap * (n as f32 - 1.0)) / n as f32;
        let h = self.cell_h();
        let many = row.kind() == Kind::Many;
        let picked = self.selected_ctx(ctx, row, 0);
        let px = if n > 8 { 15.0 } else { 17.0 };
        for (k, label) in opts.iter().enumerate() {
            let b = Rect::new(c.x + k as f32 * (w + gap), r.y + (r.h - h) * 0.5, w, h);
            let sel = if many {
                self.is_on(row, 0, k)
            } else {
                k == picked
            };
            let cursor = focus && if many { self.cursors[0].opt == k } else { sel };
            let fill = if sel {
                if many {
                    pal().accent.scale_rgb(0.5)
                } else {
                    pal().accent
                }
            } else if focus {
                CELL_ROW
            } else {
                CELL
            };
            frame.round_rect(b, 9.0, fill);
            let (bw, bc) = if cursor {
                (3.0, Color::WHITE)
            } else if sel {
                (2.0, pal().accent)
            } else {
                (2.0, EDGE)
            };
            frame.round_border(b, 9.0, bw, bc);
            let font = if sel { f.xbold } else { f.semi };
            let mut tx = b.x + b.w * 0.5;
            let box_w = if many { 24.0 } else { 0.0 };
            let t = theme::fit_text(frame, font, label, px, b.w - 16.0 - box_w);
            if many {
                let tw = frame.measure_text(font, &t, px)[0];
                let bx = tx - (tw + box_w) * 0.5;
                let cb = Rect::new(bx, b.y + b.h * 0.5 - 8.0, 16.0, 16.0);
                if sel {
                    frame.round_rect(cb, 4.0, Color::WHITE);
                    ui::label(
                        frame,
                        f.heavy,
                        "\u{2713}",
                        cb.x + 8.0,
                        cb.y + 8.0,
                        13.0,
                        pal().accent,
                        Align::Center,
                    );
                } else {
                    frame.round_border(cb, 4.0, 2.0, Color::hex(0x5A5A68));
                }
                tx += box_w * 0.5;
            }
            ui::label(
                frame,
                font,
                &t,
                tx,
                b.y + b.h * 0.5,
                px,
                pal().text,
                Align::Center,
            );
            self.hits
                .borrow_mut()
                .push((b, Hit::Chip { row: i, opt: k }));
        }
    }

    fn draw_cell(&self, ctx: &Ctx, frame: &mut Frame<'_>, i: usize, row: Row, r: Rect, p: usize) {
        let f = &ctx.fonts;
        let b = self.cell(r, p);
        let c = &self.cursors[p];
        let on = c.row == i && !(row == Row::Ok && c.ready);
        let pc = player_color(p + 1);
        let ready = row == Row::Ok && c.ready;
        let fill = if ready {
            OK_GREEN
        } else if on {
            CELL_FOCUS
        } else {
            CELL
        };
        frame.round_rect(b, 9.0, fill);
        if on {
            frame.round_border(b, 9.0, 3.0, pc);
        } else {
            frame.round_border(b, 9.0, 2.0, EDGE);
        }
        let v = if row == Row::Ok && self.solo() && !c.ready {
            "OK  (Start)".to_string()
        } else {
            self.cell_value(ctx, row, p)
        };
        let v = if row == Row::NoteSkin {
            self.skin_label(&self.skin_of(ctx, p))
        } else {
            v
        };
        let cy = b.y + b.h * 0.5;
        let room = if on && row != Row::Ok { 64.0 } else { 20.0 };
        let font = if on || ready { f.xbold } else { f.semi };
        let t = theme::fit_text(frame, font, &v, 19.0, b.w - room);
        ui::label(
            frame,
            font,
            &t,
            b.x + b.w * 0.5,
            cy,
            19.0,
            if ready {
                Color::hex(0x0E0E12)
            } else {
                pal().text
            },
            Align::Center,
        );
        if on && row != Row::Ok {
            ui::tri(frame, [b.x + 18.0, cy], 11.0, Dir::Left, pc);
            ui::tri(frame, [b.x + b.w - 18.0, cy], 11.0, Dir::Right, pc);
        }
        self.hits
            .borrow_mut()
            .push((b, Hit::Cell { row: i, player: p }));
    }

    /// The focused row's explainer (one player): a card per option with a
    /// live preview, or one line for rows without options.
    /// The explainer's cards (name, text) for `row`.
    fn cards(&self, row: Row) -> Vec<(String, String)> {
        if row.kind() == Kind::Ok || row == Row::Rate {
            return Vec::new();
        }
        match row {
            Row::Speed => SPEED_TYPES
                .iter()
                .map(|(k, name, value, text)| {
                    (format!("{k} \u{00B7} {name} ({value})"), text.to_string())
                })
                .collect(),
            Row::NoteSkin => self
                .skins
                .iter()
                .map(|(n, l)| (l.clone(), noteskin_about(n).to_string()))
                .collect(),
            _ => self
                .options(row)
                .into_iter()
                .map(|o| {
                    let t = option_about(row, &o).to_string();
                    (o, t)
                })
                .collect(),
        }
    }

    /// Sizes the explainer for `row` in width `w`.
    fn explainer(&self, ctx: &Ctx, frame: &Frame<'_>, row: Row, w: f32) -> Explainer {
        let f = &ctx.fonts;
        let cards = self.cards(row);
        if cards.is_empty() {
            let lines = ui::wrap(frame, f.medium, row.about(), 16.0, w - 220.0);
            let h = 18.0 + lines.len() as f32 * 21.0;
            return Explainer {
                cards,
                wrapped: vec![lines],
                lines: 0,
                cw: w,
                ph: 0.0,
                h,
            };
        }
        let n = cards.len();
        let cw = (w - CARD_GAP * (n as f32 - 1.0)) / n as f32;
        let ph = if self.previews.is_empty() {
            0.0
        } else {
            (cw * 1.15).clamp(120.0, 210.0)
        };
        let wrapped: Vec<Vec<String>> = cards
            .iter()
            .map(|(_, t)| ui::wrap(frame, f.medium, t, CARD_TEXT, cw - 14.0))
            .collect();
        let lines = wrapped.iter().map(Vec::len).max().unwrap_or(1).min(6);
        let h = 6.0 + ph + if ph > 0.0 { 6.0 } else { 0.0 } + 24.0 + lines as f32 * 17.0 + 8.0;
        Explainer {
            cards,
            wrapped,
            lines,
            cw,
            ph,
            h,
        }
    }

    /// The focused row's explainer (one player): a card per option with a
    /// live preview, or one line for rows without options. Below the row
    /// (pushing the rows under it down while Advanced is closed), or over
    /// the rows above it when it sits low on an open board.
    #[allow(clippy::too_many_arguments)]
    fn draw_explainer(
        &self,
        ctx: &Ctx,
        frame: &mut Frame<'_>,
        i: usize,
        row: Row,
        r: Rect,
        rects: &[(Row, Rect)],
        ex: &Explainer,
    ) {
        let f = &ctx.fonts;
        let c = Self::content(r);
        let x = c.x;
        let w = c.w;
        let below = i < (rects.len() * 6) / 10 || !self.advanced;
        if ex.cards.is_empty() {
            let lines = &ex.wrapped[0];
            let bh = ex.h;
            let by = if below {
                r.y + r.h + 6.0
            } else {
                r.y - 6.0 - bh
            };
            let b = Rect::new(x, by, w, bh);
            frame.rect(ui::inset(b, -6.0), INK);
            frame.round_rect(b, 10.0, CELL);
            frame.round_border(b, 10.0, 2.0, Color::hex(0x3A3A48));
            frame.rect(Rect::new(b.x, b.y + 4.0, 4.0, b.h - 8.0), pal().accent);
            ui::label(
                frame,
                f.xbold,
                row.label(),
                b.x + 18.0,
                b.y + 19.0,
                17.0,
                pal().text,
                Align::Left,
            );
            for (k, l) in lines.iter().enumerate() {
                ui::label(
                    frame,
                    f.medium,
                    l,
                    b.x + 200.0,
                    b.y + 19.0 + k as f32 * 21.0,
                    16.0,
                    pal().text,
                    Align::Left,
                );
            }
            self.hits
                .borrow_mut()
                .push((ui::inset(b, -6.0), Hit::Cover));
            return;
        }
        let cards = &ex.cards;
        let wrapped = &ex.wrapped;
        let lines = ex.lines;
        let cw = ex.cw;
        let gap = CARD_GAP;
        let ph = ex.ph;
        let has_preview = ph > 0.0;
        let text_px = CARD_TEXT;
        let ch = ex.h;
        let by = if below {
            r.y + r.h + 6.0
        } else {
            r.y - 6.0 - ch
        };
        let area = Rect::new(x, by, w, ch);
        frame.rect(ui::inset(area, -6.0), INK);
        self.hits
            .borrow_mut()
            .push((ui::inset(area, -6.0), Hit::Cover));
        let hovered = match row.kind() {
            Kind::Many => Some(self.cursors[0].opt),
            Kind::One => Some(self.selected_ctx(ctx, row, 0)),
            _ => None,
        };
        let speed_kind = match self.picks[0].speed {
            SpeedMod::X(_) => 0,
            SpeedMod::C(_) => 1,
            SpeedMod::M(_) => 2,
        };
        let mut scratch = self.scratch.borrow_mut();
        for (k, ((name, _), text)) in cards.iter().zip(wrapped.iter()).enumerate() {
            let b = Rect::new(x + k as f32 * (cw + gap), by, cw, ch);
            let hot = if row == Row::Speed {
                k == speed_kind
            } else {
                hovered == Some(k)
            };
            frame.round_rect(b, 9.0, CELL);
            frame.round_border(b, 9.0, 2.0, if hot { pal().accent } else { EDGE });
            let mut ty = b.y + 6.0;
            if let Some(cp) = self.previews.get(k).filter(|_| has_preview) {
                let pr = Rect::new(b.x + 6.0, ty, b.w - 12.0, ph);
                self.draw_preview(ctx, frame, row, k, cp, pr, &mut scratch);
                ty += ph + 6.0;
            }
            let nc = if hot {
                Color::hex(0xFF6FBF)
            } else {
                pal().text
            };
            let t = theme::fit_text(frame, f.xbold, name, 14.0, b.w - 12.0);
            ui::label(
                frame,
                f.xbold,
                &t,
                b.x + 8.0,
                ty + 10.0,
                14.0,
                nc,
                Align::Left,
            );
            ty += 24.0;
            for (j, l) in text.iter().take(lines).enumerate() {
                ui::label(
                    frame,
                    f.medium,
                    l,
                    b.x + 8.0,
                    ty + 6.0 + j as f32 * 17.0,
                    text_px,
                    pal().text,
                    Align::Left,
                );
            }
            if row != Row::Speed && row.kind() != Kind::Stepper {
                self.hits
                    .borrow_mut()
                    .push((b, Hit::Card { row: i, opt: k }));
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_preview(
        &self,
        ctx: &Ctx,
        frame: &mut Frame<'_>,
        row: Row,
        k: usize,
        cp: &CardPreview,
        pr: Rect,
        scratch: &mut Scratch,
    ) {
        let f = &ctx.fonts;
        let hide = if row == Row::Hide {
            Hide::ALL.get(k).copied()
        } else {
            None
        };
        frame.round_rect(pr, 6.0, Color::hex(0x05050A));
        if row == Row::Hide && hide != Some(Hide::Cover) {
            // A stand-in background, so Cover has something to cover.
            let beat = cp.preview.beat(ctx.now) as f32;
            for j in 0..5 {
                let t = (beat * 0.25 + j as f32 * 0.7).sin() * 0.5 + 0.5;
                let col = pal().accent.lerp(Color::hex(0x3FD4E8), t).with_alpha(0.35);
                let y = pr.y + pr.h * (0.1 + 0.18 * j as f32);
                frame.rect(Rect::new(pr.x + 2.0, y, pr.w - 4.0, pr.h * 0.12), col);
            }
        }
        let skin = ctx.skins.resolve(&cp.skin);
        cp.preview
            .draw(frame, pr, ctx.now, skin, player_color(1), cp.dark, scratch);
        if row == Row::Hide && hide != Some(Hide::Blind) {
            let since = cp.preview.since_press(ctx.now);
            if since < 0.5 {
                let a = (1.0 - since / 0.5) as f32;
                ui::outlined(
                    frame,
                    f.heavy,
                    "PERFECT",
                    pr.x + pr.w * 0.5,
                    pr.y + pr.h * 0.6,
                    (pr.w * 0.16).min(20.0),
                    1.0,
                    pal().judgment_perfect.with_alpha(a),
                    2.0,
                    None,
                    Align::Center,
                );
            }
        }
        if row == Row::Speed {
            let v = SPEED_TYPES[k.min(2)].2;
            ui::label(
                frame,
                f.xbold,
                v,
                pr.x + pr.w - 8.0,
                pr.y + pr.h - 12.0,
                14.0,
                pal().text,
                Align::Right,
            );
        }
        frame.round_border(pr, 6.0, 1.0, Color::hex(0x2A2A34));
    }

    fn draw_footer(&self, ctx: &Ctx, frame: &mut Frame<'_>) {
        let f = &ctx.fonts;
        let cy = H - 50.0;
        let rows = self.rows();
        let row = rows[self.cursors[0].row.min(rows.len() - 1)];
        let tag = format!("P1 \u{00B7} {}", row.label().to_uppercase());
        let tw = ui::spaced_width(frame, f.heavy, &tag, 15.0, 2.0) + 20.0;
        let pill = Rect::new(64.0, cy - 15.0, tw, 30.0);
        frame.round_rect(pill, 7.0, pal().accent);
        ui::spaced(
            frame,
            f.heavy,
            &tag,
            pill.x + 10.0,
            cy,
            15.0,
            2.0,
            pal().text,
            Align::Left,
        );
        let help = if row.kind() == Kind::Many {
            let opts = self.options(row);
            let o = opts.get(self.cursors[0].opt).cloned().unwrap_or_default();
            format!(
                "{o}: {}  \u{25C0} \u{25B6} moves along the row, Start toggles.",
                option_about(row, &o)
            )
        } else if row == Row::Rate {
            // The full wording is too long for this line.
            "Slows the song down to practice it, or speeds it up, for everyone.".to_string()
        } else {
            row.about().to_string()
        };
        // Key hints on the right; the help fills what's left.
        let items: [(Cap<'_>, bool, &str); 3] = [
            (Cap::UpDown, false, "Row"),
            (Cap::LeftRight, false, "Change"),
            (Cap::Text("START"), true, "Toggle \u{00B7} on OK, ready"),
        ];
        let mut widths = 0.0;
        for (cap, _, text) in &items {
            let cw = match cap {
                Cap::Text(t) => frame.measure_text(f.bold, t, 18.0)[0] + 20.0,
                _ => 88.0,
            };
            widths += cw + 10.0 + frame.measure_text(f.body, text, 19.0)[0] + 28.0;
        }
        let mut x = W - 64.0 - widths + 28.0;
        let help_w = x - (pill.x + pill.w + 12.0) - 24.0;
        let help = theme::fit_text(frame, f.body, &help, 19.0, help_w);
        ui::label(
            frame,
            f.body,
            &help,
            pill.x + pill.w + 12.0,
            cy,
            19.0,
            pal().text,
            Align::Left,
        );
        for (cap, filled, text) in items {
            x += ui::keycap(frame, f, x, cy, cap, filled, 68.0) + 10.0;
            ui::label(frame, f.body, text, x, cy, 19.0, pal().text, Align::Left);
            x += frame.measure_text(f.body, text, 19.0)[0] + 28.0;
        }
    }
}

fn noteskin_about(name: &str) -> &'static str {
    match name.to_ascii_lowercase().as_str() {
        "cyber" => "The default neon skin, by LightningXCE.",
        "delta" => "Clean, flat StepMania skin.",
        "default" => "Classic StepMania arrows.",
        "enchantment" => "Ornate skin by EvocaitArt.",
        _ => "",
    }
}

fn capitalize(s: &str) -> String {
    let mut c = s.chars();
    match c.next() {
        Some(f) => f.to_uppercase().chain(c).collect(),
        None => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::{step_speed, wrap_step};
    use stepcraft_config::SpeedMod;

    #[test]
    fn speed_steps() {
        assert_eq!(step_speed(SpeedMod::X(1.0), 1), SpeedMod::X(1.25));
        assert_eq!(step_speed(SpeedMod::X(1.0), -1), SpeedMod::X(0.75));
        assert_eq!(step_speed(SpeedMod::X(0.25), -1), SpeedMod::X(0.25));
        assert_eq!(step_speed(SpeedMod::X(8.0), 1), SpeedMod::C(100));
        assert_eq!(step_speed(SpeedMod::C(100), -1), SpeedMod::X(8.0));
        assert_eq!(step_speed(SpeedMod::C(1000), 1), SpeedMod::M(100));
        assert_eq!(step_speed(SpeedMod::M(1000), 1), SpeedMod::M(1000));
        assert_eq!(step_speed(SpeedMod::X(1.1), 1), SpeedMod::X(1.25));
        assert_eq!(step_speed(SpeedMod::C(470), -1), SpeedMod::C(450));
    }

    #[test]
    fn rows_wrap() {
        assert_eq!(wrap_step(0, 6, -1), 5);
        assert_eq!(wrap_step(5, 6, 1), 0);
        assert_eq!(wrap_step(2, 6, 1), 3);
    }
}
