//! The wheel's Start menu and letter grid: everything the keyboard and
//! gamepad shortcuts do, reachable with four arrows, Back and Start
//! (Lee, Dec 24: "it is possible to do everything with the dance pad
//! controls").
//!
//! Holding Start ([`HOLD`]) on the song list or the group list opens a small
//! menu: Up/Down choose, Start does it, Back closes. The range row changes
//! with Left/Right. Each row also names its keyboard / gamepad shortcut, from
//! the live bindings. Its Search row opens [`KeyGrid`], an on-screen keyboard.

use stepcraft_config::bindings::{Action, BindingLayer, Control, DeviceKey, PadButton};
use stepcraft_gameplay::{FlowCommand, GroupKind, Screen as FlowScreen, WheelEntry};
use stepcraft_render::{Align, Frame, Rect};

use super::{Folder, Hits, Next, WheelScreen, PANEL_W, PANEL_X, SEARCH_MAX};
use crate::app::{Ctx, Input};
use crate::theme::{self, pal, H, W};
use crate::ui::{self, hit, Cap, Dir};

/// Start held this long opens the menu, seconds.
pub(super) const HOLD: f64 = 0.5;

/// A row of the menu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Item {
    /// Star the selected song, or take the star away.
    Favorite,
    Modifiers,
    /// A section of the song on a loop.
    Practice,
    /// Every song, or only those in the difficulty range.
    ShowAll,
    /// Shift the difficulty range (Left/Right).
    Range,
    Search,
    Random,
    /// The profiles in detail, player 1's first.
    Profile,
    /// Online rankings, where there is a server.
    Online,
}

/// What the wheel is showing, as far as the menu's rows depend on it.
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct Scene {
    /// A song is selected (not RANDOM, a Nonstop row or a group).
    pub song: bool,
    /// The group list is up.
    pub groups: bool,
    pub searching: bool,
    /// Traditional menu: no difficulty range.
    pub traditional: bool,
    /// There is a leaderboard server.
    pub online: bool,
    /// Somebody plays as Guest: every song shows, no difficulty range.
    pub guest: bool,
    /// A public cabinet: the owner's favorites and profiles stay out of it.
    pub kiosk: bool,
}

/// The rows that do something in `s`.
pub(super) fn items(s: Scene) -> Vec<Item> {
    let mut v = Vec::new();
    if s.song {
        if !s.kiosk {
            v.push(Item::Favorite);
        }
        v.extend([Item::Modifiers, Item::Practice]);
    }
    // A search ignores the range and its filter.
    if !s.searching && !s.traditional && !s.guest {
        v.extend([Item::ShowAll, Item::Range]);
    }
    v.push(Item::Search);
    if !s.groups {
        v.push(Item::Random);
    }
    if !s.traditional && !s.kiosk {
        v.push(Item::Profile);
    }
    if s.online {
        v.push(Item::Online);
    }
    v
}

/// The row `delta` below `sel`, wrapping (the first if `sel` is gone).
pub(super) fn step(items: &[Item], sel: Item, delta: isize) -> Item {
    let n = items.len() as isize;
    match items.iter().position(|i| *i == sel) {
        Some(i) => items[(i as isize + delta).rem_euclid(n) as usize],
        None => items[0],
    }
}

/// A key of the on-screen keyboard.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Key {
    Char(char),
    Space,
    Delete,
    Clear,
    Done,
}

const COLS: usize = 10;
const ROWS: usize = 4;
const LETTERS: &[u8; 36] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789";

/// The on-screen keyboard's cursor: 10 x 4 keys, letters, digits, then
/// SPACE, DELETE, CLEAR and DONE.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct KeyGrid {
    col: usize,
    row: usize,
}

impl KeyGrid {
    pub fn key_at(col: usize, row: usize) -> Key {
        let i = row * COLS + col;
        match LETTERS.get(i) {
            Some(&c) => Key::Char(char::from(c)),
            None => match i - LETTERS.len() {
                0 => Key::Space,
                1 => Key::Delete,
                2 => Key::Clear,
                _ => Key::Done,
            },
        }
    }

    pub fn key(self) -> Key {
        Self::key_at(self.col, self.row)
    }

    /// One step, wrapping at the edges.
    pub fn step(&mut self, a: Action) {
        match a {
            Action::Left => self.col = (self.col + COLS - 1) % COLS,
            Action::Right => self.col = (self.col + 1) % COLS,
            Action::Up => self.row = (self.row + ROWS - 1) % ROWS,
            Action::Down => self.row = (self.row + 1) % ROWS,
            _ => {}
        }
    }
}

/// The keyboard and gamepad controls bound to `actions` for P1 ("Tab · L3",
/// "PageDown/PageUp · LT/RT"); empty when nothing is bound. Dance pads have
/// no buttons for these, so they are left out.
pub(crate) fn shortcut(ctx: &Ctx, actions: &[Action]) -> String {
    let table = ctx.store.bindings();
    let names = |keyboard: bool| -> Option<String> {
        let v: Vec<String> = actions
            .iter()
            .filter_map(|a| {
                table
                    .for_action(1, BindingLayer::Menu, *a)
                    .into_iter()
                    .find(|b| match b.device {
                        DeviceKey::Keyboard => keyboard,
                        DeviceKey::XInput { .. } => !keyboard,
                        DeviceKey::Hid { .. } => false,
                    })
                    .map(|b| match b.control {
                        // As the header's filter pill calls it.
                        Control::Pad(PadButton::LeftStick) => "L3".to_string(),
                        Control::Pad(PadButton::RightStick) => "R3".to_string(),
                        _ => stepcraft_input::control_name(&b.device, &b.control),
                    })
            })
            .collect();
        (!v.is_empty()).then(|| v.join("/"))
    };
    [names(true), names(false)]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" \u{b7} ")
}

impl WheelScreen {
    fn scene(&self, ctx: &Ctx) -> Scene {
        Scene {
            song: self.folders.is_none() && self.selected_song().is_some(),
            groups: self.folders.is_some(),
            searching: self.search.is_some(),
            traditional: self.session.traditional,
            online: ctx.online.on(),
            guest: self.session.has_guest(),
            kiosk: self.kiosk,
        }
    }

    pub(super) fn open_menu(&mut self, ctx: &mut Ctx) {
        if self.menu.is_some() || self.keys.is_some() {
            return;
        }
        if self.typing {
            self.stop_typing(ctx);
        }
        self.pending = None;
        self.repeat = None;
        self.last_scroll = None;
        self.last_diff = None;
        // Releases while the menu is up don't reach the wheel.
        self.held = Default::default();
        self.menu = items(self.scene(ctx)).first().copied();
    }

    /// Input while the menu is open (player 1's; any device in SOLO).
    pub(super) fn menu_input(&mut self, ctx: &mut Ctx, i: &Input) -> Next {
        let Some(sel) = self.menu else {
            return Next::Stay;
        };
        if self.multi() && i.player != 1 {
            return Next::Stay;
        }
        let cmd = self
            .flow
            .input(FlowScreen::Wheel, i.player, i.action, i.pressed, i.time);
        match cmd {
            Some(FlowCommand::QuitGame) => return Next::Quit,
            Some(FlowCommand::Back) => {
                self.menu = None;
                return Next::Stay;
            }
            _ => {}
        }
        if !i.pressed {
            return Next::Stay;
        }
        let rows = items(self.scene(ctx));
        let sel = if rows.contains(&sel) { sel } else { rows[0] };
        match i.action {
            Action::Up => self.menu = Some(step(&rows, sel, -1)),
            Action::Down => self.menu = Some(step(&rows, sel, 1)),
            Action::Left | Action::Right if sel == Item::Range => {
                self.shift_range(ctx, i.action == Action::Right);
            }
            Action::Start => {
                // Picks on the press; its release must not play the song.
                self.flow.consume_start(i.player);
                return self.menu_pick(ctx, sel);
            }
            _ => {}
        }
        Next::Stay
    }

    /// Does what row `item` says and closes the menu.
    pub(super) fn menu_pick(&mut self, ctx: &mut Ctx, item: Item) -> Next {
        self.menu = None;
        match item {
            Item::Favorite => self.toggle_favorite(ctx),
            Item::Modifiers => return self.options(ctx),
            Item::Practice => return self.practice(ctx),
            Item::ShowAll => self.toggle_show_all(),
            Item::Range => {}
            Item::Search => {
                self.open_search(ctx);
                self.keys = Some(KeyGrid::default());
            }
            Item::Random => {
                self.select_random(ctx);
                self.anim = 0.0;
            }
            Item::Online => {
                self.remember(ctx);
                let song = self.scene(ctx).song.then(|| self.request(ctx)).flatten();
                let target = song.and_then(|r| {
                    Some(Box::new(crate::screens::online::Target {
                        meta: ctx.library.songs.get(r.song)?.clone(),
                        chart: *r.charts.first()?,
                        style: stepcraft_gameplay::ChartStyle::for_mode(self.session.mode),
                    }))
                });
                return Next::Online(target);
            }
            Item::Profile => {
                self.remember(ctx);
                let name = self.session.p1().name.clone();
                return Next::Profile(name, crate::screens::profile::From::Wheel);
            }
        }
        Next::Stay
    }

    pub(super) fn toggle_show_all(&mut self) {
        if self.session.has_guest() {
            return;
        }
        let on = !self.wheel.show_all();
        self.wheel.set_show_all(on);
        self.anim = 0.0;
    }

    /// Moves the difficulty range by one (not in the traditional menu).
    pub(super) fn shift_range(&mut self, ctx: &Ctx, up: bool) {
        if self.session.traditional || self.session.has_guest() {
            return;
        }
        if up {
            self.wheel.raise_range();
        } else {
            self.wheel.lower_range();
        }
        self.refresh_suggestions(ctx);
        self.anim = 0.0;
    }

    /// Stars the selected song, or takes its star away.
    pub(super) fn toggle_favorite(&mut self, ctx: &mut Ctx) {
        if self.folders.is_some() || self.kiosk {
            return;
        }
        let Some(song) = self.selected_song() else {
            return;
        };
        let id = self.wheel.library().songs[song].id.clone();
        let on = !self.wheel.is_favorite(song);
        let r = if on {
            ctx.store.favorite_add(&id)
        } else {
            ctx.store.favorite_remove(&id)
        };
        if let Err(e) = r {
            log::warn!("favourite {id}: {e:#}");
            ctx.notice = Some(crate::app::Notice {
                title: "Couldn't save the favorite".into(),
                detail: format!("{e:#}"),
                until: ctx.now + 3.0,
            });
            return;
        }
        log::info!("favourite {id}: {on}");
        let in_favorites = *self.wheel.group() == GroupKind::Favorites;
        self.wheel.set_favorite(&id, on);
        if in_favorites {
            self.refresh_suggestions(ctx);
        }
        *self.counts.borrow_mut() = None;
        self.totals.borrow_mut().clear();
        self.last_scroll = None;
        self.anim = 0.0;
    }

    /// Pad input while the on-screen keyboard is up.
    pub(super) fn grid_input(&mut self, ctx: &mut Ctx, i: &Input) -> Next {
        if self.multi() && i.player != 1 {
            return Next::Stay;
        }
        let cmd = self
            .flow
            .input(FlowScreen::Wheel, i.player, i.action, i.pressed, i.time);
        match cmd {
            Some(FlowCommand::QuitGame) => return Next::Quit,
            Some(FlowCommand::Back) => {
                self.end_search(ctx);
                return Next::Stay;
            }
            _ => {}
        }
        if !i.pressed {
            return Next::Stay;
        }
        if i.action == Action::Start {
            self.flow.consume_start(i.player);
            if let Some(k) = self.keys.map(KeyGrid::key) {
                self.grid_press(ctx, k);
            }
        } else if let Some(g) = self.keys.as_mut() {
            g.step(i.action);
        }
        Next::Stay
    }

    pub(super) fn grid_press(&mut self, ctx: &mut Ctx, key: Key) {
        let Some(q) = self.search.as_mut() else {
            return;
        };
        let room = q.chars().count() < SEARCH_MAX;
        match key {
            Key::Char(c) if room => q.push(c.to_ascii_lowercase()),
            Key::Space if room && !q.is_empty() && !q.ends_with(' ') => q.push(' '),
            Key::Char(_) | Key::Space => return,
            Key::Delete => {
                q.pop();
            }
            Key::Clear => q.clear(),
            Key::Done => {
                self.stop_typing(ctx);
                return;
            }
        }
        self.apply_search();
    }

    /// Mouse on the menu or the on-screen keyboard. `None`: neither took it.
    pub(super) fn menu_mouse(&mut self, ctx: &mut Ctx) -> Option<Next> {
        let hits = self.hits.borrow().clone();
        if self.keys.is_some() {
            let c = ctx.pointer.click?;
            let (_, k) = hits.keys.iter().find(|(r, _)| r.contains(c))?;
            ctx.pointer.take_click();
            self.grid_press(ctx, *k);
            return Some(Next::Stay);
        }
        let Some(sel) = self.menu else {
            let c = ctx.pointer.click?;
            if !hits.more.is_some_and(|r| r.contains(c)) {
                return None;
            }
            ctx.pointer.take_click();
            self.open_menu(ctx);
            return Some(Next::Stay);
        };
        let rows = items(self.scene(ctx));
        let scroll = ctx.pointer.take_scroll();
        if scroll != 0 {
            self.menu = Some(step(&rows, sel, scroll.signum() as isize));
        }
        ctx.pointer.wheel_x = 0;
        if ctx.pointer.take_right_click() {
            self.menu = None;
            return Some(Next::Stay);
        }
        let Some(c) = ctx.pointer.take_click() else {
            return Some(Next::Stay);
        };
        if let Some((_, up)) = hits.range.iter().find(|(r, _)| r.contains(c)) {
            self.menu = Some(Item::Range);
            self.shift_range(ctx, *up);
        } else if let Some((_, item)) = hits.menu.iter().find(|(r, _)| r.contains(c)) {
            if *item == Item::Range {
                self.menu = Some(Item::Range);
            } else {
                return Some(self.menu_pick(ctx, *item));
            }
        } else {
            self.menu = None;
        }
        Some(Next::Stay)
    }

    // ---- drawing ------------------------------------------------------------

    /// The key hints for what the four arrows, Start and Back do now.
    pub(super) fn footer_items(&self, ctx: &Ctx) -> Vec<(Cap<'static>, bool, &'static str)> {
        let start = Cap::Text("START");
        let back = Cap::Text("BACK");
        let hold = Cap::Text("HOLD START");
        if self.keys.is_some() {
            return vec![
                (Cap::LeftRight, false, "Letter"),
                (Cap::UpDown, false, "Row"),
                (start, true, "Type"),
                (back, false, "End search"),
            ];
        }
        let scene = self.scene(ctx);
        if let Some(sel) = self.menu {
            let mut v = vec![(Cap::UpDown, false, "Choose")];
            if sel == Item::Range {
                v.push((Cap::LeftRight, false, "Change"));
            }
            v.push((start, true, if sel == Item::Range { "Done" } else { "OK" }));
            v.push((back, false, "Close"));
            return v;
        }
        let more = match (
            scene.song,
            scene.searching || scene.traditional || scene.guest,
        ) {
            (true, _) if scene.kiosk => "Practice, search",
            (true, false) => "Favorite, filter, search",
            (true, true) => "Favorite, search",
            (false, false) => "Filter, range, search",
            (false, true) => "Search",
        };
        if let Some(row) = self.folders {
            let run = matches!(row, Folder::Nonstop(_));
            let mut v = vec![
                (Cap::LeftRight, false, "Group"),
                (start, true, if run { "Start run" } else { "Open" }),
                (hold, true, more),
            ];
            if self.folder_parent.is_some() {
                v.push((back, false, "All groups"));
            } else if ctx.has_launcher {
                let to = if self.kiosk { "Start over" } else { "Launcher" };
                v.push((back, false, to));
            }
            return v;
        }
        let run = matches!(self.wheel.selected(), WheelEntry::Nonstop(_));
        let mut v = vec![(Cap::LeftRight, false, "Song")];
        if scene.song {
            v.push((Cap::UpDown, false, "Difficulty"));
        }
        v.push((start, true, if run { "Start run" } else { "Play" }));
        if !run && self.double_tap > 0.0 {
            v.push((Cap::Text("START \u{d7}2"), true, "Modifiers"));
        }
        v.push((hold, true, more));
        v.push((
            back,
            false,
            if scene.searching {
                "End search"
            } else {
                "Groups"
            },
        ));
        v
    }

    pub(super) fn draw_menu(&self, ctx: &Ctx, frame: &mut Frame<'_>, hits: &mut Hits) {
        let Some(sel) = self.menu else {
            return;
        };
        let f = &ctx.fonts;
        let rows = items(self.scene(ctx));
        let sel = if rows.contains(&sel) { sel } else { rows[0] };
        frame.rect(Rect::new(0.0, 0.0, W, H), pal().background.with_alpha(0.6));
        const ROW: f32 = 72.0;
        const HEAD: f32 = 96.0;
        let w = 860.0;
        let h = HEAD + rows.len() as f32 * ROW + 20.0;
        let r = Rect::new((W - w) * 0.5, (H - h) * 0.5 - 20.0, w, h);
        ui::card(
            frame,
            r,
            20.0,
            pal().card.with_alpha(0.98),
            pal().accent,
            3.0,
        );
        let title = match (self.folders, self.selected_song()) {
            (None, Some(s)) => self.wheel.library().songs[s].title.clone(),
            (None, None) => self.wheel.group_name(self.wheel.group()),
            (Some(_), _) => "Song groups".to_string(),
        };
        let title = theme::fit_text(frame, f.semi, &title, 34.0, w - 72.0);
        ui::label(
            frame,
            f.semi,
            &title,
            r.x + 36.0,
            r.y + 50.0,
            34.0,
            pal().text,
            Align::Left,
        );
        for (n, item) in rows.iter().enumerate() {
            let rr = Rect::new(r.x + 16.0, r.y + HEAD + n as f32 * ROW, w - 32.0, ROW - 8.0);
            let cy = rr.y + rr.h * 0.5;
            let on = *item == sel;
            if on {
                frame.round_rect(rr, 14.0, pal().accent);
            } else if hit(ctx.pointer.pos, rr) {
                frame.round_rect(rr, 14.0, pal().card_selected);
            }
            hits.menu.push((rr, *item));
            let fav = self
                .selected_song()
                .is_some_and(|s| self.wheel.is_favorite(s));
            let (text, keys): (&str, &[Action]) = match item {
                Item::Favorite if fav => ("Remove from favorites", &[Action::Favorite]),
                Item::Favorite => ("Add to favorites", &[Action::Favorite]),
                Item::Modifiers => ("Modifiers", &[]),
                Item::Practice => ("Practice a section", &[]),
                Item::ShowAll if self.wheel.show_all() => {
                    ("Show only songs in my range", &[Action::ToggleFilter])
                }
                Item::ShowAll => ("Show all songs", &[Action::ToggleFilter]),
                Item::Range => ("Difficulty range", &[Action::RangeDown, Action::RangeUp]),
                Item::Search => ("Search", &[Action::Search]),
                Item::Random => ("Random song", &[Action::Random]),
                Item::Profile => ("Player profiles", &[]),
                Item::Online => ("Online leaderboards", &[]),
            };
            let mut x = rr.x + 24.0;
            if *item == Item::Favorite {
                ui::star(frame, f.semi, [x + 14.0, cy], 30.0, ui::STAR, fav);
                x += 44.0;
            }
            ui::label(frame, f.semi, text, x, cy, 26.0, pal().text, Align::Left);
            x += frame.measure_text(f.semi, text, 26.0)[0] + 32.0;
            if *item == Item::Range {
                let g = self.wheel.range();
                let label = format!("{} \u{b7} {} \u{b7} {}", g.min(), g.nominal(), g.max());
                for up in [false, true] {
                    let br = Rect::new(x, rr.y + 8.0, 48.0, rr.h - 16.0);
                    let dir = if up { Dir::Right } else { Dir::Left };
                    ui::arrow_button(frame, br, dir, up || g.min() > 1, hit(ctx.pointer.pos, br));
                    hits.range.push((br, up));
                    x += 48.0 + 14.0;
                    if !up {
                        ui::label(
                            frame,
                            f.xbold,
                            &label,
                            x + 75.0,
                            cy,
                            26.0,
                            pal().text,
                            Align::Center,
                        );
                        x += 150.0 + 14.0;
                    }
                }
            }
            let sc = if *item == Item::Modifiers {
                if self.double_tap > 0.0 {
                    "START \u{d7}2".to_string()
                } else {
                    String::new()
                }
            } else {
                shortcut(ctx, keys)
            };
            ui::label(
                frame,
                f.body,
                &sc,
                rr.x + rr.w - 24.0,
                cy,
                19.0,
                if on { pal().text } else { pal().muted },
                Align::Right,
            );
        }
    }

    pub(super) fn draw_grid(&self, ctx: &Ctx, frame: &mut Frame<'_>, hits: &mut Hits) {
        let Some(grid) = self.keys else {
            return;
        };
        let f = &ctx.fonts;
        const CELL: f32 = 66.0;
        let h = 20.0 + ROWS as f32 * CELL + 14.0;
        let r = Rect::new(PANEL_X, H - 100.0 - h, PANEL_W, h);
        ui::card(
            frame,
            r,
            18.0,
            pal().card.with_alpha(0.98),
            pal().accent,
            3.0,
        );
        let cw = (r.w - 32.0) / COLS as f32;
        for row in 0..ROWS {
            for col in 0..COLS {
                let key = KeyGrid::key_at(col, row);
                let kr = Rect::new(
                    r.x + 16.0 + col as f32 * cw + 3.0,
                    r.y + 20.0 + row as f32 * CELL,
                    cw - 6.0,
                    CELL - 6.0,
                );
                if grid.col == col && grid.row == row {
                    frame.round_rect(kr, 10.0, pal().accent);
                } else if hit(ctx.pointer.pos, kr) {
                    frame.round_rect(kr, 10.0, pal().card_selected);
                } else {
                    frame.round_rect(kr, 10.0, pal().tile);
                }
                let mut buf = [0u8; 4];
                let (t, px): (&str, f32) = match key {
                    Key::Char(c) => (c.encode_utf8(&mut buf), 28.0),
                    Key::Space => ("SPACE", 15.0),
                    Key::Delete => ("DEL", 15.0),
                    Key::Clear => ("CLEAR", 15.0),
                    Key::Done => ("DONE", 15.0),
                };
                ui::label(
                    frame,
                    f.xbold,
                    t,
                    kr.x + kr.w * 0.5,
                    kr.y + kr.h * 0.5,
                    px,
                    pal().text,
                    Align::Center,
                );
                hits.keys.push((kr, key));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_fit_the_scene() {
        let song = Scene {
            song: true,
            ..Scene::default()
        };
        assert_eq!(
            items(song),
            [
                Item::Favorite,
                Item::Modifiers,
                Item::Practice,
                Item::ShowAll,
                Item::Range,
                Item::Search,
                Item::Random,
                Item::Profile
            ]
        );
        let groups = Scene {
            groups: true,
            ..Scene::default()
        };
        assert_eq!(
            items(groups),
            [Item::ShowAll, Item::Range, Item::Search, Item::Profile]
        );
        // A public cabinet leaves the owner's things out.
        let kiosk = |s: Scene| Scene {
            kiosk: true,
            guest: true,
            ..s
        };
        assert_eq!(
            items(kiosk(song)),
            [Item::Modifiers, Item::Practice, Item::Search, Item::Random]
        );
        assert_eq!(items(kiosk(groups)), [Item::Search]);
        // No range in the traditional menu or while searching.
        for s in [
            Scene {
                traditional: true,
                ..song
            },
            Scene {
                searching: true,
                ..song
            },
        ] {
            assert!(!items(s).contains(&Item::Range));
            assert!(!items(s).contains(&Item::ShowAll));
            assert!(items(s).contains(&Item::Favorite));
        }
    }

    #[test]
    fn rows_wrap() {
        let v = [Item::ShowAll, Item::Range, Item::Search];
        assert_eq!(step(&v, Item::ShowAll, -1), Item::Search);
        assert_eq!(step(&v, Item::Search, 1), Item::ShowAll);
        // The selected row went away: back to the first.
        assert_eq!(step(&v, Item::Favorite, 1), Item::ShowAll);
    }

    #[test]
    fn every_key_is_reachable_with_the_arrows() {
        let mut g = KeyGrid::default();
        assert_eq!(g.key(), Key::Char('A'));
        // Up, then Left: DONE is two steps from the start.
        g.step(Action::Up);
        g.step(Action::Left);
        assert_eq!(g.key(), Key::Done);
        let mut seen = Vec::new();
        for _ in 0..ROWS {
            for _ in 0..COLS {
                seen.push(g.key());
                g.step(Action::Right);
            }
            g.step(Action::Down);
        }
        for c in LETTERS {
            assert!(seen.contains(&Key::Char(char::from(*c))));
        }
        for k in [Key::Space, Key::Delete, Key::Clear, Key::Done] {
            assert!(seen.contains(&k));
        }
    }
}
