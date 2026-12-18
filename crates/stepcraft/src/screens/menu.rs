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
//! Settings button above the hardest, hold Start to edit a preset and hold
//! Back to delete one (then Left, Up, Down within 10 s to confirm). The 1X
//! preset can't be deleted.
//!
//! Mouse: click a preset to select it, click it again (or double-click) to
//! go; click a mode tile; the wheel / a spinner move the cursor; in Unlocked,
//! hovering a row shows Edit / Delete buttons.

use stepcraft_config::bindings::{Action, PlayMode};
use stepcraft_config::launchers::PROTECTED_LAUNCHER;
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
const RAIL_X: f32 = LEFT_X + LEFT_W + 64.0;
const LIST_X: f32 = RAIL_X + 28.0 + 20.0 + 18.0;
const LIST_R: f32 = W - 64.0 - 4.0;
const LIST_TOP: f32 = PAD_TOP + 18.0;
const LIST_BOTTOM: f32 = H - PAD_BOTTOM - 6.0;
const ROW_SEL: f32 = 260.0;
const ROW: f32 = 104.0;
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
}

pub struct MenuScreen {
    /// Presets easiest first; drawn bottom-up.
    presets: Vec<Launcher>,
    modes: Vec<PlayMode>,
    default_mode: PlayMode,
    mode: PlayMode,
    cursor: Item,
    pick: Option<PlayerPick>,
    flow: FlowController,
    start: Held,
    back: Held,
    confirm: Option<Confirm>,
    toast: Option<(String, f64)>,
    now: f64,
    /// Shared track for the difficulty strips: 1..=max(11, highest max).
    track: (u8, u8),
}

impl MenuScreen {
    pub fn new(ctx: &mut Ctx) -> Self {
        let mut s = MenuScreen {
            presets: Vec::new(),
            modes: Vec::new(),
            default_mode: PlayMode::Solo,
            mode: PlayMode::Solo,
            cursor: Item::Preset(0),
            pick: None,
            flow: FlowController::default(),
            start: Held::default(),
            back: Held::default(),
            confirm: None,
            toast: None,
            now: ctx.now,
            track: (1, 11),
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
                FlowCommand::QuitGame if i.action == Action::Start => return Next::Quit,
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
        if name == PROTECTED_LAUNCHER {
            self.toast("1X 3-5 is always here and can't be deleted");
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
        // Holds (Unlocked): Start = edit, Back = delete.
        if ctx.unlocked && self.pick.is_none() && self.confirm.is_none() {
            if let Some(since) = self.start.since {
                if !self.start.consumed && ctx.now - since >= HOLD {
                    self.start.consumed = true;
                    if let Some(l) = self.current_preset() {
                        return Next::EditPreset(Some(l.name.clone()));
                    }
                }
            }
            if let Some(since) = self.back.since {
                if !self.back.consumed && ctx.now - since >= HOLD {
                    self.back.consumed = true;
                    if let Some(name) = self.current_preset().map(|l| l.name.clone()) {
                        self.ask_delete(&name);
                    }
                }
            }
        }
        Next::Stay
    }

    fn update_input(&mut self, ctx: &mut Ctx, i: &Input) -> Next {
        let p1 = i.player == 1;
        // Start / Back: the flow controller still decides Back + Start (quit).
        if matches!(i.action, Action::Start | Action::Back) {
            let start_held = self.start.since.is_some();
            let cmd = self
                .flow
                .input(FlowScreen::Wheel, i.player, i.action, i.pressed, i.time);
            if !ctx.unlocked {
                return match cmd {
                    Some(FlowCommand::QuitGame) => Next::Quit,
                    Some(FlowCommand::PlaySong) => self.activate(ctx),
                    _ => Next::Stay,
                };
            }
            // Unlocked: taps act on release, holds edit / delete.
            if matches!(cmd, Some(FlowCommand::QuitGame))
                && (i.action == Action::Start || start_held)
            {
                return Next::Quit;
            }
            let held = if i.action == Action::Start {
                &mut self.start
            } else {
                &mut self.back
            };
            if i.pressed {
                *held = Held {
                    since: Some(i.time),
                    consumed: false,
                };
                return Next::Stay;
            }
            let tap = held.since.is_some() && !held.consumed;
            *held = Held::default();
            if tap && p1 {
                return match i.action {
                    Action::Start => self.activate(ctx),
                    _ => Next::Quit,
                };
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
        PAD_TOP + LEFT_W * 264.0 / 683.0 + 64.0
    }

    /// Edit / Delete buttons shown on a hovered row (Unlocked).
    fn row_buttons(r: Rect) -> [Rect; 2] {
        let y = r.y - 16.0;
        [
            Rect::new(r.x + r.w - 236.0, y, 104.0, 34.0),
            Rect::new(r.x + r.w - 122.0, y, 110.0, 34.0),
        ]
    }

    fn mode_tiles(&self, r: Rect) -> Vec<(PlayMode, Rect)> {
        self.modes
            .iter()
            .enumerate()
            .map(|(k, m)| {
                (
                    *m,
                    Rect::new(
                        r.x + 30.0 + k as f32 * (TILE_W + 12.0),
                        r.y + 96.0,
                        TILE_W,
                        TILE_H,
                    ),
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
                        let again = self.mode == m;
                        self.mode = m;
                        if again && ctx.pointer.double {
                            return self.activate(ctx);
                        }
                        return Next::Stay;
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
            let total = hs.iter().sum::<f32>() + gap * (hs.len().saturating_sub(1)) as f32;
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
            let before: f32 = hs[..idx].iter().sum::<f32>() + gap * idx as f32;
            let want = LIST_TOP + avail * 0.5 - (before + hs[idx] * 0.5);
            want.clamp(LIST_BOTTOM - total, LIST_TOP)
        };
        let mut out = Vec::with_capacity(items.len());
        for (it, h) in items.iter().zip(hs) {
            out.push(RowBox {
                item: *it,
                rect: Rect::new(LIST_X, y, LIST_R - LIST_X, h),
                open: *it == sel && matches!(it, Item::Preset(_)),
                k,
            });
            y += h + gap;
        }
        out
    }

    // ---- drawing --------------------------------------------------------------------

    pub fn draw(&self, ctx: &Ctx, frame: &mut Frame<'_>) {
        frame.rect(Rect::new(0.0, 0.0, W, H), pal().menu_background);
        self.draw_left(ctx, frame);
        self.draw_rail(ctx, frame);
        let rows = self.layout(ctx);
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
    }

    fn draw_left(&self, ctx: &Ctx, frame: &mut Frame<'_>) {
        let f = &ctx.fonts;
        let logo_h = LEFT_W * 264.0 / 683.0;
        match ctx.logo {
            Some(t) => {
                let mut s = Sprite::new(
                    t,
                    [LEFT_X + LEFT_W * 0.5, PAD_TOP + logo_h * 0.5],
                    [LEFT_W, logo_h],
                );
                s.color = Color::WHITE;
                frame.sprite(&s);
            }
            None => theme::wordmark(frame, f.heading, [LEFT_X, PAD_TOP], 96.0),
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
                    theme::fit_text(frame, f.bold, "pick your preset", 30.0, LEFT_W - tw - 14.0);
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
                "Pick your preset",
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
        let hint = match (&self.pick, turn) {
            (Some(p), Some(t)) => {
                let done: Vec<String> = (0..t)
                    .map(|k| format!("P{} {}", k + 1, self.presets[p.cursors[k]].name))
                    .collect();
                format!(
                    "Picked: {}. P{n}: click a preset, or move with Up/Down on any controller and press Start. Back undoes the last pick.",
                    done.join(", "),
                    n = t + 1
                )
            }
            (None, Some(_)) => format!(
                "{} players pick one after another, P1 first: click a preset, or press Start on it. Then Player 1 picks the song.",
                players
            ),
            _ => "Hardest presets at the top, easiest at the bottom. Start takes you to the song wheel.".to_string(),
        };
        y += 14.0;
        for line in ui::wrap(frame, f.body, &hint, 21.0, LEFT_W) {
            frame.text(
                f.body,
                &line,
                [LEFT_X, y],
                &ui::ts(21.0, pal().muted, Align::Left),
            );
            y += 32.0;
        }

        // Key hints, bottom up.
        let mut rows: Vec<(Cap<'_>, bool, &str)> = vec![
            (Cap::UpDown, false, "Preset"),
            (Cap::LeftRight, false, "Play mode"),
            (Cap::Text("START"), true, "Go / pick"),
        ];
        if self.pick.is_some() {
            rows[1] = (Cap::Text("BACK"), false, "Undo last pick");
        } else if ctx.unlocked {
            rows.push((Cap::Text("HOLD START"), false, "Edit preset"));
            rows.push((Cap::Text("HOLD BACK"), false, "Delete preset"));
        }
        let quit_lines = ui::wrap(frame, f.body, &ctx.footer, 18.0, LEFT_W);
        let mut cy = H - PAD_BOTTOM - 17.0 - (quit_lines.len() as f32 - 1.0) * 26.0;
        let top = cy - rows.len() as f32 * 50.0;
        let mut ry = top;
        // One column width for every cap (the longest text sets it).
        let col = rows.iter().fold(88.0f32, |w, (cap, _, _)| match cap {
            Cap::Text(t) if t.chars().count() > 6 => {
                w.max(frame.measure_text(f.bold, t, 15.0)[0] + 24.0)
            }
            _ => w,
        });
        for (cap, filled, text) in rows {
            ui::keycap(frame, f, LEFT_X, ry, cap, filled, col);
            ui::label(
                frame,
                f.body,
                text,
                LEFT_X + col + 14.0,
                ry,
                20.0,
                pal().muted,
                Align::Left,
            );
            ry += 50.0;
        }
        for line in &quit_lines {
            ui::label(
                frame,
                f.body,
                line,
                LEFT_X,
                cy,
                18.0,
                pal().muted,
                Align::Left,
            );
            cy += 26.0;
        }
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

        // Top line: name, speed mod, DIFFICULTY strip.
        let top_h = if on { 96.0 } else { r.h };
        let cy = r.y + top_h * 0.5 + if on { 4.0 } else { 0.0 };
        let name_px = 27.0 * fk.max(0.75);
        let name = theme::fit_text(frame, f.bold, &l.name, name_px, 210.0);
        ui::label(
            frame,
            f.bold,
            &name,
            r.x + 30.0,
            cy,
            name_px,
            pal().text,
            Align::Left,
        );
        let mod_px = 50.0 * fk;
        let m = l.speed_mod.to_string();
        let mod_txt = theme::fit_text(frame, f.heading, &m, mod_px, 150.0);
        ui::label(
            frame,
            f.heading,
            &mod_txt,
            r.x + 30.0 + 220.0,
            cy,
            mod_px,
            pal().accent,
            Align::Left,
        );
        let kk = fk.max(0.7);
        let n = f32::from(self.track.1 - self.track.0 + 1);
        let label_px = 16.0 * fk.max(0.75);
        let label_w = ui::spaced_width(frame, f.bold, "DIFFICULTY", label_px, 3.0);
        let room = r.w - 30.0 - 220.0 - 160.0 - 22.0 - 18.0 - label_w;
        let chip_w = (54.0 * kk).min(room / n);
        let strip_w = ui::difficulty_strip(
            frame,
            f,
            r.x + r.w - 22.0,
            cy,
            (l.min, l.nominal, l.max),
            self.track,
            chip_w,
            64.0 * kk,
        );
        ui::spaced(
            frame,
            f.bold,
            "DIFFICULTY",
            r.x + r.w - 22.0 - strip_w - 18.0,
            cy,
            label_px,
            3.0,
            pal().text,
            Align::Right,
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
                    (pal().card.scale_rgb(0.82), pal().border_strong, 2.0)
                };
                ui::card(frame, t, 16.0, bg, bc, bw);
                ui::pad_diagram(frame, t.x + (t.w - 84.0) * 0.5, t.y + 14.0, 1.0, m);
                let lab = if m == PlayMode::TwoPlayerDouble {
                    "2P DBL"
                } else {
                    m.label()
                };
                ui::spaced(
                    frame,
                    f.bold,
                    lab,
                    t.x + t.w * 0.5,
                    t.y + t.h - 24.0,
                    16.0,
                    1.0,
                    if sel { pal().text } else { pal().label },
                    Align::Center,
                );
            }
            // Hold progress (Unlocked): edit / delete.
            if ctx.unlocked && self.pick.is_none() {
                for (h, c) in [(&self.start, pal().accent), (&self.back, pal().text)] {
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
            let w = frame.measure_text(f.bold, t, 18.0)[0] + 22.0;
            let tr = Rect::new(tx, r.y - 16.0, w, 32.0);
            frame.round_rect(tr, 9.0, *c);
            ui::label(
                frame,
                f.bold,
                t,
                tr.x + w * 0.5,
                tr.y + 16.0,
                18.0,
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
                let protected = danger && l.name == PROTECTED_LAUNCHER;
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
        let tw = frame.measure_text(f.bold, "New preset", 24.0)[0];
        let x0 = r.x + (r.w - tw - 46.0) * 0.5;
        let cy = r.y + r.h * 0.5;
        ui::plus(frame, [x0 + 15.0, cy], 26.0, 6.0, pal().accent);
        ui::label(
            frame,
            f.bold,
            "New preset",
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
