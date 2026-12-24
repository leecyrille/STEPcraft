//! The launcher (main menu): one card per preset, hardest at the top and
//! easiest at the bottom (see [`stepcraft_config::preset_order`]), laid out
//! like the designer's "STEPcraft Locked / Unlocked" mockup.
//!
//! The selected preset grows and shows the play modes as tiles with a pad
//! diagram each (SOLO, DOUBLES, 2P, 3P, 4P, 2P DOUBLE, minus
//! `settings.launcher.hidden_modes`). Up/Down pick a preset, Left/Right the
//! mode, Start goes. Every row also shows the preset's difficulty on a
//! shared 1-11 track: the band as a bar and the nominal as a taller block.
//!
//! Multiplayer modes: players join one after another on the same list. P1
//! picks first, then P2 (then P3 / P4 as the mode needs): whoever's turn it
//! is moves the cursor with any controller (their own or someone else's) and
//! presses Start, or clicks a preset with the mouse (one click picks). A
//! "P2: pick your preset" prompt in that player's colour says whose turn it
//! is, and chosen presets carry "P1 ✓" markers. Back (or right click) undoes
//! the last pick. Then player 1 picks the song.
//!
//! **Locked** (`--locked`, the default) only picks presets. **Unlocked**
//! (`--unlocked`) adds a "+ New preset" row under the easiest preset, a
//! Settings button above the hardest, and hold Start to edit a preset. A
//! preset is deleted from its Delete button (hover) or from the editor, then
//! confirmed with Left, Up, Down within 10 s. Any preset can be deleted, the
//! built-ins too, except the last one left. Hold Back (Esc) 1 s quits; a tap
//! of Back only shows that hint.
//!
//! Mouse: click a preset to select it, click it again (or double-click) or
//! click one of its mode tiles to go (in a multiplayer mode that locks in
//! P1); the wheel / a spinner move the cursor; in Unlocked, hovering a row
//! shows Edit / Delete buttons.
//!
//! Speed mods are coloured along a ramp of the accent (darker shades up the
//! list, lighter tints down it) and the nominal chip takes the same colour.

use stepcraft_config::bindings::{Action, PlayMode};
use stepcraft_config::Launcher;
use stepcraft_gameplay::{FlowCommand, FlowController, Screen as FlowScreen};
use stepcraft_render::{Align, Color, Frame, Rect, Sprite};

use super::Next;
use crate::app::{Ctx, Input, Session};
use crate::theme::{self, pal, player_color, H, W};
use crate::ui::{self, hit, Cap, Dir};

// Layout (1920 x 1080 canvas), from the mockup.
const PAD_TOP: f32 = 72.0;
const PAD_BOTTOM: f32 = 56.0;
const LEFT_X: f32 = 80.0;
const LEFT_W: f32 = 380.0;
/// The logo's box: `LEFT_W` wide at the real logo's 1987 x 992 aspect.
const LOGO_H: f32 = LEFT_W * 992.0 / 1987.0;
const RAIL_X: f32 = LEFT_X + LEFT_W + 64.0;
const LIST_X: f32 = RAIL_X + 28.0 + 20.0 + 18.0;
const LIST_R: f32 = W - 64.0 - 4.0;
const LIST_TOP: f32 = PAD_TOP + 18.0;
const LIST_BOTTOM: f32 = H - PAD_BOTTOM - 6.0;
const ROW_SEL: f32 = 250.0;
const ROW: f32 = 98.0;
/// The PRESET / SPEED / DIFFICULTY header line above the rows.
const HEADER_H: f32 = 26.0;
/// Name and speed columns (the difficulty strip takes the rest).
const COL_NAME: f32 = 220.0;
const COL_SPEED: f32 = 160.0;
/// LEARNED SKILL: label, then the value 120 px in (about 70 px wide).
const COL_SKILL: f32 = 200.0;
/// Room for the difficulty strip: from the skill column's end (plus a
/// gap) to its right edge, 22 px inside the row.
const STRIP_ROOM: f32 = (LIST_R - 22.0) - (LIST_X + 32.0 + COL_NAME + COL_SPEED + COL_SKILL + 24.0);
const ROW_NEW: f32 = 84.0;
const GAP: f32 = 10.0;
const TILE_W: f32 = 150.0;
const TILE_H: f32 = 142.0;
/// Hold Start / Back this long for edit / delete (Unlocked).
const HOLD: f64 = 0.8;
/// The delete confirmation times out after this long.
const CONFIRM_SECS: f64 = 10.0;
/// The delete confirmation sequence.
const CONFIRM_KEYS: [Action; 3] = [Action::Left, Action::Up, Action::Down];
/// Toasts stay up this long.
const TOAST_SECS: f64 = 3.5;

/// What a cursor position is (Unlocked adds New and Settings).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Item {
    Preset(usize),
    New,
    Settings,
}

/// Turn-based multiplayer preset pick.
struct PlayerPick {
    mode: PlayMode,
    /// Preset index per player (P1 first).
    cursors: Vec<usize>,
    /// Whose turn it is (0-based); players before it are locked in.
    turn: usize,
}

struct Confirm {
    name: String,
    step: usize,
    since: f64,
}

#[derive(Default, Clone, Copy)]
struct Held {
    since: Option<f64>,
    consumed: bool,
}

/// Where one row is drawn.
#[derive(Debug, Clone, Copy)]
struct RowBox {
    item: Item,
    rect: Rect,
    /// Expanded (selected) row with mode tiles.
    open: bool,
    /// Scale for unselected rows when the list is crowded.
    k: f32,
    /// Position down the list, 0 (top, hardest) to 1 (bottom): the
    /// speed-mod colour ramp.
    t: f32,
}

pub struct MenuScreen {
    /// Presets easiest first; drawn bottom-up. Adaptive ones carry the
    /// range their learned skill gives them.
    presets: Vec<Launcher>,
    /// Each preset's learned skill (same order), and whether it is its
    /// keyboard one.
    skills: Vec<(stepcraft_gameplay::skill::Skill, bool)>,
    modes: Vec<PlayMode>,
    default_mode: PlayMode,
    mode: PlayMode,
    cursor: Item,
    pick: Option<PlayerPick>,
    flow: FlowController,
    start: Held,
    confirm: Option<Confirm>,
    toast: Option<(String, f64)>,
    now: f64,
    /// Shared track for the difficulty strips: 1..=max(11, highest max).
    track: (u8, u8),
    /// Bottom of the step hint as last drawn (places the undo button).
    hint_bottom: std::cell::Cell<f32>,
}

impl MenuScreen {
    pub fn new(ctx: &mut Ctx) -> Self {
        let mut s = MenuScreen {
            presets: Vec::new(),
            skills: Vec::new(),
            modes: Vec::new(),
            default_mode: PlayMode::Solo,
            mode: PlayMode::Solo,
            cursor: Item::Preset(0),
            pick: None,
            flow: FlowController::default(),
            start: Held::default(),
            confirm: None,
            toast: None,
            now: ctx.now,
            track: (1, 11),
            hint_bottom: std::cell::Cell::new(H * 0.5),
        };
        s.reload(ctx);
        s.mode = s.default_mode;
        // Start on the preset used last, else the configured default.
        let (mut name, mode) = match &ctx.session {
            Some(sess) => (sess.p1().name.clone(), Some(sess.mode)),
            None => (ctx.store.default_launcher().name.clone(), None),
        };
        // Coming back from the preset editor: land on the preset just saved.
        if let Some(focus) = ctx.menu_focus.take() {
            name = focus;
        }
        if let Some(i) = s.presets.iter().position(|l| l.name == name) {
            s.cursor = Item::Preset(i);
        }
        if let Some(m) = mode.filter(|m| s.modes.contains(m)) {
            s.mode = m;
        }
        // Show-all resets to filtered whenever you come back here.
        ctx.wheel_memory.show_all = false;
        s
    }

    fn reload(&mut self, ctx: &Ctx) {
        let keep = self.current_preset().map(|l| l.name.clone());
        self.presets = ctx.store.launchers_sorted().into_iter().cloned().collect();
        let profile = ctx.store.profile();
        self.skills = self
            .presets
            .iter()
            .map(|l| {
                (
                    crate::skill::skill_of(profile, l),
                    crate::skill::on_keyboard(profile, l),
                )
            })
            .collect();
        for p in &mut self.presets {
            *p = crate::skill::effective(profile, p);
        }
        let ls = &ctx.store.settings().launcher;
        self.modes = ls.visible_modes();
        self.default_mode = ls.default_mode;
        let hi = self.presets.iter().map(|l| l.max).max().unwrap_or(11);
        self.track = (1, hi.max(11));
        let n = self.presets.len();
        if let Some(i) = keep.and_then(|k| self.presets.iter().position(|l| l.name == k)) {
            self.cursor = Item::Preset(i);
        } else if let Item::Preset(i) = self.cursor {
            self.cursor = Item::Preset(i.min(n.saturating_sub(1)));
        }
        if let Some(p) = &mut self.pick {
            for c in &mut p.cursors {
                *c = (*c).min(n.saturating_sub(1));
            }
        }
    }

    fn current_preset(&self) -> Option<&Launcher> {
        match self.cursor {
            Item::Preset(i) => self.presets.get(i),
            _ => None,
        }
    }

    /// The selected mode (falls back to the default if it was hidden).
    fn current_mode(&self) -> PlayMode {
        if self.modes.contains(&self.mode) {
            self.mode
        } else {
            self.default_mode
        }
    }

    fn cycle_mode(&mut self, dir: isize) {
        let n = self.modes.len() as isize;
        if n == 0 {
            return;
        }
        let cur = self.current_mode();
        let i = self.modes.iter().position(|m| *m == cur).unwrap_or(0) as isize;
        self.mode = self.modes[(i + dir).rem_euclid(n) as usize];
    }

    /// Routing for the input pipeline: SOLO on the tiles (any device moves
    /// the cursor), the chosen mode while players pick.
    pub fn input_mode(&self) -> PlayMode {
        self.pick.as_ref().map_or(PlayMode::Solo, |p| p.mode)
    }

    fn toast(&mut self, msg: impl Into<String>) {
        self.toast = Some((msg.into(), self.now));
    }

    /// Moves the cursor `delta` rows (positive = harder / up the screen).
    fn move_cursor(&mut self, ctx: &Ctx, delta: i32) {
        let n = self.presets.len() as i32;
        // Unlocked order bottom-up: New, presets 0..n, Settings.
        let pos = |it: Item| -> i32 {
            match it {
                Item::New => -1,
                Item::Preset(i) => i as i32,
                Item::Settings => n,
            }
        };
        let (lo, hi) = if ctx.unlocked { (-1, n) } else { (0, n - 1) };
        let p = (pos(self.cursor) + delta).clamp(lo, hi.max(lo));
        self.cursor = if p < 0 {
            Item::New
        } else if p >= n {
            Item::Settings
        } else {
            Item::Preset(p as usize)
        };
    }

    fn start_session(&mut self, ctx: &mut Ctx, mode: PlayMode, presets: Vec<Launcher>) -> Next {
        let session = Session::new(mode, presets);
        if ctx.session.as_ref() != Some(&session) {
            ctx.wheel_memory.range = None;
            ctx.played.clear();
        }
        ctx.session = Some(session);
        Next::Wheel
    }

    /// Start (or a click on the selected row) on the current item.
    fn activate(&mut self, ctx: &mut Ctx) -> Next {
        match self.cursor {
            Item::New => Next::EditPreset(None),
            Item::Settings => Next::Settings,
            Item::Preset(i) => {
                let Some(l) = self.presets.get(i).cloned() else {
                    return Next::Stay;
                };
                let mode = self.current_mode();
                if mode.players() <= 1 {
                    return self.start_session(ctx, mode, vec![l]);
                }
                let n = usize::from(mode.players());
                // Other players start on the last preset they used, else P1's.
                let mut cursors = vec![i; n];
                if let Some(s) = &ctx.session {
                    for (p, c) in cursors.iter_mut().enumerate().skip(1) {
                        if let Some(j) = s
                            .presets
                            .get(p)
                            .and_then(|pl| self.presets.iter().position(|l| l.name == pl.name))
                        {
                            *c = j;
                        }
                    }
                }
                self.pick = Some(PlayerPick {
                    mode,
                    cursors,
                    turn: 1,
                });
                self.flow.reset();
                Next::Stay
            }
        }
    }

    /// Locks in the current turn's preset; the last one starts the wheel.
    fn pick_lock_in(&mut self, ctx: &mut Ctx) -> Next {
        let Some(pick) = self.pick.as_mut() else {
            return Next::Stay;
        };
        pick.turn += 1;
        if pick.turn >= pick.cursors.len() {
            let mode = pick.mode;
            let presets = pick
                .cursors
                .iter()
                .map(|&c| self.presets[c].clone())
                .collect();
            self.pick = None;
            return self.start_session(ctx, mode, presets);
        }
        Next::Stay
    }

    /// Undoes the last pick (P1's pick leaves the multiplayer pick).
    fn pick_back(&mut self) {
        if let Some(pick) = self.pick.as_mut() {
            if pick.turn <= 1 {
                // Back on P1's preset, still in the same mode.
                self.cursor = Item::Preset(pick.cursors[0]);
                self.pick = None;
            } else {
                pick.turn -= 1;
            }
        }
    }

    /// A mode tile clicked while players pick: keeps the picks that still
    /// fit; SOLO leaves the pick.
    fn pick_set_mode(&mut self, m: PlayMode) {
        self.mode = m;
        let Some(p) = self.pick.as_mut() else { return };
        let n = usize::from(m.players());
        if n <= 1 {
            self.cursor = Item::Preset(p.cursors[0]);
            self.pick = None;
            return;
        }
        let first = p.cursors[0];
        p.mode = m;
        p.cursors.resize(n, first);
        p.turn = p.turn.min(n - 1);
    }

    fn update_pick(&mut self, ctx: &mut Ctx, i: &Input) -> Next {
        let n_presets = self.presets.len();
        let Some(pick) = self.pick.as_mut() else {
            return Next::Stay;
        };
        // Any device drives whoever's turn it is.
        let turn = pick.turn;
        if let Some(cmd) = self
            .flow
            .input(FlowScreen::Wheel, i.player, i.action, i.pressed, i.time)
        {
            match cmd {
                FlowCommand::PlaySong => return self.pick_lock_in(ctx),
                FlowCommand::QuitGame => return Next::Quit,
                _ => {}
            }
        }
        if !i.pressed {
            return Next::Stay;
        }
        let c = &mut pick.cursors[turn];
        match i.action {
            Action::Back => self.pick_back(),
            Action::Up if n_presets > 0 => *c = (*c + 1).min(n_presets - 1),
            Action::Down => *c = c.saturating_sub(1),
            _ => {}
        }
        Next::Stay
    }

    fn update_confirm(&mut self, ctx: &mut Ctx, i: &Input) {
        let Some(c) = self.confirm.as_mut() else {
            return;
        };
        if !i.pressed {
            return;
        }
        if CONFIRM_KEYS.get(c.step) == Some(&i.action) {
            c.step += 1;
            if c.step == CONFIRM_KEYS.len() {
                let name = c.name.clone();
                self.confirm = None;
                self.delete(ctx, &name);
            }
        } else {
            self.confirm = None;
            self.toast("Delete cancelled");
        }
    }

    fn delete(&mut self, ctx: &mut Ctx, name: &str) {
        match ctx.store.launcher_delete(name) {
            Ok(_) => {
                self.toast(format!("Deleted {name}"));
                self.reload(ctx);
            }
            Err(e) => self.toast(format!("Can't delete {name}: {e}")),
        }
    }

    fn ask_delete(&mut self, name: &str) {
        if self.presets.len() <= 1 {
            self.toast("The last profile can't be deleted: add another first");
        } else {
            self.confirm = Some(Confirm {
                name: name.to_string(),
                step: 0,
                since: self.now,
            });
        }
    }

    pub fn update(&mut self, ctx: &mut Ctx, inputs: &[Input]) -> Next {
        self.now = ctx.now;
        if ctx.launchers_changed {
            self.reload(ctx);
        }
        if self
            .toast
            .as_ref()
            .is_some_and(|t| ctx.now - t.1 > TOAST_SECS)
        {
            self.toast = None;
        }
        if let Some(c) = &self.confirm {
            if ctx.now - c.since > CONFIRM_SECS {
                self.confirm = None;
                self.toast("Delete timed out");
            }
        }
        let next = self.update_mouse(ctx);
        if !matches!(next, Next::Stay) {
            return next;
        }
        for i in inputs {
            if self.confirm.is_some() {
                self.update_confirm(ctx, i);
                continue;
            }
            if self.pick.is_some() {
                match self.update_pick(ctx, i) {
                    Next::Stay => continue,
                    n => return n,
                }
            }
            let n = self.update_input(ctx, i);
            if !matches!(n, Next::Stay) {
                return n;
            }
        }
        // Holding Back quits (a tap never does: Esc is also Back).
        if let Some(FlowCommand::QuitGame) = self.flow.update(FlowScreen::Wheel, ctx.now) {
            return Next::Quit;
        }
        // Hold Start (Unlocked): edit.
        if ctx.unlocked && self.pick.is_none() && self.confirm.is_none() {
            if let Some(since) = self.start.since {
                if !self.start.consumed && ctx.now - since >= HOLD {
                    self.start.consumed = true;
                    if let Some(l) = self.current_preset() {
                        return Next::EditPreset(Some(l.name.clone()));
                    }
                }
            }
        }
        Next::Stay
    }

    fn update_input(&mut self, ctx: &mut Ctx, i: &Input) -> Next {
        let p1 = i.player == 1;
        // Start / Back: the flow controller decides Back + Start and a held
        // Back (quit; see `update`). A tap of Back does nothing here but
        // say how to quit.
        if matches!(i.action, Action::Start | Action::Back) {
            let cmd = self
                .flow
                .input(FlowScreen::Wheel, i.player, i.action, i.pressed, i.time);
            match cmd {
                Some(FlowCommand::QuitGame) => return Next::Quit,
                Some(FlowCommand::Back) => {
                    self.toast("Hold BACK to quit");
                    return Next::Stay;
                }
                _ => {}
            }
            if i.action == Action::Back {
                return Next::Stay;
            }
            if !ctx.unlocked {
                return match cmd {
                    Some(FlowCommand::PlaySong) => self.activate(ctx),
                    _ => Next::Stay,
                };
            }
            // Unlocked: a tap acts on release, a hold edits.
            if i.pressed {
                self.start = Held {
                    since: Some(i.time),
                    consumed: false,
                };
                return Next::Stay;
            }
            let tap = self.start.since.is_some() && !self.start.consumed;
            self.start = Held::default();
            if tap && p1 {
                return self.activate(ctx);
            }
            return Next::Stay;
        }
        if !i.pressed {
            return Next::Stay;
        }
        match i.action {
            // Harder presets are higher up.
            Action::Up => self.move_cursor(ctx, 1),
            Action::Down => self.move_cursor(ctx, -1),
            Action::PrevGroup => {
                self.cursor = Item::Preset(self.presets.len().saturating_sub(1));
            }
            Action::NextGroup => self.cursor = Item::Preset(0),
            Action::Left if matches!(self.cursor, Item::Preset(_)) => self.cycle_mode(-1),
            Action::Right if matches!(self.cursor, Item::Preset(_)) => self.cycle_mode(1),
            _ => {}
        }
        Next::Stay
    }

    // ---- mouse ----------------------------------------------------------------------

    fn settings_button(&self) -> Rect {
        Rect::new(LEFT_X + 140.0, self.left_header_y() + 60.0, 150.0, 44.0)
    }

    fn left_header_y(&self) -> f32 {
        PAD_TOP + LOGO_H + 56.0
    }

    /// Edit / Delete buttons shown on a hovered row (Unlocked).
    fn row_buttons(r: Rect) -> [Rect; 2] {
        let y = r.y - 16.0;
        [
            Rect::new(r.x + r.w - 236.0, y, 104.0, 34.0),
            Rect::new(r.x + r.w - 122.0, y, 110.0, 34.0),
        ]
    }

    /// Mode tiles of the open row: a centred row under its top line.
    fn mode_tiles(&self, r: Rect) -> Vec<(PlayMode, Rect)> {
        let n = self.modes.len() as f32;
        let total = n * TILE_W + (n - 1.0).max(0.0) * 12.0;
        // Content box: 4 px border, 30 px left and 22 px right padding.
        let (cx0, cx1) = (r.x + 34.0, r.x + r.w - 26.0);
        let x0 = cx0 + ((cx1 - cx0) - total) * 0.5;
        self.modes
            .iter()
            .enumerate()
            .map(|(k, m)| {
                (
                    *m,
                    Rect::new(x0 + k as f32 * (TILE_W + 12.0), r.y + 100.0, TILE_W, TILE_H),
                )
            })
            .collect()
    }

    fn confirm_rects(&self) -> ([Rect; 3], Rect) {
        let dw = 820.0;
        let x = (W - dw) * 0.5;
        let top = H * 0.5 - 250.0;
        let keys = [0, 1, 2].map(|k| {
            Rect::new(
                W * 0.5 - 192.0 + k as f32 * 144.0,
                top + 210.0,
                120.0,
                120.0,
            )
        });
        let cancel = Rect::new(W * 0.5 - 70.0, top + 420.0, 140.0, 46.0);
        let _ = x;
        (keys, cancel)
    }

    fn update_mouse(&mut self, ctx: &mut Ctx) -> Next {
        let ptr = ctx.pointer.pos;
        if self.confirm.is_some() {
            if let Some(c) = ctx.pointer.take_click() {
                let (keys, cancel) = self.confirm_rects();
                if cancel.contains(c) {
                    self.confirm = None;
                } else if let Some(k) = keys.iter().position(|r| r.contains(c)) {
                    let i = Input {
                        player: 1,
                        side: 0,
                        action: CONFIRM_KEYS[k],
                        pressed: true,
                        time: ctx.now,
                        age: 0.0,
                    };
                    self.update_confirm(ctx, &i);
                }
            }
            if ctx.pointer.take_right_click() {
                self.confirm = None;
            }
            return Next::Stay;
        }
        if ctx.pointer.take_right_click() && self.pick.is_some() {
            self.pick_back();
        }
        let scroll = ctx.pointer.take_scroll();
        if scroll != 0 {
            match self.pick.as_mut() {
                Some(p) => {
                    let n = self.presets.len() as i32;
                    let c = &mut p.cursors[p.turn];
                    *c = (*c as i32 - scroll).clamp(0, (n - 1).max(0)) as usize;
                }
                // Wheel down = down the screen = easier.
                None => self.move_cursor(ctx, -scroll),
            }
        }
        let Some(click) = ctx.pointer.take_click() else {
            return Next::Stay;
        };
        if self.pick.is_none() && ctx.unlocked && self.settings_button().contains(click) {
            return Next::Settings;
        }
        if self.pick.is_some() && self.undo_button().contains(click) {
            self.pick_back();
            return Next::Stay;
        }
        for rb in self.layout(ctx) {
            if !rb.rect.contains(click) {
                continue;
            }
            if self.pick.is_some() {
                if rb.open {
                    if let Some((m, _)) = self
                        .mode_tiles(rb.rect)
                        .into_iter()
                        .find(|(_, r)| r.contains(click))
                    {
                        self.pick_set_mode(m);
                        return Next::Stay;
                    }
                }
                // One click picks the preset for whoever's turn it is.
                if let (Item::Preset(i), Some(p)) = (rb.item, self.pick.as_mut()) {
                    p.cursors[p.turn] = i;
                    return self.pick_lock_in(ctx);
                }
                return Next::Stay;
            }
            if let Item::Preset(i) = rb.item {
                if ctx.unlocked && hit(ptr, rb.rect) {
                    let [edit, del] = Self::row_buttons(rb.rect);
                    if edit.contains(click) {
                        return Next::EditPreset(Some(self.presets[i].name.clone()));
                    }
                    if del.contains(click) {
                        let name = self.presets[i].name.clone();
                        self.ask_delete(&name);
                        return Next::Stay;
                    }
                }
            }
            if rb.open {
                for (m, r) in self.mode_tiles(rb.rect) {
                    if r.contains(click) {
                        // Clicking a mode on the selected preset goes (or
                        // locks in P1 in a multiplayer mode).
                        self.mode = m;
                        self.cursor = rb.item;
                        return self.activate(ctx);
                    }
                }
            }
            // "+ New preset" is a button: one click opens it. In a
            // multiplayer mode one click is P1's pick.
            let multi = self.current_mode().players() > 1 && matches!(rb.item, Item::Preset(_));
            if self.cursor == rb.item || ctx.pointer.double || rb.item == Item::New || multi {
                self.cursor = rb.item;
                return self.activate(ctx);
            }
            self.cursor = rb.item;
            return Next::Stay;
        }
        // The edit/delete pills sit just above the row's edge.
        if ctx.unlocked && self.pick.is_none() {
            for rb in self.layout(ctx) {
                if let Item::Preset(i) = rb.item {
                    let [edit, del] = Self::row_buttons(rb.rect);
                    if edit.contains(click) {
                        return Next::EditPreset(Some(self.presets[i].name.clone()));
                    }
                    if del.contains(click) {
                        let name = self.presets[i].name.clone();
                        self.ask_delete(&name);
                    }
                }
            }
        }
        Next::Stay
    }

    // ---- layout -------------------------------------------------------------------

    /// The selected item for layout: the current turn's cursor while picking.
    fn layout_cursor(&self) -> Item {
        match &self.pick {
            Some(p) => Item::Preset(p.cursors[p.turn]),
            None => self.cursor,
        }
    }

    /// Rows top to bottom: hardest preset first, "+ New preset" last.
    fn layout(&self, ctx: &Ctx) -> Vec<RowBox> {
        let n = self.presets.len();
        let sel = self.layout_cursor();
        let new_row = ctx.unlocked && self.pick.is_none();
        let mut items: Vec<Item> = (0..n).rev().map(Item::Preset).collect();
        if new_row {
            items.push(Item::New);
        }
        let avail = LIST_BOTTOM - LIST_TOP;
        let heights = |k: f32, gap: f32| -> (Vec<f32>, f32) {
            let hs: Vec<f32> = items
                .iter()
                .map(|it| match it {
                    Item::New => ROW_NEW * k.max(0.74),
                    Item::Preset(_) if *it == sel => ROW_SEL,
                    _ => ROW * k,
                })
                .collect();
            let total = hs.iter().sum::<f32>() + gap * (hs.len()) as f32 + HEADER_H;
            (hs, total)
        };
        let (mut k, mut gap) = (1.0, GAP);
        let (mut hs, mut total) = heights(k, gap);
        if total > avail {
            (k, gap) = (0.6, 6.0);
            (hs, total) = heights(k, gap);
        }
        // Centre when it fits; else scroll so the selection stays in view.
        let mut y = if total <= avail {
            LIST_TOP + (avail - total) * 0.5
        } else {
            let idx = items.iter().position(|it| *it == sel).unwrap_or(0);
            let before: f32 = HEADER_H + gap + hs[..idx].iter().sum::<f32>() + gap * idx as f32;
            let want = LIST_TOP + avail * 0.5 - (before + hs[idx] * 0.5);
            want.clamp(LIST_BOTTOM - total, LIST_TOP)
        };
        y += HEADER_H + gap;
        let mut out = Vec::with_capacity(items.len());
        let last = n.saturating_sub(1).max(1) as f32;
        for (it, h) in items.iter().zip(hs) {
            let t = match it {
                Item::Preset(i) if n > 1 => (n - 1 - i) as f32 / last,
                _ => 0.4,
            };
            out.push(RowBox {
                item: *it,
                rect: Rect::new(LIST_X, y, LIST_R - LIST_X, h),
                open: *it == sel && matches!(it, Item::Preset(_)),
                k,
                t,
            });
            y += h + gap;
        }
        out
    }

    /// Chip width on the shared difficulty track (the mockup's
    /// `min(54, 800 / meters)`).
    /// The track fits between the LEARNED SKILL column and the row's right
    /// edge (Lee, Dec 20: low bands on a long track ran over the Fitness /
    /// Technical numbers).
    fn chip_w(&self) -> f32 {
        let n = f32::from(self.track.1 - self.track.0 + 1);
        (STRIP_ROOM / n).floor().min(54.0)
    }

    // ---- drawing --------------------------------------------------------------------

    pub fn draw(&self, ctx: &Ctx, frame: &mut Frame<'_>) {
        frame.rect(Rect::new(0.0, 0.0, W, H), pal().menu_background);
        self.draw_left(ctx, frame);
        self.draw_rail(ctx, frame);
        let rows = self.layout(ctx);
        self.draw_header(ctx, frame, &rows);
        for rb in &rows {
            if rb.rect.y + rb.rect.h < 0.0 || rb.rect.y > H {
                continue;
            }
            match rb.item {
                Item::Preset(i) => self.draw_row(ctx, frame, rb, i),
                Item::New => self.draw_new_row(ctx, frame, rb),
                Item::Settings => {}
            }
        }
        if let Some((msg, _)) = &self.toast {
            self.draw_toast(ctx, frame, msg);
        }
        if let Some(c) = &self.confirm {
            self.draw_confirm(ctx, frame, c);
        }
        ui::quit_hold(frame, &ctx.fonts, self.flow.quit_progress(ctx.now));
    }

    fn draw_left(&self, ctx: &Ctx, frame: &mut Frame<'_>) {
        let f = &ctx.fonts;
        // The logo, fitted into its box (the real one fills it exactly).
        if let Some(logo) = ctx.logo {
            let (w, h) = match logo.height_for(LEFT_W) {
                h if h <= LOGO_H => (LEFT_W, h),
                _ => (LOGO_H * LEFT_W / logo.height_for(LEFT_W), LOGO_H),
            };
            let mut s = Sprite::new(
                logo.texture,
                [LEFT_X + LEFT_W * 0.5, PAD_TOP + LOGO_H * 0.5],
                [w, h],
            );
            s.color = Color::WHITE;
            frame.sprite(&s);
        }
        let mut y = self.left_header_y();
        // Whose turn it is, in their colour.
        let (turn, players) = match &self.pick {
            Some(p) => (Some(p.turn), p.cursors.len()),
            None => {
                let n = usize::from(self.current_mode().players());
                ((n > 1).then_some(0), n)
            }
        };
        match turn {
            Some(t) => {
                let c = player_color(t + 1);
                let tag = format!("P{}", t + 1);
                let tw = frame.measure_text(f.bold, &tag, 32.0)[0] + 24.0;
                let pill = Rect::new(LEFT_X, y - 2.0, tw, 50.0);
                frame.round_rect(pill, 12.0, c);
                ui::label(
                    frame,
                    f.bold,
                    &tag,
                    pill.x + tw * 0.5,
                    pill.y + 25.0,
                    32.0,
                    pal().menu_background,
                    Align::Center,
                );
                let text =
                    theme::fit_text(frame, f.bold, "pick your profile", 30.0, LEFT_W - tw - 14.0);
                ui::label(
                    frame,
                    f.bold,
                    &text,
                    LEFT_X + tw + 14.0,
                    pill.y + 25.0,
                    30.0,
                    c,
                    Align::Left,
                );
            }
            None => frame.text(
                f.bold,
                "Who\u{2019}s playing?",
                [LEFT_X, y],
                &ui::ts(44.0, pal().text, Align::Left),
            ),
        }
        y += 62.0;
        if ctx.unlocked {
            // UNLOCKED badge + Settings button.
            let bw = ui::spaced_width(frame, f.bold, "UNLOCKED", 15.0, 3.0) + 20.0;
            let badge = Rect::new(LEFT_X, y + 4.0, bw, 34.0);
            frame.round_rect(badge, 8.0, pal().text);
            ui::spaced(
                frame,
                f.bold,
                "UNLOCKED",
                badge.x + 10.0,
                badge.y + 17.0,
                15.0,
                3.0,
                pal().menu_background,
                Align::Left,
            );
            let sb = self.settings_button();
            let hot = hit(ctx.pointer.pos, sb) || self.cursor == Item::Settings;
            let focused = self.cursor == Item::Settings && self.pick.is_none();
            ui::card(
                frame,
                sb,
                12.0,
                if hot { pal().card_selected } else { pal().card },
                if focused { pal().accent } else { pal().text },
                if focused { 4.0 } else { 2.0 },
            );
            ui::gear(
                frame,
                [sb.x + 28.0, sb.y + 22.0],
                11.0,
                pal().text,
                if hot { pal().card_selected } else { pal().card },
            );
            ui::label(
                frame,
                f.bold,
                "Settings",
                sb.x + 48.0,
                sb.y + 22.0,
                19.0,
                pal().text,
                Align::Left,
            );
            y += 58.0;
        }
        // The step hint: a 5 px bar in the colour of whoever's turn it is.
        let hint = match (&self.pick, turn) {
            (Some(_), Some(t)) => format!(
                "P{n}\u{2019}s turn: click P{n}\u{2019}s profile. Or P{n} (or P1) moves with \u{25b2}\u{25bc} and presses Start.",
                n = t + 1
            ),
            (None, Some(_)) => format!(
                "Click a player, then click a play mode to lock in P1. Or \u{25b2}\u{25bc} to move, \u{25c0}\u{25b6} for mode, Start to lock in. Then P2{} pick{}.",
                if players > 2 { format!("-P{players}") } else { String::new() },
                if players > 2 { " in turn" } else { "s" }
            ),
            _ => "Click a player, then click a play mode to go. Or \u{25b2}\u{25bc} to move, \u{25c0}\u{25b6} for mode, Start to go.".to_string(),
        };
        y += 4.0;
        let bar = turn.map_or(pal().text, |t| player_color(t + 1));
        let lines = ui::wrap(frame, f.body, &hint, 21.0, LEFT_W - 19.0);
        let lh = 31.5;
        frame.rect(
            Rect::new(LEFT_X, y, 5.0, lines.len() as f32 * lh),
            if turn.is_some() || self.pick.is_none() {
                bar
            } else {
                pal().text
            },
        );
        for line in &lines {
            ui::label(
                frame,
                f.body,
                line,
                LEFT_X + 19.0,
                y + lh * 0.5,
                21.0,
                pal().text,
                Align::Left,
            );
            y += lh;
        }
        self.hint_bottom.set(y);
        if self.pick.is_some() {
            let ub = self.undo_button();
            let hot = hit(ctx.pointer.pos, ub);
            if hot {
                frame.round_rect(ub, 10.0, pal().card_selected);
            }
            frame.round_border(ub, 10.0, 2.0, pal().text);
            ui::label(
                frame,
                f.bold,
                "\u{25c0} Back: undo last pick",
                ub.x + ub.w * 0.5,
                ub.y + ub.h * 0.5,
                17.0,
                pal().text,
                Align::Center,
            );
        }

        // Key hints, bottom up: 136 px caps, 16 px apart, then the quit row
        // built from the live bindings ("BACK + START or ESC  Quit").
        let mut rows: Vec<(Cap<'_>, bool, &str)> = vec![
            (Cap::UpDown, false, "Player"),
            (Cap::LeftRight, false, "Play mode"),
            (Cap::Text("START"), true, "Go / lock in"),
        ];
        if self.pick.is_some() {
            rows[1] = (Cap::Text("BACK"), false, "Undo last pick");
        } else if ctx.unlocked {
            rows.push((Cap::Text("HOLD START"), false, "Edit profile"));
        }
        let step = 34.0 + 16.0;
        let quit_cy = H - PAD_BOTTOM - 17.0;
        let mut ry = quit_cy - rows.len() as f32 * step;
        let below = if self.pick.is_some() {
            self.undo_button().y + self.undo_button().h
        } else {
            self.hint_bottom.get()
        };
        self.draw_sponsor(ctx, frame, below + 28.0, ry - 17.0 - 34.0);
        for (cap, filled, text) in rows {
            ui::keycap(frame, f, LEFT_X, ry, cap, filled, 136.0);
            ui::label(
                frame,
                f.body,
                text,
                LEFT_X + 136.0 + 14.0,
                ry,
                20.0,
                pal().muted,
                Align::Left,
            );
            ry += step;
        }
        let caps = quit_caps(&ctx.footer);
        let mut x = LEFT_X;
        for (k, c) in caps.iter().enumerate() {
            if k > 0 {
                ui::label(
                    frame,
                    f.body,
                    "or",
                    x,
                    quit_cy,
                    16.0,
                    pal().muted,
                    Align::Left,
                );
                x += frame.measure_text(f.body, "or", 16.0)[0] + 10.0;
            }
            x += ui::keycap(frame, f, x, quit_cy, Cap::Text(c), false, 0.0) + 10.0;
        }
        ui::label(
            frame,
            f.body,
            "Quit",
            x,
            quit_cy,
            20.0,
            pal().muted,
            Align::Left,
        );
    }

    /// "BROUGHT TO YOU BY" the PactoTech logo and a line about its hardware
    /// (Lee, Dec 20), bottom-aligned in the left column's free space
    /// between `top` and `bottom`; left out when it doesn't fit.
    fn draw_sponsor(&self, ctx: &Ctx, frame: &mut Frame<'_>, top: f32, bottom: f32) {
        let Some(logo) = ctx.sponsor_logo else {
            return;
        };
        let f = &ctx.fonts;
        let w = 230.0;
        let lh = 24.0;
        let lines = ui::wrap(
            frame,
            f.body,
            "Check out arcade encoders and LED controllers at store.pactotech.com",
            17.0,
            LEFT_W,
        );
        let logo_h = logo.height_for(w);
        let h = 16.0 + 14.0 + logo_h + 14.0 + lines.len() as f32 * lh;
        if bottom - top < h {
            return;
        }
        let mut y = bottom - h;
        ui::spaced(
            frame,
            f.bold,
            "BROUGHT TO YOU BY",
            LEFT_X,
            y + 8.0,
            13.0,
            3.0,
            pal().muted,
            Align::Left,
        );
        y += 30.0;
        let mut s = Sprite::new(
            logo.texture,
            [LEFT_X + w * 0.5, y + logo_h * 0.5],
            [w, logo_h],
        );
        s.color = Color::WHITE;
        frame.sprite(&s);
        y += logo_h + 14.0;
        for line in &lines {
            ui::label(
                frame,
                f.body,
                line,
                LEFT_X,
                y + lh * 0.5,
                17.0,
                pal().muted,
                Align::Left,
            );
            y += lh;
        }
    }

    /// "◀ Back: undo last pick" under the hint while players pick.
    fn undo_button(&self) -> Rect {
        Rect::new(LEFT_X, self.hint_bottom.get() + 12.0, 250.0, 38.0)
    }

    fn draw_rail(&self, ctx: &Ctx, frame: &mut Frame<'_>) {
        let f = &ctx.fonts;
        let cx = RAIL_X + 14.0;
        let top = PAD_TOP + 10.0;
        let bottom = H - PAD_BOTTOM - 10.0;
        let harder = ui::spaced_width(frame, f.bold, "HARDER", 14.0, 3.0);
        let easier = ui::spaced_width(frame, f.bold, "EASIER", 14.0, 3.0);
        let mid = frame.cap_middle(f.bold, 14.0);
        // Read bottom to top, like the mockup's rotated labels.
        let angle = -std::f32::consts::FRAC_PI_2;
        let draw_v = |frame: &mut Frame<'_>, s: &str, y_bottom: f32| {
            let mut y = y_bottom;
            let mut buf = [0u8; 4];
            for ch in s.chars() {
                let g = ch.encode_utf8(&mut buf);
                let w = frame.measure_text(f.bold, g, 14.0)[0];
                frame.text_rotated(
                    f.bold,
                    g,
                    [cx - mid, y],
                    &ui::ts(14.0, pal().faint, Align::Left),
                    angle,
                );
                y -= w + 3.0;
            }
        };
        draw_v(frame, "HARDER", top + harder);
        draw_v(frame, "EASIER", bottom);
        frame.rect(
            Rect::new(
                cx - 1.0,
                top + harder + 14.0,
                2.0,
                bottom - easier - 14.0 - (top + harder + 14.0),
            ),
            pal().border,
        );
    }

    /// PLAYER · SPEED · LEARNED SKILL · DIFFICULTY above the rows (DIFFICULTY centred over
    /// the strip).
    fn draw_header(&self, ctx: &Ctx, frame: &mut Frame<'_>, rows: &[RowBox]) {
        let Some(first) = rows.first() else { return };
        let gap = if first.k < 1.0 { 6.0 } else { GAP };
        let cy = first.rect.y - gap - 9.0;
        if cy < 0.0 {
            return;
        }
        let f = &ctx.fonts;
        let x = LIST_X + 32.0;
        let c = pal().text;
        ui::spaced(frame, f.xbold, "PLAYER", x, cy, 16.0, 4.0, c, Align::Left);
        ui::spaced(
            frame,
            f.xbold,
            "LEARNED SKILL",
            x + COL_NAME + COL_SPEED,
            cy,
            16.0,
            4.0,
            c,
            Align::Left,
        );
        ui::spaced(
            frame,
            f.xbold,
            "SPEED",
            x + COL_NAME,
            cy,
            16.0,
            4.0,
            c,
            Align::Left,
        );
        let n = f32::from(self.track.1 - self.track.0 + 1);
        let strip_w = self.chip_w() * n;
        let right = LIST_R - 24.0;
        ui::spaced(
            frame,
            f.xbold,
            "DIFFICULTY",
            right - strip_w * 0.5,
            cy,
            16.0,
            4.0,
            c,
            Align::Center,
        );
    }

    fn draw_row(&self, ctx: &Ctx, frame: &mut Frame<'_>, rb: &RowBox, i: usize) {
        let f = &ctx.fonts;
        let l = &self.presets[i];
        let r = rb.rect;
        let on = rb.open;
        let hovered = hit(ctx.pointer.pos, r) && self.confirm.is_none();
        let fk = if on { 1.0 } else { rb.k };
        // Whose cursor / lock-in is on this row.
        let mut tags: Vec<(String, Color)> = Vec::new();
        let mut border = if on {
            (pal().accent, 4.0)
        } else if hovered {
            (pal().keycap, 2.0)
        } else {
            (pal().border, 2.0)
        };
        match &self.pick {
            Some(p) => {
                for (pl, &c) in p.cursors.iter().enumerate() {
                    if c != i || pl > p.turn {
                        continue;
                    }
                    let locked = pl < p.turn;
                    tags.push((
                        format!("P{}{}", pl + 1, if locked { " \u{2713}" } else { "" }),
                        player_color(pl + 1),
                    ));
                    if !locked {
                        border = (player_color(pl + 1), 4.0);
                    }
                }
            }
            None if on => tags.push(("P1".into(), player_color(1))),
            None => {}
        }
        let fill = if on { pal().card_selected } else { pal().card };
        ui::card(frame, r, 20.0, fill, border.0, border.1);

        // Top line: name, speed mod, difficulty strip (columns from the
        // header). Inside a 4 px (selected) or 2 px border.
        let bw = if on { 4.0 } else { 2.0 };
        let top_h = if on { 96.0 } else { r.h - 2.0 * bw };
        let cy = r.y + bw + top_h * 0.5;
        let name_px = 27.0 * fk.max(0.75);
        let name = theme::fit_text(frame, f.bold, &l.name, name_px, COL_NAME - 12.0);
        let x = r.x + 30.0;
        let (skill, keyboard) = self
            .skills
            .get(i)
            .map_or((None, false), |&(s, k)| (Some(s), k));
        // The profile's tag under its name (rows tall enough for it).
        let tag = (fk >= 0.7).then(|| profile_tag(l, skill)).flatten();
        let name_cy = if tag.is_some() { cy - 13.0 * fk } else { cy };
        ui::label(
            frame,
            f.bold,
            &name,
            x,
            name_cy,
            name_px,
            pal().text,
            Align::Left,
        );
        if let Some((t, sub, c)) = tag {
            let tp = 13.0;
            let tw = ui::spaced_width(frame, f.xbold, t, tp, 1.5) + 16.0;
            let tr = Rect::new(x, name_cy + name_px * 0.5 + 4.0, tw, 22.0);
            frame.round_border(tr, 6.0, 1.5, c);
            ui::spaced(
                frame,
                f.xbold,
                t,
                tr.x + 8.0,
                tr.y + 11.0,
                tp,
                1.5,
                c,
                Align::Left,
            );
            if let Some(sub) = sub {
                ui::spaced(
                    frame,
                    f.bold,
                    &sub,
                    tr.x + tw + 8.0,
                    tr.y + 11.0,
                    12.0,
                    1.0,
                    c,
                    Align::Left,
                );
            }
        }
        // LEARNED SKILL: Fitness (pink) over Technical (cyan).
        // A fixed profile with no songs yet shows dashes.
        if let Some(sk) = skill {
            let none_yet = sk.songs == 0 && !l.adaptive();
            let sx = x + COL_NAME + COL_SPEED;
            let lp = 12.0 * kk_of(fk);
            let vp = 24.0 * kk_of(fk);
            let dy = 17.0 * kk_of(fk);
            for (k, (label, v, c)) in [
                ("FITNESS", sk.fitness, Color::hex(0xEC008C)),
                ("TECHNICAL", sk.technical, Color::hex(0x3FD4E8)),
            ]
            .into_iter()
            .enumerate()
            {
                let ly = cy + if k == 0 { -dy } else { dy };
                let (txt, col) = if none_yet || (keyboard && k == 0) {
                    ("\u{2014}".to_string(), pal().faint)
                } else {
                    (format!("{v:.1}"), pal().text)
                };
                ui::spaced(frame, f.xbold, label, sx, ly, lp, 1.5, c, Align::Left);
                ui::label(
                    frame,
                    f.heavy,
                    &txt,
                    sx + 120.0 * kk_of(fk),
                    ly,
                    vp,
                    col,
                    Align::Left,
                );
            }
        }
        let hc = speed_ramp(rb.t);
        let mod_px = 50.0 * fk;
        let m = l.speed_mod.to_string();
        let mod_txt = theme::fit_text(frame, f.heading, &m, mod_px, COL_SPEED - 6.0);
        ui::label(
            frame,
            f.heading,
            &mod_txt,
            x + COL_NAME,
            cy,
            mod_px,
            hc,
            Align::Left,
        );
        let kk = fk.max(0.7);
        let chip_w = self.chip_w() * kk;
        ui::difficulty_strip(
            frame,
            f,
            r.x + r.w - 22.0,
            cy,
            (l.min, l.nominal, l.max),
            self.track,
            chip_w,
            64.0 * kk,
            hc,
        );

        // Mode tiles on the open row.
        if on {
            let mode = match &self.pick {
                Some(p) => p.mode,
                None => self.current_mode(),
            };
            for (m, t) in self.mode_tiles(r) {
                let sel = m == mode;
                let hot = hit(ctx.pointer.pos, t) && self.pick.is_none();
                let (bg, bc, bw) = if sel {
                    (pal().selection, pal().accent, 3.0)
                } else if hot {
                    (pal().card_selected, pal().keycap, 2.0)
                } else {
                    (pal().tile, pal().border_strong, 2.0)
                };
                ui::card(frame, t, 16.0, bg, bc, bw);
                // Icon (84) + 8 + label, centred in the tile.
                ui::pad_diagram(frame, t.x + (t.w - 84.0) * 0.5, t.y + 15.5, 1.0, m);
                let lab = if m == PlayMode::TwoPlayerDouble {
                    "2P DBL"
                } else {
                    m.label()
                };
                ui::spaced(
                    frame,
                    f.xbold,
                    lab,
                    t.x + t.w * 0.5,
                    t.y + 117.0,
                    16.0,
                    1.0,
                    if sel { pal().text } else { pal().label },
                    Align::Center,
                );
            }
            // Hold progress (Unlocked): edit.
            if ctx.unlocked && self.pick.is_none() {
                for (h, c) in [(&self.start, pal().accent)] {
                    if let (Some(since), false) = (h.since, h.consumed) {
                        let p = ((self.now - since) / HOLD).clamp(0.0, 1.0) as f32;
                        if p > 0.15 {
                            frame.rect(
                                Rect::new(r.x + 20.0, r.y + r.h - 10.0, (r.w - 40.0) * p, 4.0),
                                c,
                            );
                        }
                    }
                }
            }
        }

        // Player tags at the top-left corner.
        let mut tx = r.x - 14.0;
        for (t, c) in &tags {
            let w = frame.measure_text(f.heavy, t, 15.0)[0] + 18.0;
            let tr = Rect::new(tx, r.y - 14.0, w, 25.0);
            frame.round_rect(tr, 8.0, *c);
            ui::label(
                frame,
                f.heavy,
                t,
                tr.x + w * 0.5,
                tr.y + 12.5,
                15.0,
                pal().menu_background,
                Align::Center,
            );
            tx += w + 6.0;
        }

        // Edit / Delete on hover (Unlocked).
        if ctx.unlocked && hovered && self.pick.is_none() {
            let [edit, del] = Self::row_buttons(r);
            for (b, t, danger) in [(edit, "EDIT", false), (del, "DELETE", true)] {
                let hot = hit(ctx.pointer.pos, b);
                let protected = danger && self.presets.len() <= 1;
                let bg = if hot && !protected {
                    if danger {
                        pal().accent
                    } else {
                        pal().text
                    }
                } else {
                    pal().field_button
                };
                let fg = if hot && !protected && !danger {
                    pal().menu_background
                } else if protected {
                    pal().faint
                } else {
                    pal().text
                };
                frame.round_rect(b, 9.0, bg);
                frame.round_border(
                    b,
                    9.0,
                    2.0,
                    if protected {
                        pal().border_strong
                    } else {
                        pal().keycap
                    },
                );
                ui::spaced(
                    frame,
                    f.bold,
                    t,
                    b.x + b.w * 0.5,
                    b.y + b.h * 0.5,
                    14.0,
                    2.0,
                    fg,
                    Align::Center,
                );
            }
        }
    }

    fn draw_new_row(&self, ctx: &Ctx, frame: &mut Frame<'_>, rb: &RowBox) {
        // 30 px plus, 16 gap, 24 px label (the mockup's "+ New preset").
        let f = &ctx.fonts;
        let r = rb.rect;
        let focused = self.cursor == Item::New;
        let hovered = hit(ctx.pointer.pos, r);
        if focused || hovered {
            frame.round_rect(r, 20.0, pal().card);
        }
        if focused {
            frame.round_border(r, 20.0, 4.0, pal().accent);
        } else {
            ui::dashed_border(frame, r, 20.0, 3.0, pal().text);
        }
        let tw = frame.measure_text(f.bold, "New profile", 24.0)[0];
        let x0 = r.x + (r.w - tw - 46.0) * 0.5;
        let cy = r.y + r.h * 0.5;
        ui::plus(frame, [x0 + 15.0, cy], 21.0, 4.5, pal().accent);
        ui::label(
            frame,
            f.bold,
            "New profile",
            x0 + 46.0,
            cy,
            24.0,
            pal().text,
            Align::Left,
        );
    }

    fn draw_toast(&self, ctx: &Ctx, frame: &mut Frame<'_>, msg: &str) {
        let f = &ctx.fonts;
        let w = frame.measure_text(f.body, msg, 22.0)[0] + 56.0;
        let r = Rect::new((W - w) * 0.5, H - 60.0 - 60.0, w, 60.0);
        ui::card(frame, r, 16.0, pal().card, pal().accent, 2.0);
        ui::label(
            frame,
            f.body,
            msg,
            W * 0.5,
            r.y + 30.0,
            22.0,
            pal().text,
            Align::Center,
        );
    }

    fn draw_confirm(&self, ctx: &Ctx, frame: &mut Frame<'_>, c: &Confirm) {
        let f = &ctx.fonts;
        frame.rect(Rect::new(0.0, 0.0, W, H), pal().background.with_alpha(0.85));
        let dw = 820.0;
        let top = H * 0.5 - 250.0;
        let d = Rect::new((W - dw) * 0.5, top - 40.0, dw, 560.0);
        ui::card(frame, d, 36.0, pal().card, pal().accent, 6.0);
        let l = self.presets.iter().find(|l| l.name == c.name);
        ui::label(
            frame,
            f.bold,
            &format!("Delete {}?", c.name),
            W * 0.5,
            top + 30.0,
            40.0,
            pal().text,
            Align::Center,
        );
        if let Some(l) = l {
            ui::label(
                frame,
                f.body,
                &format!(
                    "{} \u{b7} {}, nominal {}",
                    l.speed_mod,
                    l.range_label(),
                    l.nominal
                ),
                W * 0.5,
                top + 90.0,
                24.0,
                pal().text,
                Align::Center,
            );
        }
        ui::label(
            frame,
            f.body,
            "Press these in order to confirm",
            W * 0.5,
            top + 150.0,
            22.0,
            pal().label,
            Align::Center,
        );
        let (keys, cancel) = self.confirm_rects();
        for (k, r) in keys.iter().enumerate() {
            let done = k < c.step;
            let cur = k == c.step;
            let hot = hit(ctx.pointer.pos, *r);
            let bg = if done {
                pal().accent
            } else if hot {
                pal().card_selected
            } else {
                pal().menu_background
            };
            frame.round_rect(*r, 24.0, if cur { pal().text } else { pal().border_strong });
            frame.round_rect(ui::inset(*r, 4.0), 20.0, bg);
            let dir = match CONFIRM_KEYS[k] {
                Action::Left => Dir::Left,
                Action::Up => Dir::Up,
                _ => Dir::Down,
            };
            let col = if k <= c.step {
                pal().text
            } else {
                Color::hex(0x5A5A66)
            };
            ui::block_arrow(frame, [r.x + r.w * 0.5, r.y + r.h * 0.5], 64.0, dir, col);
        }
        let left = (CONFIRM_SECS - (self.now - c.since)).max(0.0);
        let bar = Rect::new(d.x + 56.0, top + 352.0, dw - 112.0, 10.0);
        frame.round_rect(bar, 5.0, Color::hex(0x2E2E36));
        frame.round_rect(
            Rect::new(bar.x, bar.y, bar.w * (left / CONFIRM_SECS) as f32, bar.h),
            5.0,
            pal().accent,
        );
        ui::label(
            frame,
            f.body,
            &format!(
                "{} s left \u{b7} any other button cancels",
                left.ceil() as u32
            ),
            W * 0.5,
            top + 392.0,
            20.0,
            pal().label,
            Align::Center,
        );
        let hot = hit(ctx.pointer.pos, cancel);
        ui::text_button(frame, f, cancel, "Cancel", 19.0, false, false, hot);
    }
}

/// The speed-mod colour ramp down the preset list ("depth" of the accent):
/// `t` = 0 at the top (hardest) to 1 at the bottom. The accent itself sits
/// at 0.4; rows above get darker shades, rows below lighter tints.
pub fn speed_ramp(t: f32) -> Color {
    let a = pal().accent;
    if t < 0.4 {
        a.lerp(Color::BLACK, (0.4 - t) / 0.4 * 0.16)
    } else {
        a.lerp(Color::WHITE, (t - 0.4) / 0.6 * 0.72)
    }
}

/// Key caps for the quit hint from the live footer
/// (`Quit: Hold Esc  |  Pad: Back + Start` gives `BACK + START`,
/// `HOLD ESC`): pad combos first, like the mockup, then keys.
fn quit_caps(footer: &str) -> Vec<String> {
    let body = footer.strip_prefix("Quit:").unwrap_or(footer);
    let mut pads = Vec::new();
    let mut keys = Vec::new();
    for part in body.split('|').map(str::trim).filter(|p| !p.is_empty()) {
        match part.split_once(':') {
            Some((_, combo)) => {
                let c = combo.trim().to_uppercase();
                if !pads.contains(&c) {
                    pads.push(c);
                }
            }
            None => {
                let held = part.strip_prefix("Hold ").unwrap_or(part);
                keys.extend(
                    held.split('/')
                        .map(|k| format!("HOLD {}", k.trim().to_uppercase())),
                );
            }
        }
    }
    if keys.is_empty() && pads.is_empty() {
        keys.push("HOLD ESC".into());
    }
    pads.into_iter().chain(keys).collect()
}

/// Label scale for a row's skill column.
fn kk_of(fk: f32) -> f32 {
    fk.max(0.75)
}

/// A profile's tag under its name: ADAPTIVE (white), FIXED (grey), with
/// "LEARNING n/5" (yellow) while new or "SINGLE SESSION" (cyan) for
/// Guest - Beginner.
fn profile_tag(
    l: &Launcher,
    skill: Option<stepcraft_gameplay::skill::Skill>,
) -> Option<(&'static str, Option<String>, Color)> {
    use stepcraft_gameplay::skill::LEARNING_SONGS;
    if !l.adaptive() {
        return Some(("FIXED", None, Color::hex(0x8C8C99)));
    }
    if l.session_only() {
        return Some((
            "ADAPTIVE",
            Some("SINGLE SESSION".into()),
            Color::hex(0x3FD4E8),
        ));
    }
    let songs = skill.map_or(0, |s| s.songs);
    if songs < LEARNING_SONGS {
        return Some((
            "ADAPTIVE",
            Some(format!("LEARNING {songs}/{LEARNING_SONGS}")),
            Color::hex(0xFFD23F),
        ));
    }
    Some(("ADAPTIVE", None, Color::WHITE))
}

#[cfg(test)]
mod quit_caps_tests {
    #[test]
    fn quit_caps_hold() {
        assert_eq!(
            super::quit_caps("Quit: Hold Esc  |  Pad: Back + Start"),
            ["BACK + START", "HOLD ESC"]
        );
        assert_eq!(
            super::quit_caps("Quit: Hold Esc / Q"),
            ["HOLD ESC", "HOLD Q"]
        );
        assert_eq!(super::quit_caps(""), ["HOLD ESC"]);
    }
}
