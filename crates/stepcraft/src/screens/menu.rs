//! The launcher (main menu): first how many are playing, then who.
//!
//! **Play mode** ([`Step::Mode`]): one leaning slab per player count, the
//! chosen one wide. Left/Right pick it, Up/Down pick between its play modes
//! (Solo / Doubles; for two players one pad or two pads each), Start goes on.
//! `settings.launcher.hidden_modes` leaves modes out; with a single mode left
//! this step is skipped.
//!
//! **Profiles** ([`Step::Profile`]): with one player a row of slabs, one per
//! profile, easiest on the left; Left/Right turn it, the chosen profile
//! opens in the middle and Start plays; Down shows it in detail
//! ([`super::profile`]). With 2-4 players everybody picks at
//! the same time ([`Versus`]) on their own controls: Up/Down change your
//! profile, Start locks it in, Back undoes that, and the song wheel opens
//! once all are ready.
//!
//! **Locked** (`--locked`, the default) only picks. **Unlocked**
//! (`--unlocked`) adds "New profile" at the end of the one-player row,
//! Settings (Up, or the button at the top), hold Start to edit a profile, and
//! Edit / Delete buttons for the mouse. A delete is confirmed with Left, Up,
//! Down within 10 s; the last profile can't be deleted. Hold Back (Esc) 1 s
//! quits.
//!
//! A profile shows the side of it in use, dance pad or keyboard: the one that
//! is pressed ([`crate::sides`]), and a click on the icon switches it. Two
//! profiles that look like one person's are offered to be joined ([`join`]).
//!
//! **Kiosk** (`--kiosk`): only the play mode; Start goes to the song wheel
//! with everyone a fresh Guest, and nothing quits ([`crate::kiosk`]). With one
//! pad there is no menu at all ([`super::Screen::menu`]).
//!
//! Behind it all the visualizer runs, on quiet music ([`music`]): the last
//! song played, then random ones.
//!
//! Drawing is in [`draw`], colours and shapes in [`look`].

mod draw;
mod join;
pub(super) mod look;
mod music;
mod turn;

use stepcraft_config::bindings::{Action, PlayMode};
use stepcraft_config::{Launcher, PlayStyle};
use stepcraft_gameplay::flow::FlowConfig;
use stepcraft_gameplay::skill::Skill;
use stepcraft_gameplay::{FlowCommand, FlowController, Screen as FlowScreen};
use stepcraft_render::{Rect, Renderer};

use super::profile::From;
use super::Next;
use crate::app::{Ctx, Input, Session};
use crate::theme::{H, W};
pub(super) use draw::backdrop as draw_backdrop;
use look::Slab;

/// Hold Start this long to edit a profile (Unlocked).
const HOLD: f64 = 0.8;
/// The delete confirmation times out after this long.
const CONFIRM_SECS: f64 = 10.0;
/// The delete confirmation sequence.
const CONFIRM_KEYS: [Action; 3] = [Action::Left, Action::Up, Action::Down];
/// Toasts stay up this long.
const TOAST_SECS: f64 = 3.5;
/// How long everyone's READY! shows before the song wheel opens.
const READY_SECS: f64 = 0.6;

/// Which question the launcher is asking.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    /// How many players?
    Mode,
    /// Who's playing?
    Profile,
}

/// Where the launcher was left, to come back to the same place.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Memory {
    pub step: Step,
    pub mode: PlayMode,
}

/// One slab on the play mode screen: a player count and its play modes.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Column {
    players: u8,
    modes: Vec<PlayMode>,
    /// The chosen one of `modes`.
    pick: usize,
}

/// The visible modes by player count, fewest players first.
fn columns(visible: &[PlayMode]) -> Vec<Column> {
    (1..=4)
        .filter_map(|n| {
            let modes: Vec<PlayMode> = visible
                .iter()
                .copied()
                .filter(|m| m.players() == n)
                .collect();
            (!modes.is_empty()).then_some(Column {
                players: n,
                modes,
                pick: 0,
            })
        })
        .collect()
}

/// What a slab in the one-player row is (Unlocked adds New).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Item {
    Preset(usize),
    New,
}

/// What Back did on the multiplayer screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Undo {
    /// A player is picking again.
    Undone,
    /// Nobody was ready: back to the play mode.
    Leave,
    /// Only somebody else is ready (0-based).
    Other(usize),
}

/// 2-4 players picking their profiles at the same time.
#[derive(Debug, Clone, PartialEq)]
struct Versus {
    /// Profile index per player.
    cursors: Vec<usize>,
    ready: Vec<bool>,
    /// Locked in, oldest first: the player, and whose button did it.
    locks: Vec<(usize, usize)>,
    /// Players who have used their own controls while picking.
    own: Vec<bool>,
    /// How far each reel still has to turn, in names.
    turn: Vec<f32>,
    /// When the last player got ready.
    done: Option<f64>,
}

impl Versus {
    fn new(cursors: Vec<usize>) -> Self {
        let n = cursors.len();
        Versus {
            cursors,
            ready: vec![false; n],
            locks: Vec::new(),
            own: vec![false; n],
            turn: vec![0.0; n],
            done: None,
        }
    }

    fn players(&self) -> usize {
        self.cursors.len()
    }

    /// Whose pick player `p`'s buttons change: their own, or once that is
    /// locked in, the first player's who hasn't touched any controls of
    /// their own (so a single keyboard can seat everybody).
    fn seat(&self, p: usize) -> Option<usize> {
        if p >= self.players() {
            return None;
        }
        if !self.ready[p] {
            return Some(p);
        }
        (0..self.players()).find(|&q| !self.ready[q] && !self.own[q])
    }

    /// Turns `seat`'s reel by `by` profiles of `n` (up = harder).
    fn step(&mut self, seat: usize, by: i32, n: usize) {
        if n == 0 || self.ready[seat] {
            return;
        }
        let c = self.cursors[seat] as i32 + by;
        self.cursors[seat] = c.rem_euclid(n as i32) as usize;
        self.turn[seat] = (self.turn[seat] + by as f32).clamp(-1.0, 1.0);
    }

    fn lock(&mut self, seat: usize, by: usize, now: f64) {
        if self.ready[seat] {
            return;
        }
        self.ready[seat] = true;
        self.locks.push((seat, by));
        if self.ready.iter().all(|r| *r) {
            self.done = Some(now);
        }
    }

    fn unlock(&mut self, seat: usize) {
        self.ready[seat] = false;
        self.locks.retain(|l| l.0 != seat);
        self.done = None;
    }

    /// Player `p`'s Back: undoes the last lock-in that was theirs or made
    /// with their buttons. The mouse (`None`) undoes the last one.
    fn back(&mut self, p: Option<usize>) -> Undo {
        let mine = |l: &&(usize, usize)| p.is_none_or(|p| l.0 == p || l.1 == p);
        if let Some(&(seat, _)) = self.locks.iter().rev().find(mine) {
            self.unlock(seat);
            return Undo::Undone;
        }
        match self.locks.last() {
            Some(l) => Undo::Other(l.0),
            None => Undo::Leave,
        }
    }
}

/// Starting picks for `n` players out of a list with these `names`: `last`
/// (the players' last ones) as far as it goes, then people nobody has yet.
fn starting_picks(n: usize, names: &[&str], last: &[Option<usize>], first: usize) -> Vec<usize> {
    let len = names.len();
    let mut out: Vec<usize> = Vec::with_capacity(n);
    for p in 0..n {
        let known = last.get(p).copied().flatten().filter(|&i| i < len);
        let pick = known.unwrap_or_else(|| {
            let mut free = (0..len).map(|k| (first + k) % len);
            free.find(|&i| !out.iter().any(|&o| names[o] == names[i]))
                .unwrap_or(first)
        });
        out.push(pick);
    }
    out
}

struct Confirm {
    name: String,
    step: usize,
    since: f64,
}

/// Moves `v` towards `to`, quickly at first; `rate` per second.
fn approach(v: f32, to: f32, dt: f64, rate: f32) -> f32 {
    let next = to + (v - to) * (-rate * dt as f32).exp();
    if (next - to).abs() < 0.002 {
        to
    } else {
        next
    }
}

pub struct MenuScreen {
    /// The player list: the profiles easiest first, one with two sides once for
    /// each of them. Adaptive ones carry the range their learned
    /// skill gives them.
    presets: Vec<Launcher>,
    /// Each profile's learned skill (same order), and whether it is its
    /// keyboard one.
    skills: Vec<(Skill, bool)>,
    step: Step,
    columns: Vec<Column>,
    /// The chosen slab on the play mode screen.
    column: usize,
    /// How far open each of its slabs is (they add up to 1).
    open: Vec<f32>,
    /// Up moved to the Settings button (Unlocked).
    on_settings: bool,
    /// The one-player row's place, counted without wrapping.
    pos: i32,
    /// `pos` as shown while the row turns.
    reel: f32,
    /// The multiplayer picks (on the profile step of those modes).
    versus: Option<Versus>,
    unlocked: bool,
    kiosk: bool,
    flow: FlowController,
    confirm: Option<Confirm>,
    /// "Is this the same person?" is on screen.
    join: Option<join::Offer>,
    toast: Option<(String, f64)>,
    now: f64,
    music: music::Music,
}

impl MenuScreen {
    pub fn new(ctx: &mut Ctx) -> Self {
        if ctx.kiosk {
            crate::kiosk::start_over(ctx);
        }
        let mut s = MenuScreen {
            presets: Vec::new(),
            skills: Vec::new(),
            step: Step::Mode,
            columns: Vec::new(),
            column: 0,
            open: Vec::new(),
            on_settings: false,
            pos: 0,
            reel: 0.0,
            versus: None,
            unlocked: ctx.unlocked,
            kiosk: ctx.kiosk,
            flow: FlowController::default(),
            confirm: None,
            join: None,
            toast: None,
            now: ctx.now,
            music: music::Music::default(),
        };
        // Somebody else may be standing there now.
        ctx.hands = [None; 4];
        // Not in a kiosk: whoever stands there can't tell.
        if !ctx.kiosk {
            s.join = join::Offer::new(ctx);
        }
        s.reload(ctx);
        // Back to where the player was; else the session's players; a fresh
        // start asks how many are playing, on the default mode.
        let default = ctx.store.settings().launcher.default_mode;
        let back = ctx.menu_memory.take().or_else(|| {
            ctx.session.as_ref().map(|sess| Memory {
                step: Step::Profile,
                mode: sess.mode,
            })
        });
        s.choose_mode(back.map_or(default, |m| m.mode));
        s.open = (0..s.columns.len())
            .map(|i| if i == s.column { 1.0 } else { 0.0 })
            .collect();
        // Start on the profile used last, else the configured default; an
        // edited profile comes first.
        let name = ctx.menu_focus.take().unwrap_or_else(|| match &ctx.session {
            Some(sess) => sess.p1().name.clone(),
            None => ctx.store.default_launcher().name.clone(),
        });
        let side = ctx.store.launchers().get(&name).map(|l| l.play_style);
        if let Some(i) = s.entry(&name, side.unwrap_or_default()) {
            s.pos = i as i32;
        }
        s.reel = s.pos as f32;
        let modes_only = s.only_mode() && !s.kiosk;
        if modes_only || back.is_some_and(|m| m.step == Step::Profile) {
            s.open_profiles(ctx);
        }
        // Show-all resets to filtered whenever you come back here.
        ctx.wheel_memory.show_all = false;
        s
    }

    /// Stops the music and remembers the place.
    pub fn leave(&mut self, ctx: &mut Ctx) {
        self.music.stop(ctx);
        ctx.menu_memory = Some(Memory {
            step: self.step,
            mode: self.mode(),
        });
    }

    fn reload(&mut self, ctx: &Ctx) {
        let of = |l: &Launcher| (l.name.clone(), l.play_style);
        let old: Vec<(String, PlayStyle)> = self.presets.iter().map(of).collect();
        let item = self.item();
        let saved = ctx.store.launchers_sorted();
        self.presets = saved.into_iter().flat_map(Launcher::entries).collect();
        let profile = ctx.store.profile();
        self.skills = self
            .presets
            .iter()
            .map(|l| {
                (
                    crate::skill::skill_of(profile, l),
                    crate::skill::on_keyboard(l),
                )
            })
            .collect();
        for p in &mut self.presets {
            *p = crate::skill::effective(profile, p);
        }
        // Stay on the same profiles where they still exist.
        let n = self.presets.len();
        let find = |i: usize| {
            old.get(i)
                .and_then(|(name, side)| self.entry(name, *side))
                .unwrap_or(i.min(n.saturating_sub(1)))
        };
        let pos = match item {
            Some(Item::Preset(i)) => find(i) as i32,
            Some(Item::New) => n as i32,
            None => 0,
        };
        let seats = self.versus.iter().flat_map(|v| &v.cursors);
        let cursors: Vec<usize> = seats.map(|c| find(*c)).collect();
        self.pos = pos;
        self.reel = pos as f32;
        if let Some(v) = &mut self.versus {
            v.cursors = cursors;
        }
        // Modes hidden or shown in the settings.
        let visible = ctx.play_modes();
        let cols = columns(&visible);
        let same = cols.len() == self.columns.len()
            && cols
                .iter()
                .zip(&self.columns)
                .all(|(a, b)| a.modes == b.modes);
        if !same {
            let mode = (!self.columns.is_empty()).then(|| self.mode());
            self.columns = cols;
            self.column = 0;
            if let Some(m) = mode {
                self.choose_mode(m);
            }
            self.open = (0..self.columns.len())
                .map(|i| if i == self.column { 1.0 } else { 0.0 })
                .collect();
        }
    }

    /// Where a profile is in the player list, on `side` if it has it.
    fn entry(&self, name: &str, side: PlayStyle) -> Option<usize> {
        let named = |l: &&Launcher| l.name == name;
        let all = self.presets.iter();
        all.clone()
            .position(|l| named(&l) && l.play_style == side)
            .or_else(|| self.presets.iter().position(|l| named(&l)))
    }

    /// Remembers the side of the `i`th in the list as the one in use, for the
    /// screens that open on it.
    fn remember_side(&self, ctx: &mut Ctx, i: usize) {
        let l = &self.presets[i];
        if l.other_side.is_none() {
            return;
        }
        if let Err(e) = ctx.store.use_side(&l.name, l.play_style) {
            log::warn!("{}: can't save the side: {e}", l.name);
        }
    }

    // ---- play mode ----------------------------------------------------------------

    /// The chosen play mode.
    fn mode(&self) -> PlayMode {
        self.columns
            .get(self.column)
            .and_then(|c| c.modes.get(c.pick))
            .copied()
            .unwrap_or(PlayMode::Solo)
    }

    /// Chooses `m` if it is on the screen.
    fn choose_mode(&mut self, m: PlayMode) {
        for (i, c) in self.columns.iter_mut().enumerate() {
            if let Some(k) = c.modes.iter().position(|x| *x == m) {
                c.pick = k;
                self.column = i;
            }
        }
    }

    /// There's nothing to choose: the play mode screen is left out.
    fn only_mode(&self) -> bool {
        self.columns.iter().map(|c| c.modes.len()).sum::<usize>() <= 1
    }

    /// Routing for the input pipeline: any device drives the play mode and
    /// the one-player row; 2-4 players each use their own while they pick.
    pub fn input_mode(&self) -> PlayMode {
        if self.versus.is_some() {
            self.mode()
        } else {
            PlayMode::Solo
        }
    }

    /// On to the profiles; in a kiosk to the song wheel, everyone a Guest.
    fn go_on(&mut self, ctx: &mut Ctx) -> Next {
        if !self.kiosk {
            self.open_profiles(ctx);
            return Next::Stay;
        }
        crate::kiosk::seat(ctx, self.mode());
        Next::Wheel
    }

    /// On to the profiles.
    fn open_profiles(&mut self, ctx: &Ctx) {
        self.step = Step::Profile;
        self.on_settings = false;
        let n = usize::from(self.mode().players());
        let solo = n <= 1;
        self.versus = (!solo && !self.presets.is_empty()).then(|| {
            let last: Vec<Option<usize>> = ctx
                .session
                .iter()
                .flat_map(|s| &s.presets)
                .map(|pl| self.entry(&pl.name, pl.play_style))
                .collect();
            let first = match self.item() {
                Some(Item::Preset(i)) => i,
                _ => 0,
            };
            let names: Vec<&str> = self.presets.iter().map(|l| l.name.as_str()).collect();
            Versus::new(starting_picks(n, &names, &last, first))
        });
        // Only the one-player row edits by holding Start.
        self.flow = FlowController::new(FlowConfig {
            hold_menu_seconds: if solo && self.unlocked { HOLD } else { 0.0 },
            ..FlowConfig::default()
        });
    }

    /// Back to the play mode.
    fn open_modes(&mut self) {
        if self.only_mode() {
            self.toast("Hold BACK to quit");
            return;
        }
        self.step = Step::Mode;
        self.on_settings = false;
        self.versus = None;
    }

    // ---- the one-player row -----------------------------------------------------------

    /// Slabs in the row.
    fn items(&self) -> usize {
        self.presets.len() + usize::from(self.unlocked)
    }

    fn item_at(&self, pos: i32) -> Option<Item> {
        let n = self.items();
        if n == 0 {
            return None;
        }
        let i = pos.rem_euclid(n as i32) as usize;
        Some(if i < self.presets.len() {
            Item::Preset(i)
        } else {
            Item::New
        })
    }

    fn item(&self) -> Option<Item> {
        self.item_at(self.pos)
    }

    /// Profile `i` as player `p` (0-based) would play it: a Guest has what
    /// that player last set.
    fn preset<'a>(&'a self, ctx: &'a Ctx, i: usize, p: usize) -> Option<&'a Launcher> {
        let l = self.presets.get(i)?;
        Some(if l.guest() { &ctx.guests[p.min(3)] } else { l })
    }

    /// Guest is chosen in the one-player row: it has no details, and can't be
    /// edited or deleted.
    fn on_guest(&self) -> bool {
        matches!(self.item(), Some(Item::Preset(i)) if self.presets[i].guest())
    }

    fn toast(&mut self, msg: impl Into<String>) {
        self.toast = Some((msg.into(), self.now));
    }

    fn start_session(&mut self, ctx: &mut Ctx, picks: &[usize]) -> Next {
        let presets: Vec<Launcher> = picks
            .iter()
            .enumerate()
            .filter_map(|(p, &i)| Some(self.preset(ctx, i, p)?.clone()))
            .collect();
        // Next time the list opens on them. Player 1's side counts where two
        // play the two sides of one profile.
        for &i in picks.iter().rev() {
            self.remember_side(ctx, i);
        }
        ctx.stays = [false; 4];
        let session = Session::new(self.mode(), presets);
        if ctx.session.as_ref() != Some(&session) {
            ctx.wheel_memory.range = None;
            ctx.played.clear();
        }
        ctx.session = Some(session);
        ctx.song_speed = crate::speed::NORMAL;
        Next::Wheel
    }

    /// Start, or a click on the button.
    fn activate(&mut self, ctx: &mut Ctx) -> Next {
        if self.on_settings {
            return Next::Settings;
        }
        if self.step == Step::Mode {
            return self.go_on(ctx);
        }
        match self.item() {
            Some(Item::New) => Next::EditPreset(None),
            Some(Item::Preset(i)) => self.start_session(ctx, &[i]),
            None => Next::Stay,
        }
    }

    // ---- delete ----------------------------------------------------------------------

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
        if self.presets.iter().all(|l| l.guest() || l.name == name) {
            self.toast("The last profile can't be deleted: add another first");
        } else {
            self.confirm = Some(Confirm {
                name: name.to_string(),
                step: 0,
                since: self.now,
            });
        }
    }

    // ---- update ----------------------------------------------------------------------

    pub fn update(&mut self, ctx: &mut Ctx, inputs: &[Input], renderer: &mut Renderer) -> Next {
        self.now = ctx.now;
        if ctx.launchers_changed {
            self.reload(ctx);
        }
        self.music.update(ctx);
        ctx.update_visualizer(renderer);
        self.animate(ctx.dt);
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
        if self.join.is_some() {
            self.update_join(ctx, inputs);
            return Next::Stay;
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
            let next = self.update_input(ctx, i);
            if !matches!(next, Next::Stay) {
                return next;
            }
        }
        match self.flow.update(FlowScreen::Wheel, ctx.now) {
            // Holding Back quits (a tap never does: Esc is also Back).
            Some(FlowCommand::QuitGame) => return Next::Quit,
            // Holding Start edits the profile.
            Some(FlowCommand::OpenMenu) if self.confirm.is_none() => {
                let edit = self.step == Step::Profile && !self.on_settings;
                if edit && self.on_guest() {
                    self.toast("Guest can\u{2019}t be edited. Settings > Game menus can hide it");
                    return Next::Stay;
                }
                if let (true, Some(Item::Preset(i))) = (edit, self.item()) {
                    self.remember_side(ctx, i);
                    return Next::EditPreset(Some(self.presets[i].name.clone()));
                }
                return self.activate(ctx);
            }
            _ => {}
        }
        let done = self.versus.as_ref().and_then(|v| v.done);
        if done.is_some_and(|t| ctx.now - t >= READY_SECS) {
            let picks = self
                .versus
                .as_ref()
                .map_or_else(Vec::new, |v| v.cursors.clone());
            return self.start_session(ctx, &picks);
        }
        Next::Stay
    }

    fn animate(&mut self, dt: f64) {
        for (i, w) in self.open.iter_mut().enumerate() {
            let to = if i == self.column { 1.0 } else { 0.0 };
            *w = approach(*w, to, dt, 14.0);
        }
        self.reel = approach(self.reel, self.pos as f32, dt, 14.0);
        if let Some(v) = &mut self.versus {
            for t in &mut v.turn {
                *t = approach(*t, 0.0, dt, 18.0);
            }
        }
    }

    fn update_input(&mut self, ctx: &mut Ctx, i: &Input) -> Next {
        // The flow controller tells a tap of Start (on release) from a hold,
        // and quits on Back + Start.
        let cmd = self
            .flow
            .input(FlowScreen::Wheel, i.player, i.action, i.pressed, i.time);
        if cmd == Some(FlowCommand::QuitGame) {
            return Next::Quit;
        }
        if self.versus.is_some() {
            self.versus_input(i, cmd);
            return Next::Stay;
        }
        match cmd {
            Some(FlowCommand::PlaySong) => return self.activate(ctx),
            Some(FlowCommand::Back) => {
                if self.step == Step::Profile {
                    self.open_modes();
                } else if !self.kiosk {
                    self.toast("Hold BACK to quit");
                }
                return Next::Stay;
            }
            _ => {}
        }
        if i.pressed {
            match self.step {
                Step::Mode => self.mode_input(i.action),
                Step::Profile => {
                    // Down: the profile in detail.
                    let details = i.action == Action::Down && !self.on_settings && !self.on_guest();
                    if let (true, Some(Item::Preset(k))) = (details, self.item()) {
                        self.remember_side(ctx, k);
                        return Next::Profile(self.presets[k].name.clone(), From::Launcher);
                    }
                    self.solo_input(i.action);
                }
            }
        }
        Next::Stay
    }

    fn mode_input(&mut self, a: Action) {
        let n = self.columns.len();
        let Some(c) = self.columns.get_mut(self.column) else {
            return;
        };
        match a {
            Action::Up if c.pick > 0 && !self.on_settings => c.pick -= 1,
            Action::Up => self.on_settings = self.unlocked,
            Action::Down if self.on_settings => self.on_settings = false,
            Action::Down => c.pick = (c.pick + 1).min(c.modes.len() - 1),
            Action::Left | Action::Right => {
                self.on_settings = false;
                let by = if a == Action::Left { n - 1 } else { 1 };
                self.column = (self.column + by) % n;
            }
            _ => {}
        }
    }

    fn solo_input(&mut self, a: Action) {
        let on_settings = std::mem::take(&mut self.on_settings);
        match a {
            Action::Left => self.pos -= 1,
            Action::Right => self.pos += 1,
            Action::Up => self.on_settings = self.unlocked,
            // The easiest and the hardest profile.
            Action::PrevGroup => self.pos = 0,
            Action::NextGroup => self.pos = self.presets.len().max(1) as i32 - 1,
            Action::Down => {}
            _ => self.on_settings = on_settings,
        }
    }

    fn versus_input(&mut self, i: &Input, cmd: Option<FlowCommand>) {
        let (n, now) = (self.presets.len(), self.now);
        let Some(v) = self.versus.as_mut() else {
            return;
        };
        let p = usize::from(i.player.max(1)) - 1;
        if cmd == Some(FlowCommand::Back) {
            match v.back(Some(p)) {
                Undo::Undone => {}
                Undo::Leave => self.open_modes(),
                Undo::Other(q) => {
                    self.toast(format!(
                        "P{0} is ready: P{0}\u{2019}s BACK undoes it",
                        q + 1
                    ));
                }
            }
            return;
        }
        let Some(seat) = v.seat(p) else { return };
        if seat == p && i.pressed {
            v.own[p] = true;
        }
        if cmd == Some(FlowCommand::PlaySong) {
            v.lock(seat, p, now);
        } else if i.pressed {
            match i.action {
                // Harder profiles are further up.
                Action::Up => v.step(seat, 1, n),
                Action::Down => v.step(seat, -1, n),
                _ => {}
            }
        }
    }

    // ---- mouse ----------------------------------------------------------------------

    fn confirm_rects() -> ([Rect; 3], Rect) {
        let top = H * 0.5 - 250.0;
        let keys = [0, 1, 2].map(|k| {
            Rect::new(
                W * 0.5 - 192.0 + k as f32 * 144.0,
                top + 210.0,
                120.0,
                120.0,
            )
        });
        (keys, Rect::new(W * 0.5 - 70.0, top + 420.0, 140.0, 46.0))
    }

    fn update_mouse(&mut self, ctx: &mut Ctx) -> Next {
        if self.confirm.is_some() {
            if let Some(c) = ctx.pointer.take_click() {
                let (keys, cancel) = Self::confirm_rects();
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
        if ctx.pointer.take_right_click() {
            let undo = self.versus.as_mut().map(|v| v.back(None));
            if self.step == Step::Profile && undo.is_none_or(|u| u == Undo::Leave) {
                self.open_modes();
            }
        }
        let scroll = ctx.pointer.take_scroll();
        if scroll != 0 {
            self.scroll(ctx.pointer.pos, scroll);
        }
        let Some(click) = ctx.pointer.take_click() else {
            return Next::Stay;
        };
        if self.unlocked && draw::settings_button().contains(click) {
            return Next::Settings;
        }
        if self.step == Step::Profile && self.mode_chip().contains(click) && !self.only_mode() {
            self.open_modes();
            return Next::Stay;
        }
        match (self.step, self.versus.is_some()) {
            (Step::Mode, _) => self.mode_click(ctx, click),
            (Step::Profile, false) => self.solo_click(ctx, click),
            (Step::Profile, true) => {
                self.versus_click(click);
                Next::Stay
            }
        }
    }

    /// The scroll wheel or a spinner: positive is down the list.
    fn scroll(&mut self, at: Option<[f32; 2]>, rows: i32) {
        let n = self.presets.len();
        match self.versus.as_mut() {
            // The reel under the pointer, else the first one still turning.
            Some(v) => {
                let seat = at
                    .map(|p| draw::seat_at(v.players(), p))
                    .or_else(|| (0..v.players()).find(|&p| !v.ready[p]));
                if let Some(p) = seat {
                    v.step(p, -rows.signum(), n);
                }
            }
            None if self.step == Step::Mode => {
                let last = self.columns.len().saturating_sub(1) as i32;
                self.column = (self.column as i32 + rows.signum()).clamp(0, last) as usize;
            }
            None => self.pos += rows,
        }
    }

    fn mode_click(&mut self, ctx: &mut Ctx, click: [f32; 2]) -> Next {
        let slabs = draw::mode_columns(&self.open);
        let Some(i) = slabs.iter().position(|s| s.contains(click)) else {
            return Next::Stay;
        };
        if i != self.column {
            self.column = i;
            self.on_settings = false;
            return Next::Stay;
        }
        // One of its boxes, or the button, goes on.
        let x = draw::mode_center(&self.open, i);
        let boxes = draw::choice_boxes(x, self.columns[i].modes.len());
        if let Some(k) = boxes.iter().position(|b| b.contains(click)) {
            self.columns[i].pick = k;
            return self.go_on(ctx);
        } else if draw::mode_button(x).contains(click) {
            return self.go_on(ctx);
        }
        Next::Stay
    }

    fn solo_click(&mut self, ctx: &mut Ctx, click: [f32; 2]) -> Next {
        let Some((d, _)) = self.row().into_iter().find(|(_, s)| s.contains(click)) else {
            return Next::Stay;
        };
        self.on_settings = false;
        let item = self.item_at(self.pos + d);
        if d != 0 {
            // "New profile" is a button: one click opens it.
            if item == Some(Item::New) {
                return Next::EditPreset(None);
            }
            self.pos += d;
            return Next::Stay;
        }
        if draw::solo_button().contains(click) {
            return self.activate(ctx);
        }
        let own = !self.on_guest();
        if let (true, Some(Item::Preset(i))) = (own && draw::details_area().contains(click), item) {
            self.remember_side(ctx, i);
            return Next::Profile(self.presets[i].name.clone(), From::Launcher);
        }
        if let (true, Some(Item::Preset(i))) = (own && self.unlocked, item) {
            let name = self.presets[i].name.clone();
            let [edit, del] = draw::edit_buttons();
            if edit.contains(click) {
                self.remember_side(ctx, i);
                return Next::EditPreset(Some(name));
            }
            if del.contains(click) {
                self.ask_delete(&name);
                return Next::Stay;
            }
        }
        if ctx.pointer.double {
            return self.activate(ctx);
        }
        Next::Stay
    }

    fn versus_click(&mut self, click: [f32; 2]) {
        let (n, now) = (self.presets.len(), self.now);
        let Some(v) = self.versus.as_mut() else {
            return;
        };
        let p = draw::seat_at(v.players(), click);
        let two = v.players() == 2;
        let toggle = if two {
            // The list: a click picks, another one locks in.
            let row = draw::list_rows(p, v.cursors[p], n)
                .into_iter()
                .find(|(_, s)| s.contains(click));
            if let (Some((i, _)), false) = (row, v.ready[p]) {
                if i != v.cursors[p] {
                    v.cursors[p] = i;
                    return;
                }
            }
            row.is_some() || draw::versus_button(p, 2).contains(click)
        } else {
            let r = draw::reel_parts(p, v.players());
            if r.up.contains(click) {
                return v.step(p, 1, n);
            }
            if r.down.contains(click) {
                return v.step(p, -1, n);
            }
            r.name.contains(click) || draw::versus_button(p, v.players()).contains(click)
        };
        if toggle && v.ready[p] {
            v.unlock(p);
        } else if toggle {
            v.lock(p, p, now);
        }
    }

    /// The one-player row's slabs in reach, as offsets from the chosen one.
    fn row(&self) -> Vec<(i32, Slab)> {
        let off = self.reel - self.pos as f32;
        (-4..=4)
            .map(|d| (d, draw::row_slab(d as f32 - off)))
            .collect()
    }

    fn mode_chip(&self) -> Slab {
        draw::mode_chip(self.mode(), self.unlocked)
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn columns_group_the_visible_modes() {
        let c = columns(&PlayMode::ALL);
        let shown: Vec<(u8, usize)> = c.iter().map(|c| (c.players, c.modes.len())).collect();
        assert_eq!(shown, [(1, 2), (2, 2), (3, 1), (4, 1)]);
        assert_eq!(c[0].modes, [PlayMode::Solo, PlayMode::Doubles]);
        assert_eq!(c[1].modes, [PlayMode::TwoPlayer, PlayMode::TwoPlayerDouble]);
        let c = columns(&[PlayMode::Solo, PlayMode::FourPlayer]);
        assert_eq!(c.len(), 2);
        assert_eq!(c[1].players, 4);
    }

    #[test]
    fn starting_picks_differ() {
        let names = ["a", "b", "c", "d", "e"];
        assert_eq!(starting_picks(4, &names, &[], 2), [2, 3, 4, 0]);
        // Last session's picks stay, newcomers get somebody else.
        let last = [Some(1), Some(1)];
        assert_eq!(starting_picks(3, &names, &last, 1), [1, 1, 2]);
        assert_eq!(
            starting_picks(3, &names[..2], &[None, Some(0)], 0),
            [0, 0, 1]
        );
        assert_eq!(starting_picks(4, &names[..1], &[], 0), [0, 0, 0, 0]);
        // Somebody else, not the other side of the same person.
        assert_eq!(starting_picks(2, &["a", "sam", "sam", "b"], &[], 1), [1, 3]);
    }

    #[test]
    fn everyone_picks_at_the_same_time() {
        let mut v = Versus::new(vec![0, 1, 2]);
        for p in 0..3 {
            assert_eq!(v.seat(p), Some(p));
            v.own[p] = true;
        }
        v.step(1, 1, 3);
        v.step(2, 1, 3);
        assert_eq!(v.cursors, [0, 2, 0]);
        v.lock(1, 1, 1.0);
        // P2 is done; the others use their own controls, so P2's buttons
        // leave them alone.
        assert_eq!(v.seat(1), None);
        v.step(1, 1, 3);
        assert_eq!(v.cursors[1], 2);
        v.lock(0, 0, 2.0);
        assert_eq!(v.done, None);
        v.lock(2, 2, 3.0);
        assert_eq!(v.done, Some(3.0));
        // Back undoes your own pick only.
        assert_eq!(v.back(Some(0)), Undo::Undone);
        assert_eq!((v.ready.clone(), v.done), (vec![false, true, true], None));
        assert_eq!(v.back(Some(0)), Undo::Other(2));
    }

    #[test]
    fn one_keyboard_seats_everybody() {
        let mut v = Versus::new(vec![0, 1, 2, 3]);
        for p in 0..4 {
            assert_eq!(v.seat(0), Some(p));
            v.lock(p, 0, 0.0);
        }
        assert!(v.done.is_some());
        // Back walks the same way back, then leaves.
        for left in (0..4).rev() {
            assert_eq!(v.back(Some(0)), Undo::Undone);
            assert_eq!(v.seat(0), Some(if left == 0 { 0 } else { left }));
        }
        assert_eq!(v.back(Some(0)), Undo::Leave);
        // Buttons of players who aren't in this mode do nothing.
        assert_eq!(Versus::new(vec![0, 0]).seat(3), None);
    }

    #[test]
    fn the_mouse_undoes_the_last_pick() {
        let mut v = Versus::new(vec![0, 1]);
        v.lock(1, 1, 0.0);
        assert_eq!(v.back(None), Undo::Undone);
        assert_eq!(v.back(None), Undo::Leave);
    }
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
