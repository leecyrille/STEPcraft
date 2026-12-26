//! New / Edit preset (Unlocked launcher), laid out like the designer's
//! "New preset" mockup: a live preview of the launcher row, one row per
//! setting with ◀ ▶ buttons, then ADD (or SAVE), Delete and Cancel.
//!
//! Up/Down choose a setting, Left/Right change it (hold to repeat), Start on
//! ADD saves. The name can be typed on a keyboard (Start or click on it) or
//! cycled through suggestions with Left/Right on a pad. Saving goes through
//! the config store (the same API the MCP server uses), so every rule there
//! applies: unique names, min <= nominal <= max, and the 1X preset keeps its
//! name, speed and 3 / 4 / 5 range.

use serde_json::{json, Map};
use stepcraft_config::bindings::Action;
use stepcraft_config::launchers::{validate_name, MAX_NAME_LEN};
use stepcraft_config::{Launcher, SpeedMod};
use stepcraft_render::{Align, Frame, Rect};

use super::Next;
use crate::app::{Ctx, Input, TextKey};
use crate::theme::{self, pal, H, W};
use crate::ui::{self, hit, Dir};

const X0: f32 = 310.0;
const FORM_W: f32 = 1300.0;
const TILE_Y: f32 = 237.0;
const TILE_H: f32 = 120.0;
const FIELDS_Y: f32 = 387.0;
const FIELD_H: f32 = 58.0;
const FIELD_GAP: f32 = 6.0;
const BUTTONS_H: f32 = 72.0;
const REPEAT_DELAY: f64 = 0.38;
const REPEAT_EVERY: f64 = 0.06;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Field {
    Name,
    Speed,
    Min,
    Nominal,
    Max,
    Fail,
    Difficulty,
    PlayStyle,
    Brightness,
}

const FIELDS: [Field; 9] = [
    Field::Name,
    Field::Speed,
    Field::Min,
    Field::Nominal,
    Field::Max,
    Field::Fail,
    Field::Difficulty,
    Field::PlayStyle,
    Field::Brightness,
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Button {
    Save,
    Delete,
    Cancel,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Focus {
    Field(usize),
    Button(Button),
}

/// Speed mods offered by Left/Right, slowest first.
fn speed_choices() -> Vec<SpeedMod> {
    let mut v: Vec<SpeedMod> = [
        0.5, 0.75, 1.0, 1.25, 1.5, 1.75, 2.0, 2.25, 2.5, 2.75, 3.0, 3.25, 3.5, 3.75, 4.0, 4.5, 5.0,
        6.0, 8.0,
    ]
    .into_iter()
    .map(SpeedMod::X)
    .chain((2..=24).map(|k| SpeedMod::C(k * 50)))
    .chain((2..=24).map(|k| SpeedMod::M(k * 50)))
    .collect();
    v.sort_by(|a, b| {
        speed_value(*a)
            .total_cmp(&speed_value(*b))
            .then(kind_rank(*a).cmp(&kind_rank(*b)))
    });
    v
}

fn speed_value(s: SpeedMod) -> f32 {
    match s {
        SpeedMod::X(x) => x * 150.0,
        SpeedMod::C(c) | SpeedMod::M(c) => c as f32,
    }
}

/// Tie order at the same speed value: M, then C, then X (so 3X sits just
/// above C450, as on the launcher).
fn kind_rank(s: SpeedMod) -> u8 {
    match s {
        SpeedMod::M(_) => 0,
        SpeedMod::C(_) => 1,
        SpeedMod::X(_) => 2,
    }
}

/// Keeps min <= nominal <= max after changing `which`.
fn fix_order(l: &mut Launcher, which: Field) {
    match which {
        Field::Min => {
            l.nominal = l.nominal.max(l.min);
            l.max = l.max.max(l.nominal);
        }
        Field::Max => {
            l.nominal = l.nominal.min(l.max);
            l.min = l.min.min(l.nominal);
        }
        Field::Nominal => {
            l.min = l.min.min(l.nominal);
            l.max = l.max.max(l.nominal);
        }
        _ => {}
    }
}

pub struct PresetScreen {
    /// The preset being edited (None = new).
    original: Option<String>,
    draft: Launcher,
    focus: Focus,
    editing_name: bool,
    /// Name before typing started (Escape restores it).
    name_before: String,
    /// The whole name is "selected": the first typed letter replaces it
    /// (Backspace keeps it and edits from the end).
    replace_name: bool,
    error: Option<String>,
    confirm_delete: bool,
    repeat: Option<(Action, f64)>,
    taken: Vec<String>,
    now: f64,
}

impl PresetScreen {
    pub fn new(ctx: &mut Ctx, name: Option<String>) -> Self {
        let existing = name
            .as_ref()
            .and_then(|n| ctx.store.launchers().get(n))
            .cloned();
        let taken: Vec<String> = ctx
            .store
            .launchers()
            .launchers
            .iter()
            .map(|l| l.name.clone())
            .collect();
        let draft = existing.clone().unwrap_or_else(|| {
            // New: start from the selected-difficulty middle ground.
            let mut l = Launcher::new(&free_name(&taken), SpeedMod::C(450), 4, 6, 8);
            l.name = free_name(&taken);
            l
        });
        PresetScreen {
            original: existing.map(|l| l.name),
            draft,
            focus: Focus::Field(0),
            editing_name: false,
            replace_name: false,
            name_before: String::new(),
            error: None,
            confirm_delete: false,
            repeat: None,
            taken,
            now: ctx.now,
        }
    }

    /// Editing the only preset left besides Guest: it can't be deleted (the
    /// main menu needs one).
    fn last_preset(&self) -> bool {
        let guest = stepcraft_config::GUEST_LAUNCHER;
        self.original.is_some() && self.taken.iter().filter(|n| *n != guest).count() <= 1
    }

    fn buttons(&self) -> Vec<Button> {
        let mut b = vec![Button::Save];
        if self.original.is_some() && !self.last_preset() {
            b.push(Button::Delete);
        }
        b.push(Button::Cancel);
        b
    }

    fn field_rect(i: usize) -> Rect {
        Rect::new(
            X0,
            FIELDS_Y + i as f32 * (FIELD_H + FIELD_GAP),
            FORM_W,
            FIELD_H,
        )
    }

    fn arrows(r: Rect) -> (Rect, Rect) {
        let s = (r.h - 8.0).min(60.0);
        let y = r.y + (r.h - s) * 0.5;
        (
            Rect::new(r.x + 332.0, y, s, s),
            Rect::new(r.x + r.w - 16.0 - s, y, s, s),
        )
    }

    fn button_rects(&self) -> Vec<(Button, Rect)> {
        let y = FIELDS_Y + FIELDS.len() as f32 * (FIELD_H + FIELD_GAP) + 12.0;
        let bs = self.buttons();
        let small = 240.0;
        let gap = 20.0;
        let n_small = bs.len() - 1;
        let main_w = FORM_W - n_small as f32 * (small + gap);
        let mut x = X0;
        bs.into_iter()
            .map(|b| {
                let w = if b == Button::Save { main_w } else { small };
                let r = Rect::new(x, y, w, BUTTONS_H);
                x += w + gap;
                (b, r)
            })
            .collect()
    }

    /// Changes a field by `dir` steps.
    fn change(&mut self, f: Field, dir: i32) {
        self.error = None;
        self.confirm_delete = false;
        let l = &mut self.draft;
        let step = |v: u8, d: i32| (i32::from(v) + d).clamp(1, 20) as u8;
        match f {
            Field::Name => {
                let mut names = name_suggestions(&self.taken, self.original.as_deref());
                if !names.contains(&l.name) {
                    names.insert(0, l.name.clone());
                }
                let i = names.iter().position(|n| *n == l.name).unwrap_or(0) as i32;
                let n = names.len() as i32;
                l.name = names[(i + dir).rem_euclid(n) as usize].clone();
            }
            Field::Speed => {
                let mut v = speed_choices();
                if !v.contains(&l.speed_mod) {
                    v.push(l.speed_mod);
                    v.sort_by(|a, b| {
                        speed_value(*a)
                            .total_cmp(&speed_value(*b))
                            .then(kind_rank(*a).cmp(&kind_rank(*b)))
                    });
                }
                let i = v.iter().position(|s| *s == l.speed_mod).unwrap_or(0) as i32;
                l.speed_mod = v[(i + dir).clamp(0, v.len() as i32 - 1) as usize];
            }
            Field::Min => l.min = step(l.min, dir),
            Field::Nominal => l.nominal = step(l.nominal, dir),
            Field::Max => l.max = step(l.max, dir),
            Field::Fail => {
                let all = stepcraft_config::FailSetting::ALL;
                let i = all.iter().position(|f| *f == l.fail).unwrap_or(0) as i32;
                l.fail = all[(i + dir).rem_euclid(all.len() as i32) as usize];
            }
            Field::Difficulty => {
                l.difficulty = match l.difficulty {
                    stepcraft_config::DifficultyMode::Fixed => {
                        stepcraft_config::DifficultyMode::Adaptive
                    }
                    stepcraft_config::DifficultyMode::Adaptive => {
                        stepcraft_config::DifficultyMode::Fixed
                    }
                };
            }
            Field::PlayStyle => {
                l.play_style = match l.play_style {
                    stepcraft_config::PlayStyle::Pad => stepcraft_config::PlayStyle::Keyboard,
                    stepcraft_config::PlayStyle::Keyboard => stepcraft_config::PlayStyle::Pad,
                };
            }
            Field::Brightness => {
                let b = (l.background_brightness * 20.0).round() as i32 + dir;
                l.background_brightness = (b.clamp(0, 20) as f32) / 20.0;
            }
        }
        fix_order(&mut self.draft, f);
    }

    fn validate(&self) -> Result<(), String> {
        validate_name(&self.draft.name)?;
        let dup = self.taken.iter().any(|t| {
            t.eq_ignore_ascii_case(&self.draft.name) && Some(t.as_str()) != self.original.as_deref()
        });
        if dup {
            return Err(format!(
                "There is already a preset called {}",
                self.draft.name
            ));
        }
        self.draft.validate()
    }

    fn save(&mut self, ctx: &mut Ctx) -> Next {
        if let Err(e) = self.validate() {
            self.error = Some(e);
            return Next::Stay;
        }
        let res = match &self.original {
            None => ctx.store.launcher_create(self.draft.clone()).map(|_| ()),
            Some(orig) => {
                let l = &self.draft;
                let mut patch = Map::new();
                patch.insert("name".into(), json!(l.name));
                patch.insert("speed_mod".into(), json!(l.speed_mod.to_string()));
                patch.insert("min".into(), json!(l.min));
                patch.insert("nominal".into(), json!(l.nominal));
                patch.insert("max".into(), json!(l.max));
                patch.insert("fail".into(), json!(l.fail.key()));
                patch.insert("difficulty".into(), json!(l.difficulty.key()));
                patch.insert("play_style".into(), json!(l.play_style.key()));
                patch.insert(
                    "background_brightness".into(),
                    json!((f64::from(l.background_brightness) * 100.0).round() / 100.0),
                );
                let done = ctx.store.launcher_update(orig, &patch).map(|_| ());
                if done.is_ok() {
                    ctx.online.renamed(orig, &self.draft.name);
                }
                done
            }
        };
        match res {
            Ok(()) => {
                ctx.menu_focus = Some(self.draft.name.clone());
                ctx.launchers_changed = true;
                Next::Menu
            }
            Err(e) => {
                self.error = Some(e.to_string());
                Next::Stay
            }
        }
    }

    fn press_button(&mut self, ctx: &mut Ctx, b: Button) -> Next {
        match b {
            Button::Save => self.save(ctx),
            Button::Cancel => Next::Menu,
            Button::Delete => {
                if !self.confirm_delete {
                    self.confirm_delete = true;
                    return Next::Stay;
                }
                let Some(orig) = self.original.clone() else {
                    return Next::Stay;
                };
                match ctx.store.launcher_delete(&orig) {
                    Ok(_) => {
                        ctx.launchers_changed = true;
                        Next::Menu
                    }
                    Err(e) => {
                        self.error = Some(e.to_string());
                        Next::Stay
                    }
                }
            }
        }
    }

    fn start_name_edit(&mut self, ctx: &mut Ctx) {
        self.editing_name = true;
        self.replace_name = true;
        self.name_before = self.draft.name.clone();
        self.focus = Focus::Field(0);
        ctx.set_text_input(true);
    }

    fn stop_name_edit(&mut self, ctx: &mut Ctx, keep: bool) {
        if !keep {
            self.draft.name = self.name_before.clone();
        }
        self.draft.name = self.draft.name.trim().to_string();
        self.editing_name = false;
        ctx.set_text_input(false);
    }

    fn update_text(&mut self, ctx: &mut Ctx) {
        for k in std::mem::take(&mut ctx.text) {
            match k {
                TextKey::Char(s) => {
                    if std::mem::take(&mut self.replace_name) {
                        self.draft.name.clear();
                    }
                    for c in s.chars() {
                        if self.draft.name.chars().count() < MAX_NAME_LEN && !c.is_control() {
                            self.draft.name.push(c);
                        }
                    }
                    self.error = None;
                }
                TextKey::Backspace => {
                    self.replace_name = false;
                    self.draft.name.pop();
                }
                TextKey::Enter | TextKey::Tab | TextKey::Down => {
                    self.stop_name_edit(ctx, true);
                    self.focus = Focus::Field(1);
                }
                TextKey::Up => self.stop_name_edit(ctx, true),
                TextKey::Escape => self.stop_name_edit(ctx, false),
                _ => {}
            }
            if !self.editing_name {
                break;
            }
        }
    }

    fn move_focus(&mut self, d: i32) {
        let bs = self.buttons();
        self.focus = match (self.focus, d) {
            (Focus::Field(i), 1) if i + 1 >= FIELDS.len() => Focus::Button(Button::Save),
            (Focus::Field(i), _) => Focus::Field((i as i32 + d).max(0) as usize),
            (Focus::Button(_), -1) => Focus::Field(FIELDS.len() - 1),
            (Focus::Button(b), _) => Focus::Button(b),
        };
        let _ = bs;
    }

    fn horizontal(&mut self, dir: i32) {
        match self.focus {
            Focus::Field(i) => self.change(FIELDS[i], dir),
            Focus::Button(b) => {
                let bs = self.buttons();
                let i = bs.iter().position(|x| *x == b).unwrap_or(0) as i32;
                let j = (i + dir).clamp(0, bs.len() as i32 - 1) as usize;
                self.focus = Focus::Button(bs[j]);
                self.confirm_delete = false;
            }
        }
    }

    pub fn update(&mut self, ctx: &mut Ctx, inputs: &[Input]) -> Next {
        self.now = ctx.now;
        if self.editing_name {
            self.update_text(ctx);
        }
        let n = self.update_mouse(ctx);
        if !matches!(n, Next::Stay) {
            return n;
        }
        for i in inputs {
            if !i.pressed {
                if self.repeat.is_some_and(|(a, _)| a == i.action) {
                    self.repeat = None;
                }
                continue;
            }
            if self.editing_name {
                // Pads can still leave the text box.
                if matches!(i.action, Action::Start | Action::Back) {
                    self.stop_name_edit(ctx, i.action == Action::Start);
                }
                continue;
            }
            match i.action {
                Action::Up => self.move_focus(-1),
                Action::Down => self.move_focus(1),
                Action::Left | Action::Right => {
                    let d = if i.action == Action::Left { -1 } else { 1 };
                    self.horizontal(d);
                    if matches!(self.focus, Focus::Field(_)) {
                        self.repeat = Some((i.action, ctx.now + REPEAT_DELAY));
                    }
                }
                Action::Start => match self.focus {
                    Focus::Field(0) => self.start_name_edit(ctx),
                    Focus::Field(_) => self.focus = Focus::Button(Button::Save),
                    Focus::Button(b) => {
                        let n = self.press_button(ctx, b);
                        if !matches!(n, Next::Stay) {
                            return n;
                        }
                    }
                },
                Action::Back => return Next::Menu,
                _ => {}
            }
        }
        if let Some((a, next)) = self.repeat {
            if ctx.now >= next {
                self.horizontal(if a == Action::Left { -1 } else { 1 });
                self.repeat = Some((a, next + REPEAT_EVERY));
            }
        }
        Next::Stay
    }

    fn update_mouse(&mut self, ctx: &mut Ctx) -> Next {
        if ctx.pointer.take_right_click() {
            if self.editing_name {
                self.stop_name_edit(ctx, false);
                return Next::Stay;
            }
            return Next::Menu;
        }
        let Some((c, held)) = ctx.pointer.take_press() else {
            return Next::Stay;
        };
        if held {
            // A held click repeats only on the ◀ ▶ arrows.
            for (i, f) in FIELDS.iter().enumerate() {
                let (l, rr) = Self::arrows(Self::field_rect(i));
                if l.contains(c) {
                    self.change(*f, -1);
                } else if rr.contains(c) {
                    self.change(*f, 1);
                }
            }
            return Next::Stay;
        }
        if self.editing_name && !Self::field_rect(0).contains(c) {
            self.stop_name_edit(ctx, true);
        }
        for (i, f) in FIELDS.iter().enumerate() {
            let r = Self::field_rect(i);
            if !r.contains(c) {
                continue;
            }
            self.focus = Focus::Field(i);
            let (l, rr) = Self::arrows(r);
            if l.contains(c) {
                self.change(*f, -1);
            } else if rr.contains(c) {
                self.change(*f, 1);
            } else if *f == Field::Name && !self.editing_name {
                self.start_name_edit(ctx);
            } else if matches!(*f, Field::Fail | Field::Difficulty | Field::PlayStyle) {
                self.change(*f, 1);
            }
            return Next::Stay;
        }
        for (b, r) in self.button_rects() {
            if r.contains(c) {
                self.focus = Focus::Button(b);
                return self.press_button(ctx, b);
            }
        }
        Next::Stay
    }

    // ---- drawing --------------------------------------------------------------------

    pub fn draw(&self, ctx: &Ctx, frame: &mut Frame<'_>) {
        let f = &ctx.fonts;
        frame.rect(
            Rect::new(0.0, 0.0, W, H),
            pal().menu_background.lerp(pal().card, 0.4),
        );
        let title = if self.original.is_some() {
            format!("Edit {}", self.original.as_deref().unwrap_or(""))
        } else {
            "New preset".to_string()
        };
        ui::label(
            frame,
            f.xbold,
            &title,
            W * 0.5,
            48.0 + 29.0,
            48.0,
            pal().text,
            Align::Center,
        );
        let save = if self.original.is_some() {
            "Save"
        } else {
            "Add"
        };
        let sub = if self.editing_name {
            "Type a name \u{b7} Enter keeps it \u{b7} Esc goes back".to_string()
        } else {
            format!(
                "\u{25b2} \u{25bc} choose a setting \u{b7} \u{25c0} \u{25b6} change it \u{b7} Start on {save} saves it"
            )
        };
        // Errors take the subtitle's place (in the accent).
        let (sub, color) = match &self.error {
            Some(e) => (e.clone(), pal().accent),
            None => (sub, pal().text),
        };
        ui::label(
            frame,
            f.body,
            &sub,
            W * 0.5,
            129.0,
            21.0,
            color,
            Align::Center,
        );
        // Back button (mouse).
        self.draw_preview(ctx, frame);
        for (i, field) in FIELDS.iter().enumerate() {
            self.draw_field(ctx, frame, i, *field);
        }
        for (b, r) in self.button_rects() {
            let focused = self.focus == Focus::Button(b);
            let hot = hit(ctx.pointer.pos, r);
            let (text, primary) = match b {
                Button::Save => (
                    if self.original.is_some() {
                        "SAVE"
                    } else {
                        "ADD"
                    },
                    true,
                ),
                Button::Delete => (
                    if self.confirm_delete {
                        "Really delete?"
                    } else {
                        "Delete"
                    },
                    false,
                ),
                Button::Cancel => ("Cancel", false),
            };
            if primary {
                ui::text_button(frame, f, r, text, 30.0, true, focused, hot);
            } else {
                ui::text_button(frame, f, r, text, 24.0, false, focused, hot);
            }
        }
    }

    fn draw_preview(&self, ctx: &Ctx, frame: &mut Frame<'_>) {
        let f = &ctx.fonts;
        let t = pal().text;
        ui::spaced(
            frame,
            f.xbold,
            "PREVIEW",
            X0,
            TILE_Y - 49.0,
            16.0,
            4.0,
            t,
            Align::Left,
        );
        let l = &self.draft;
        let track = (1, l.max.max(11));
        let chip_w = (800.0 / f32::from(track.1)).floor().min(54.0);
        let strip_w = chip_w * f32::from(track.1);
        // Header line: PRESET · SPEED · DIFFICULTY (as on the launcher).
        let hy = TILE_Y - 20.0;
        ui::spaced(
            frame,
            f.xbold,
            "PLAYER",
            X0 + 34.0,
            hy,
            15.0,
            4.0,
            t,
            Align::Left,
        );
        ui::spaced(
            frame,
            f.xbold,
            "SPEED",
            X0 + 34.0 + 240.0,
            hy,
            15.0,
            4.0,
            t,
            Align::Left,
        );
        ui::spaced(
            frame,
            f.xbold,
            "DIFFICULTY",
            X0 + FORM_W - 26.0 - strip_w * 0.5,
            hy,
            15.0,
            4.0,
            t,
            Align::Center,
        );
        let r = Rect::new(X0, TILE_Y, FORM_W, TILE_H);
        ui::card(frame, r, 20.0, pal().card_selected, pal().accent, 4.0);
        let cy = r.y + r.h * 0.5;
        let name = theme::fit_text(frame, f.bold, &l.name, 28.0, 230.0);
        ui::label(
            frame,
            f.bold,
            &name,
            r.x + 30.0,
            cy - 13.0,
            28.0,
            t,
            Align::Left,
        );
        let sub = format!(
            "{}{}",
            if l.adaptive() { "ADAPTIVE" } else { "FIXED" },
            if l.play_style == stepcraft_config::PlayStyle::Keyboard {
                " \u{b7} KEYBOARD"
            } else {
                ""
            }
        );
        ui::spaced(
            frame,
            f.bold,
            &sub,
            r.x + 30.0,
            cy + 21.0,
            15.0,
            2.0,
            t,
            Align::Left,
        );
        ui::label(
            frame,
            f.heading,
            &l.speed_mod.to_string(),
            r.x + 30.0 + 240.0,
            cy,
            54.0,
            pal().accent,
            Align::Left,
        );
        ui::difficulty_strip(
            frame,
            f,
            r.x + r.w - 22.0,
            cy,
            (l.min, l.nominal, l.max),
            track,
            chip_w,
            64.0,
            pal().accent,
        );
    }

    fn draw_field(&self, ctx: &Ctx, frame: &mut Frame<'_>, i: usize, field: Field) {
        let f = &ctx.fonts;
        let r = Self::field_rect(i);
        let focused = self.focus == Focus::Field(i);
        let hot = hit(ctx.pointer.pos, r);
        let (bc, bw) = if focused {
            (pal().accent, 5.0)
        } else if hot {
            (pal().keycap, 3.0)
        } else {
            (pal().border_strong, 3.0)
        };
        ui::card(frame, r, 20.0, pal().field, bc, bw);
        let label = match field {
            Field::Name => "Name",
            Field::Speed => "Speed",
            Field::Min => "Min",
            Field::Nominal => "Nominal",
            Field::Max => "Max",
            Field::Fail => "Fail",
            Field::Difficulty => "Difficulty",
            Field::PlayStyle => "Plays with",
            Field::Brightness => "Background",
        };
        let cy = r.y + r.h * 0.5;
        ui::label(
            frame,
            f.body,
            label,
            r.x + 32.0,
            cy,
            24.0,
            pal().label,
            Align::Left,
        );
        let (lb, rb) = Self::arrows(r);
        ui::arrow_button(frame, lb, Dir::Left, true, hit(ctx.pointer.pos, lb));
        ui::arrow_button(frame, rb, Dir::Right, true, hit(ctx.pointer.pos, rb));
        let l = &self.draft;
        let (value, big, pink) = match field {
            Field::Name => (l.name.clone(), false, false),
            Field::Speed => (l.speed_mod.to_string(), true, true),
            Field::Min => (l.min.to_string(), true, false),
            Field::Nominal => (l.nominal.to_string(), true, true),
            Field::Max => (l.max.to_string(), true, false),
            Field::Fail => (
                match l.fail {
                    stepcraft_config::FailSetting::DropLevel => {
                        "Drop level: switch to an easier chart"
                    }
                    stepcraft_config::FailSetting::SlowDown => {
                        "Slow down: the song plays 20% slower"
                    }
                    stepcraft_config::FailSetting::AtEnd => "At end of song: play on",
                    stepcraft_config::FailSetting::Immediately => "Immediately: the song stops",
                    stepcraft_config::FailSetting::Off => "Off: never fail",
                }
                .to_string(),
                false,
                false,
            ),
            Field::Difficulty => (
                match l.difficulty {
                    stepcraft_config::DifficultyMode::Adaptive if l.session_only() => {
                        "Adaptive: learns this session, then resets"
                    }
                    stepcraft_config::DifficultyMode::Adaptive => {
                        "Adaptive: follows the learned skill"
                    }
                    stepcraft_config::DifficultyMode::Fixed => "Fixed: the range below",
                }
                .to_string(),
                false,
                false,
            ),
            Field::PlayStyle => (
                match l.play_style {
                    stepcraft_config::PlayStyle::Pad => "Dance pad: Fitness + Technical",
                    stepcraft_config::PlayStyle::Keyboard => "Keyboard: Technical only",
                }
                .to_string(),
                false,
                false,
            ),
            Field::Brightness => (
                format!("{}%", (l.background_brightness * 100.0).round()),
                false,
                false,
            ),
        };
        let cx = (lb.x + lb.w + rb.x) * 0.5;
        let color = if pink { pal().accent } else { pal().text };
        let font = if big { f.heading } else { f.body };
        let px = if big { 44.0 } else { 28.0 };
        ui::label(frame, font, &value, cx, cy, px, color, Align::Center);
        if field == Field::Name && self.editing_name && self.replace_name {
            // Whole name selected: typing replaces it.
            let w = frame.measure_text(font, &value, px)[0];
            frame.round_rect(
                Rect::new(cx - w * 0.5 - 6.0, cy - 22.0, w + 12.0, 44.0),
                6.0,
                pal().accent.with_alpha(0.35),
            );
        }
        if field == Field::Name && self.editing_name {
            // Caret after the text.
            let w = frame.measure_text(font, &value, px)[0];
            if (self.now * 2.0).fract() < 0.6 {
                frame.rect(
                    Rect::new(cx + w * 0.5 + 4.0, cy - 18.0, 3.0, 36.0),
                    pal().accent,
                );
            }
        }
        if field == Field::Brightness {
            // A small bar showing the level.
            let bw = 180.0;
            let bx = rb.x - 40.0 - bw;
            frame.round_rect(Rect::new(bx, cy - 4.0, bw, 8.0), 4.0, pal().border);
            frame.round_rect(
                Rect::new(bx, cy - 4.0, bw * l.background_brightness, 8.0),
                4.0,
                pal().label,
            );
        }
    }
}

/// First free "Preset N" name.
fn free_name(taken: &[String]) -> String {
    (1..)
        .map(|n| format!("Preset {n}"))
        .find(|n| !taken.iter().any(|t| t.eq_ignore_ascii_case(n)))
        .unwrap_or_else(|| "Preset".into())
}

/// Names a pad user can cycle through (free ones only).
fn name_suggestions(taken: &[String], original: Option<&str>) -> Vec<String> {
    let mut v = vec![free_name(taken)];
    if let Some(o) = original {
        v.insert(0, o.to_string());
    }
    for n in [
        "Player 1", "Player 2", "Player 3", "Player 4", "Kids", "Party", "Practice", "Warm-up",
        "Stamina", "Chill", "Expert",
    ] {
        if !taken.iter().any(|t| t.eq_ignore_ascii_case(n)) && !v.iter().any(|x| x == n) {
            v.push(n.to_string());
        }
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn order_is_kept_when_editing_the_range() {
        let mut l = Launcher::new("A", SpeedMod::C(450), 4, 6, 8);
        l.min = 9;
        fix_order(&mut l, Field::Min);
        assert_eq!((l.min, l.nominal, l.max), (9, 9, 9));
        l.max = 3;
        fix_order(&mut l, Field::Max);
        assert_eq!((l.min, l.nominal, l.max), (3, 3, 3));
        l.nominal = 7;
        fix_order(&mut l, Field::Nominal);
        assert_eq!((l.min, l.nominal, l.max), (3, 7, 7));
    }

    #[test]
    fn speeds_sorted_like_the_launcher() {
        let v = speed_choices();
        let i3x = v.iter().position(|s| *s == SpeedMod::X(3.0)).unwrap();
        let ic450 = v.iter().position(|s| *s == SpeedMod::C(450)).unwrap();
        assert_eq!(i3x, ic450 + 1, "3X sits just above C450");
    }

    #[test]
    fn free_names() {
        let taken = vec!["Preset 1".to_string(), "kids".to_string()];
        assert_eq!(free_name(&taken), "Preset 2");
        let s = name_suggestions(&taken, None);
        assert!(!s.iter().any(|n| n == "Kids"));
        assert!(s.contains(&"Party".to_string()));
    }
}
