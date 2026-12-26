//! Online rankings, and a profile's connection to them (docs/ONLINE.md).
//! Opened from the wheel's Start menu.
//!
//! Left: rows to pick with Up/Down and change with Left/Right, so all of it
//! works on a dance pad. Right: the ranking of the wheel's song, or how to
//! connect: a code to scan with a phone, because a pad can't type.
//!
//! Every profile on the PC has its own switch here, so a parent can keep a
//! child's scores off the rankings (Lee, Dec 26).

use stepcraft_config::bindings::Action;
use stepcraft_gameplay::flow::FlowConfig;
use stepcraft_gameplay::{
    ChartStyle, ChartSummary, FlowCommand, FlowController, Screen as FlowScreen,
};
use stepcraft_render::{Align, Color, Frame, Rect, Renderer};

use super::menu::look::{self, YELLOW};
use super::profile::{empty, panel, soft, thousands, FOOT_H, HEAD_H, MARGIN, PAD, SHADE};
use super::Next;
use crate::app::{Ctx, Input};
use crate::library::SongMeta;
use crate::online::{Entry, Query};
use crate::theme::{self, pal, H, W};
use crate::ui::{self, hit, label as text, Cap, Dir};

const GAP: f32 = 24.0;
const LEFT_W: f32 = 660.0;
const ROW_H: f32 = 74.0;
const WHITE: Color = Color::WHITE;
/// Places on one page of the ranking.
const PAGE: usize = 12;
/// Speed filters: what the server calls them, and their names here.
const SPEEDS: [(&str, &str); 3] = [("any", "Any"), ("x", "Multipliers only"), ("1x", "1X only")];

/// The song whose ranking is shown.
#[derive(Debug, Clone)]
pub struct Target {
    pub meta: SongMeta,
    /// Simfile index of player 1's chart.
    pub chart: usize,
    pub style: ChartStyle,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Row {
    Player,
    // The ranking.
    Level,
    Input,
    Speed,
    SongSpeed,
    Places,
    Report,
    Account,
    // The account.
    Connect,
    /// What goes online: asked once after connecting.
    RankMe,
    OnlySync,
    Online,
    Ranked,
    /// Turned off: what is online already goes, or stays.
    Remove,
    Leave,
    Sharing,
    UseSaved,
    KeepMine,
    Follow,
    GoBack,
    SignOut,
    Rankings,
}

pub struct OnlineScreen {
    target: Option<Target>,
    charts: Vec<ChartSummary>,
    /// Steps hashes by simfile chart.
    steps: Vec<String>,
    level: usize,
    profiles: Vec<String>,
    who: usize,
    keyboard: bool,
    speed: usize,
    slow: bool,
    page: usize,
    /// Whose name to report, and whether Start was pressed once.
    report: usize,
    sure: bool,
    version: usize,
    account: bool,
    /// Something was turned off while there is something online: the rankings,
    /// or everything (`true`).
    leaving: Option<bool>,
    sel: Row,
    qr: Option<(String, qrcodegen::QrCode)>,
    flow: FlowController,
    rows_at: std::cell::RefCell<Vec<(Rect, Row)>>,
}

impl OnlineScreen {
    pub fn new(ctx: &mut Ctx, target: Option<Target>) -> Self {
        // Who plays now comes first, then everybody else on this PC.
        let playing = ctx.session.iter().filter(|s| !s.traditional);
        let mut profiles: Vec<String> = Vec::new();
        for p in playing
            .flat_map(|s| &s.presets)
            .chain(&ctx.store.launchers().launchers)
        {
            if !p.session_only && !p.guest() && !profiles.contains(&p.name) {
                profiles.push(p.name.clone());
            }
        }
        let (mut charts, mut steps, mut level) = (Vec::new(), Vec::new(), 0);
        if let Some(t) = &target {
            charts = t.meta.summary.charts.clone();
            charts.retain(|c| c.style == t.style);
            charts.sort_by_key(|c| (c.difficulty, c.meter));
            level = charts.iter().position(|c| c.index == t.chart).unwrap_or(0);
            steps = stepcraft_chart::hash_song_file(&t.meta.file)
                .map_err(|e| log::warn!("online: {e}"))
                .unwrap_or_default()
                .into_iter()
                .map(|h| h.steps)
                .collect();
        }
        let mut s = OnlineScreen {
            account: target.is_none(),
            target,
            charts,
            steps,
            level,
            profiles,
            who: 0,
            keyboard: false,
            speed: 0,
            slow: false,
            page: 0,
            report: 0,
            sure: false,
            version: 0,
            leaving: None,
            sel: Row::Level,
            qr: None,
            flow: FlowController::new(FlowConfig::default()),
            rows_at: Default::default(),
        };
        s.whose(ctx);
        // The first time, this is where to start.
        if ctx
            .online
            .account(s.profile())
            .is_none_or(|a| a.ranked.is_none())
            || ctx.online.question(s.profile()).is_some()
        {
            s.account = true;
        }
        s.sel = s.first(ctx);
        s
    }

    fn profile(&self) -> &str {
        self.profiles.get(self.who).map_or("", String::as_str)
    }

    /// The ranking opens on what the profile plays on.
    fn whose(&mut self, ctx: &Ctx) {
        if let Some(l) = ctx.store.launchers().get(self.profile()) {
            self.keyboard = crate::skill::on_keyboard(ctx.store.profile(), l);
        }
        self.page = 0;
        self.version = 0;
    }

    fn rows(&self, ctx: &Ctx) -> Vec<Row> {
        let mut v = Vec::new();
        if self.profiles.len() > 1 {
            v.push(Row::Player);
        }
        if !self.account {
            v.extend([Row::Level, Row::Input, Row::Speed, Row::SongSpeed]);
            let places = self.places(ctx);
            if places > PAGE {
                v.push(Row::Places);
            }
            if places > 0 && ctx.online.account(self.profile()).is_some() {
                v.push(Row::Report);
            }
            v.push(Row::Account);
            return v;
        }
        let me = self.profile();
        match ctx.online.account(me) {
            _ if self.leaving.is_some() => return vec![Row::Leave, Row::Remove],
            None if self.profiles.is_empty() => {}
            None => v.push(Row::Connect),
            Some(a) if a.ranked.is_none() => v.extend([Row::RankMe, Row::OnlySync, Row::SignOut]),
            Some(_) if ctx.online.question(me).is_some() => {
                return vec![Row::UseSaved, Row::KeepMine]
            }
            Some(a) => {
                v.push(Row::Online);
                if a.on {
                    v.push(Row::Ranked);
                    if a.ranks() {
                        v.push(Row::Sharing);
                    }
                    if ctx.online.kept_by(me).is_none() {
                        v.push(Row::Follow);
                        if ctx.online.versions(me).len() > 1 {
                            v.push(Row::GoBack);
                        }
                    }
                }
                v.push(Row::SignOut);
            }
        }
        if self.target.is_some() {
            v.push(Row::Rankings);
        }
        v
    }

    /// Where the highlight starts: not on the player.
    fn first(&self, ctx: &Ctx) -> Row {
        let rows = self.rows(ctx);
        let skip = usize::from(rows.len() > 1 && rows[0] == Row::Player);
        rows.get(skip).copied().unwrap_or(Row::Rankings)
    }

    fn query(&self) -> Option<Query> {
        let c = self.charts.get(self.level)?;
        let steps = self.steps.get(c.index).filter(|s| !s.is_empty())?;
        Some(Query {
            steps: steps.clone(),
            keyboard: self.keyboard,
            speed: SPEEDS[self.speed].0,
            slow: self.slow,
            profile: self.profile().to_string(),
        })
    }

    fn places(&self, ctx: &Ctx) -> usize {
        self.query()
            .and_then(|q| match ctx.online.shown_board(&q) {
                Some(Ok(b)) => Some(b.top.len()),
                _ => None,
            })
            .unwrap_or(0)
    }

    /// The names that can be reported: everyone on the page but oneself.
    fn others(&self, ctx: &Ctx) -> Vec<String> {
        let Some(Ok(b)) = self
            .query()
            .and_then(|q| ctx.online.shown_board(&q).cloned())
        else {
            return Vec::new();
        };
        b.top
            .iter()
            .skip(self.page * PAGE)
            .take(PAGE)
            .filter(|e| !e.me)
            .map(|e| e.name.clone())
            .collect()
    }

    fn change(&mut self, ctx: &mut Ctx, row: Row, by: isize) {
        let turn = |at: usize, n: usize| (at as isize + by).rem_euclid(n.max(1) as isize) as usize;
        match row {
            Row::Player => {
                self.who = turn(self.who, self.profiles.len());
                ctx.online.link = None;
                self.whose(ctx);
            }
            Row::Level => self.level = turn(self.level, self.charts.len()),
            Row::Input => self.keyboard = !self.keyboard,
            Row::Speed => self.speed = turn(self.speed, SPEEDS.len()),
            Row::SongSpeed => self.slow = !self.slow,
            Row::Places => self.page = turn(self.page, self.places(ctx).div_ceil(PAGE)),
            Row::Report => self.report = turn(self.report, self.others(ctx).len()),
            Row::GoBack => {
                self.version = turn(
                    self.version,
                    ctx.online.versions(self.profile()).len().saturating_sub(1),
                );
            }
            Row::Online | Row::Ranked | Row::Sharing | Row::Follow => self.pick(ctx, row),
            _ => return,
        }
        if !matches!(row, Row::Places | Row::Report) {
            self.page = 0;
        }
        if row != Row::Report {
            self.report = 0;
        }
        self.sure = false;
    }

    fn pick(&mut self, ctx: &mut Ctx, row: Row) {
        let me = self.profile().to_string();
        let sure = std::mem::take(&mut self.sure);
        match row {
            Row::Account => {
                self.account = true;
                self.sel = self.first(ctx);
            }
            Row::Rankings => {
                self.account = false;
                ctx.online.link = None;
                self.sel = self.first(ctx);
            }
            Row::Connect => ctx.online.connect(&me),
            Row::RankMe | Row::OnlySync => {
                ctx.online.set_ranked(&ctx.store, &me, row == Row::RankMe);
                self.sel = self.first(ctx);
            }
            Row::Online | Row::Ranked => {
                let Some(a) = ctx.online.account(&me) else {
                    return;
                };
                let all = row == Row::Online;
                let on = !if all { a.on } else { a.ranks() };
                // Synced results are there as soon as it was on.
                let there = all || a.has_scores;
                if all {
                    ctx.online.set_on(&me, on);
                } else {
                    ctx.online.set_ranked(&ctx.store, &me, on);
                }
                if !on && there {
                    self.leaving = Some(all);
                    self.sel = Row::Leave;
                }
            }
            Row::Leave => {
                self.leaving = None;
                self.sel = self.first(ctx);
            }
            Row::Sharing => {
                let on = ctx.online.account(&me).is_some_and(|a| a.share);
                ctx.online.set_share(&ctx.store, &me, !on);
            }
            Row::Follow => {
                let on = ctx.online.account(&me).is_some_and(|a| a.settings.on);
                ctx.online.set_follow(&me, !on);
            }
            Row::UseSaved | Row::KeepMine => {
                ctx.online.answer(&mut ctx.store, &me, row == Row::UseSaved);
                self.sel = self.first(ctx);
            }
            // These want Start twice.
            Row::GoBack | Row::SignOut | Row::Report | Row::Remove if !sure => self.sure = true,
            Row::Remove => {
                ctx.online.remove(&me, self.leaving == Some(true));
                self.leaving = None;
                self.sel = self.first(ctx);
            }
            Row::GoBack => {
                if let Some((v, ..)) = ctx.online.versions(&me).get(self.version + 1).cloned() {
                    ctx.online.go_back_to(&me, v);
                }
            }
            Row::SignOut => {
                ctx.online.sign_out(&me);
                self.sel = self.first(ctx);
            }
            Row::Report => {
                if let Some(name) = self.others(ctx).get(self.report).cloned() {
                    ctx.online.report(&me, &name);
                }
            }
            _ => self.change(ctx, row, 1),
        }
    }

    pub fn update(&mut self, ctx: &mut Ctx, inputs: &[Input], r: &mut Renderer) -> Next {
        ctx.update_visualizer(r);
        if ctx.pointer.take_right_click() {
            return Self::back(ctx);
        }
        for i in inputs {
            match self
                .flow
                .input(FlowScreen::Wheel, i.player, i.action, i.pressed, i.time)
            {
                Some(FlowCommand::QuitGame) => return Next::Quit,
                Some(FlowCommand::Back) => return Self::back(ctx),
                _ => {}
            }
            if !i.pressed {
                continue;
            }
            let rows = self.rows(ctx);
            let at = rows.iter().position(|r| *r == self.sel).unwrap_or(0);
            let n = rows.len().max(1);
            match i.action {
                Action::Up | Action::Down => {
                    let by = if i.action == Action::Down { 1 } else { n - 1 };
                    if let Some(row) = rows.get((at + by) % n) {
                        self.sel = *row;
                    }
                    self.sure = false;
                    ctx.online.note = None;
                }
                Action::Left => self.change(ctx, self.sel, -1),
                Action::Right => self.change(ctx, self.sel, 1),
                Action::Start => {
                    self.flow.consume_start(i.player);
                    self.pick(ctx, self.sel);
                }
                _ => {}
            }
        }
        if let Some(FlowCommand::QuitGame) = self.flow.update(FlowScreen::Wheel, ctx.now) {
            return Next::Quit;
        }
        if let Some(c) = ctx.pointer.take_click() {
            let row = self
                .rows_at
                .borrow()
                .iter()
                .find(|(r, _)| r.contains(c))
                .copied();
            if let Some((_, row)) = row {
                if row != self.sel {
                    self.sure = false;
                }
                self.sel = row;
                self.pick(ctx, row);
            }
        }
        // Rows come and go: connected, or a question from another PC.
        if self.leaving.is_some() && ctx.online.account(self.profile()).is_none() {
            self.leaving = None;
        }
        if !self.rows(ctx).contains(&self.sel) {
            self.sel = self.first(ctx);
        }
        if !self.account {
            if let Some(q) = self.query() {
                ctx.online.board(&q, ctx.now);
            }
        }
        self.follow_code(ctx);
        Next::Stay
    }

    fn back(ctx: &mut Ctx) -> Next {
        ctx.online.link = None;
        ctx.online.note = None;
        Next::Wheel
    }

    fn follow_code(&mut self, ctx: &Ctx) {
        let url = ctx.online.link.as_ref().map(|l| l.url.clone());
        match url.filter(|u| !u.is_empty()) {
            None => self.qr = None,
            Some(u) if self.qr.as_ref().is_some_and(|(of, _)| *of == u) => {}
            Some(u) => {
                self.qr = qrcodegen::QrCode::encode_text(&u, qrcodegen::QrCodeEcc::Medium)
                    .ok()
                    .map(|q| (u, q));
            }
        }
    }

    // ---- drawing ---------------------------------------------------------------

    pub fn draw(&self, ctx: &Ctx, frame: &mut Frame<'_>) {
        super::menu::draw_backdrop(ctx, frame);
        self.draw_header(ctx, frame);
        let top = HEAD_H + GAP;
        let h = H - FOOT_H - GAP - top;
        let left = Rect::new(MARGIN, top, LEFT_W, h);
        let x = left.x + LEFT_W + GAP;
        let right = Rect::new(x, top, W - MARGIN - x, h);
        self.draw_rows(ctx, frame, left);
        if self.account {
            self.draw_account(ctx, frame, right);
        } else {
            self.draw_board(ctx, frame, right);
        }
        self.draw_footer(ctx, frame);
        ui::quit_hold(frame, &ctx.fonts, self.flow.quit_progress(ctx.now));
    }

    fn draw_header(&self, ctx: &Ctx, frame: &mut Frame<'_>) {
        let f = &ctx.fonts;
        frame.rect(
            Rect::new(0.0, 0.0, W, HEAD_H),
            look::NEAR_BLACK.with_alpha(SHADE),
        );
        let cy = HEAD_H * 0.5;
        let title = if self.account {
            "Online account"
        } else {
            "Online leaderboards"
        };
        look::text(frame, f, title, MARGIN, cy, 84.0, WHITE, Align::Left);
        let right = W - MARGIN;
        if let Some(t) = self.target.as_ref().filter(|_| !self.account) {
            let s = &t.meta.summary;
            let name = theme::fit_text(frame, f.semi, &s.title, 32.0, 800.0);
            text(
                frame,
                f.semi,
                &name,
                right,
                cy - 18.0,
                32.0,
                WHITE,
                Align::Right,
            );
            let by = theme::fit_text(frame, f.medium, &s.artist, 22.0, 800.0);
            text(
                frame,
                f.medium,
                &by,
                right,
                cy + 20.0,
                22.0,
                soft(),
                Align::Right,
            );
        }
    }

    /// A row's name, its value, and whether Left/Right change it.
    fn row(&self, ctx: &Ctx, row: Row) -> (String, String, bool) {
        let me = self.profile();
        let on = |b: bool| if b { "On" } else { "Off" }.to_string();
        let account = ctx.online.account(me);
        let again = |s: &str| {
            if self.sure && self.sel == row {
                "Press Start again".to_string()
            } else {
                s.to_string()
            }
        };
        let (name, value, turns) = match row {
            Row::Player => ("Player", me.to_string(), true),
            Row::Level => {
                let v = self.charts.get(self.level);
                let v = v.map(|c| format!("{} {}", c.difficulty.as_str(), c.meter));
                ("Level", v.unwrap_or_default(), self.charts.len() > 1)
            }
            Row::Input => {
                let v = if self.keyboard {
                    "Keyboard"
                } else {
                    "Dance pad"
                };
                ("Played on", v.into(), true)
            }
            Row::Speed => ("Arrow speed", SPEEDS[self.speed].1.into(), true),
            Row::SongSpeed => {
                let v = if self.slow {
                    "Below 100%"
                } else {
                    "100% and faster"
                };
                ("Song speed", v.into(), true)
            }
            Row::Places => {
                let first = self.page * PAGE + 1;
                let last = (first + PAGE - 1).min(self.places(ctx));
                ("Places", format!("{first} to {last}"), true)
            }
            Row::Report => {
                let names = self.others(ctx);
                let v = names.get(self.report).cloned().unwrap_or_default();
                ("Report a name", again(&v), names.len() > 1)
            }
            Row::Account => {
                let v = match account {
                    None => "Not signed in".into(),
                    Some(a) if !a.on => "Off".into(),
                    Some(a) => a.name.clone(),
                };
                ("Account", v, false)
            }
            Row::Connect => {
                let waiting = ctx.online.link.is_some();
                let v = if waiting { "New code" } else { "" };
                return ("Sign in".into(), v.into(), false);
            }
            Row::RankMe => ("Join the leaderboards", String::new(), false),
            Row::OnlySync => ("Sync only", String::new(), false),
            Row::Online => {
                let v = on(account.is_some_and(|a| a.on));
                return ("Online on this PC".into(), v, true);
            }
            Row::Ranked => (
                "Show on leaderboards",
                on(account.is_some_and(|a| a.ranks())),
                true,
            ),
            Row::Leave => ("Keep it online", String::new(), false),
            Row::Remove => ("Delete it", again(""), false),
            Row::Sharing => {
                let v = if account.is_some_and(|a| a.share) {
                    "Name, scores, skill"
                } else {
                    "Name and scores"
                };
                ("Others see", v.into(), true)
            }
            Row::UseSaved => ("Use the saved settings", String::new(), false),
            Row::KeepMine => ("Keep this PC's settings", String::new(), false),
            Row::Follow => (
                "Sync settings",
                on(account.is_some_and(|a| a.settings.on)),
                true,
            ),
            Row::GoBack => {
                let v = ctx.online.versions(me);
                let s = v.get(self.version + 1);
                let s = s.map(|(_, at, pc)| format!("{}, {pc}", ago(*at)));
                (
                    "Earlier settings",
                    again(&s.unwrap_or_default()),
                    v.len() > 2,
                )
            }
            Row::SignOut => ("Sign out", again(""), false),
            Row::Rankings => ("Leaderboard", String::new(), false),
        };
        (name.into(), value, turns)
    }

    fn draw_rows(&self, ctx: &Ctx, frame: &mut Frame<'_>, r: Rect) {
        let f = &ctx.fonts;
        frame.rect(r, Color::BLACK.with_alpha(SHADE));
        let mut hits = Vec::new();
        for (k, row) in self.rows(ctx).into_iter().enumerate() {
            let b = Rect::new(
                r.x + 12.0,
                r.y + 14.0 + k as f32 * ROW_H,
                r.w - 24.0,
                ROW_H - 8.0,
            );
            let cy = b.y + b.h * 0.5;
            let sel = row == self.sel;
            if sel {
                frame.rect(b, pal().accent);
            } else if hit(ctx.pointer.pos, b) {
                frame.rect(b, WHITE.with_alpha(0.1));
            }
            let (name, value, turns) = self.row(ctx, row);
            let x = b.x + 18.0;
            text(frame, f.semi, &name, x, cy, 25.0, WHITE, Align::Left);
            let mut right = b.x + b.w - 18.0;
            if turns && sel {
                ui::tri(frame, [right - 8.0, cy], 20.0, Dir::Right, WHITE);
                right -= 30.0;
            }
            let room = right - x - frame.measure_text(f.semi, &name, 25.0)[0] - 60.0;
            let value = theme::fit_text(frame, f.medium, &value, 23.0, room);
            let c = if sel { WHITE } else { soft() };
            text(frame, f.medium, &value, right, cy, 23.0, c, Align::Right);
            if turns && sel {
                let w = frame.measure_text(f.medium, &value, 23.0)[0];
                ui::tri(frame, [right - w - 22.0, cy], 20.0, Dir::Left, WHITE);
            }
            hits.push((b, row));
        }
        *self.rows_at.borrow_mut() = hits;
        if let Some(note) = &ctx.online.note {
            let lines = ui::wrap(frame, f.medium, note, 21.0, r.w - 2.0 * PAD);
            let mut y = r.y + r.h - 20.0 - 28.0 * lines.len() as f32;
            for l in lines {
                text(frame, f.medium, &l, r.x + PAD, y, 21.0, YELLOW, Align::Left);
                y += 28.0;
            }
        }
    }

    fn draw_board(&self, ctx: &Ctx, frame: &mut Frame<'_>, r: Rect) {
        let q = self.query();
        let b = q.as_ref().and_then(|q| ctx.online.shown_board(q));
        let note = match b {
            Some(Ok(b)) if b.total == 1 => "1 player".into(),
            Some(Ok(b)) if b.total > 1 => format!("{} players", thousands(b.total.into())),
            _ => String::new(),
        };
        let y = panel(ctx, frame, r, "RANKING", &note);
        let rest = Rect::new(r.x, y, r.w, r.y + r.h - y);
        let b = match b {
            _ if q.is_none() => {
                return empty(ctx, frame, rest, "This song can't have a leaderboard.")
            }
            None => return empty(ctx, frame, rest, "Loading"),
            Some(Err(e)) => return empty(ctx, frame, rest, e),
            Some(Ok(b)) if b.top.is_empty() => {
                return empty(ctx, frame, rest, "No scores yet. Be the first!")
            }
            Some(Ok(b)) => b,
        };
        let step = (rest.h - 16.0) / (PAGE as f32 + 4.0);
        let mut cy = y + step * 0.5;
        for e in b.top.iter().skip(self.page * PAGE).take(PAGE) {
            self.draw_entry(ctx, frame, r, cy, step, e);
            cy += step;
        }
        // Where the player is, when that is further down.
        let page = self.page * PAGE;
        let shown = b.top.iter().skip(page).take(PAGE).any(|e| e.me);
        let near: Vec<&Entry> = match b.top.iter().position(|e| e.me) {
            _ if shown => Vec::new(),
            Some(i) => b.top[i.saturating_sub(1)..(i + 2).min(b.top.len())]
                .iter()
                .collect(),
            None => {
                let i = b.near.iter().position(|e| e.me);
                i.map_or(Vec::new(), |i| {
                    b.near[i.saturating_sub(1)..(i + 2).min(b.near.len())]
                        .iter()
                        .collect()
                })
            }
        };
        if !near.is_empty() {
            let line = Rect::new(r.x + PAD, cy + step * 0.25 - 1.0, r.w - 2.0 * PAD, 2.0);
            frame.rect(line, WHITE.with_alpha(0.25));
            cy += step * 0.6;
            for e in near {
                self.draw_entry(ctx, frame, r, cy, step, e);
                cy += step;
            }
        }
    }

    fn draw_entry(&self, ctx: &Ctx, frame: &mut Frame<'_>, r: Rect, cy: f32, h: f32, e: &Entry) {
        let f = &ctx.fonts;
        if e.me {
            let b = Rect::new(r.x + 10.0, cy - h * 0.5 + 2.0, r.w - 20.0, h - 4.0);
            frame.rect(b, pal().accent.with_alpha(0.45));
        }
        let rank = thousands(e.rank.into());
        text(
            frame,
            f.heavy,
            &rank,
            r.x + 96.0,
            cy,
            28.0,
            WHITE,
            Align::Right,
        );
        let name = theme::fit_text(frame, f.semi, &e.name, 26.0, 400.0);
        text(
            frame,
            f.semi,
            &name,
            r.x + 128.0,
            cy,
            26.0,
            WHITE,
            Align::Left,
        );
        let speed = match e.rate {
            Some(rate) => format!("{}, song at {:.0}%", e.speed, rate * 100.0),
            None => e.speed.clone(),
        };
        text(
            frame,
            f.medium,
            &speed,
            r.x + 560.0,
            cy,
            22.0,
            soft(),
            Align::Left,
        );
        let right = r.x + r.w - PAD;
        text(
            frame,
            f.heavy,
            &percent(e.score),
            right,
            cy,
            28.0,
            WHITE,
            Align::Right,
        );
        let grade = if e.full_combo {
            format!("FC  {}", e.grade)
        } else {
            e.grade.clone()
        };
        text(
            frame,
            f.bold,
            &grade,
            right - 150.0,
            cy,
            24.0,
            YELLOW,
            Align::Right,
        );
    }

    /// What the chosen switch changes, and when you'd want that.
    fn about(&self) -> Option<(&'static str, String)> {
        let (head, body) = match self.sel {
            Row::Online => ("Online on this PC", "Off: this PC doesn't send or get anything for you. Turn it off to play without saving online."),
            Row::Ranked => ("Show on leaderboards", "On: other players see your name and best scores. Turn it off to keep new scores to yourself, on all your PCs."),
            Row::Sharing => ("Others see", "Choose if other players also see your skill level, how fast you can play, and how many songs and steps you have played."),
            Row::Follow => ("Sync settings", "On: this PC uses the same settings as your other PCs. Turn it off if this PC needs its own."),
            Row::GoBack => ("Earlier settings", "Brings back your settings from the time shown. Use it when a change from another PC isn't what you want."),
            Row::SignOut => ("Sign out", "This PC stops sending your scores and settings. What is already online stays there."),
            _ => return None,
        };
        Some((head, body.into()))
    }

    fn draw_account(&self, ctx: &Ctx, frame: &mut Frame<'_>, r: Rect) {
        let me = self.profile();
        if me.is_empty() {
            let y = panel(ctx, frame, r, "ACCOUNT", "");
            let why = "Guests can't go on the leaderboards. Choose your own profile to sign in.";
            return empty(ctx, frame, Rect::new(r.x, y, r.w, r.y + r.h - y), why);
        }
        if let Some(l) = ctx.online.link.as_ref().filter(|l| l.profile == me) {
            return self.draw_code(ctx, frame, r, l);
        }
        let mut say: Vec<(&str, String)> = Vec::new();
        match ctx.online.account(me) {
            Some(_) if self.leaving == Some(true) => {
                say.push((
                    "You are offline",
                    format!("This PC no longer sends anything for {me}."),
                ));
                say.push((
                    "Delete what is online?",
                    format!("This deletes {me}'s scores and settings online. You can't undo it. Everything on this PC stays."),
                ));
                say.push((
                    "No online backup after that",
                    "Your old scores won't be sent again, even if you go back online.".into(),
                ));
            }
            Some(_) if self.leaving.is_some() => {
                say.push((
                    "You left the leaderboards",
                    format!("New scores by {me} won't go on them, on any PC."),
                ));
                say.push((
                    "Delete your old scores from them?",
                    "You can't undo this. The scores on your PCs stay.".into(),
                ));
            }
            Some(a) if a.ranked.is_none() => {
                say.push(("Signed in as", a.name.clone()));
                say.push((
                    "Join the leaderboards",
                    "Other players can see your name and best scores. Your scores and settings also sync between your PCs.".into(),
                ));
                say.push((
                    "Sync only",
                    "Your scores and settings sync between your PCs. Other players can't see them."
                        .into(),
                ));
                say.push((
                    "You can change this later",
                    "Only songs you play from now on can go on the leaderboards.".into(),
                ));
            }
            None => {
                say.push((
                    "No account needed",
                    "Every part of the game works offline. Sign in if you want to:".into(),
                ));
                for what in [
                    "Compete on the leaderboards",
                    "Keep your scores and settings in sync between PCs",
                    "Back up your data",
                ] {
                    say.push(("", format!("\u{2022}  {what}")));
                }
                say.push((
                    "How to sign in",
                    "Press Start to get a code. Scan it with your phone and sign in there. Your family can share one account, and each person gets their own name.".into(),
                ));
                say.push((
                    "What others see",
                    "Your name and scores, and only if you join the leaderboards.".into(),
                ));
                say.push((
                    "Back up without an account",
                    format!(
                        "Close the game and copy this folder: {}",
                        ctx.store.dir().display()
                    ),
                ));
            }
            Some(a) => {
                if let Some(s) = ctx.online.question(me) {
                    say.push((
                        "Use your saved settings?",
                        format!("They were saved on {}, {}.", s.label, ago(s.at)),
                    ));
                    say.push((
                        "What changes on this PC",
                        "Arrow speed, levels, modifiers, noteskin, timing, theme and favorites. Graphics, sound and controls stay as they are.".into(),
                    ));
                } else {
                    if a.rename {
                        say.push((
                            "Choose a new name",
                            format!(
                                "Your name isn't allowed. Pick a new one at {}/account to get back on the leaderboards.",
                                ctx.online.address()
                            ),
                        ));
                    }
                    say.push(("Signed in as", a.name.clone()));
                    if let Some(about) = self.about() {
                        say.push(about);
                    }
                    let kept = ctx.online.kept_by(me);
                    if !a.on {
                        say.push((
                            "Online is off",
                            format!(
                                "This PC sends nothing for {me}. You can still play everything."
                            ),
                        ));
                    } else if let Some(k) = kept {
                        say.push((
                            "Scores and settings",
                            format!("They are saved online by {k}, who uses the same online name."),
                        ));
                    } else {
                        say.push((
                            "Scores and settings",
                            if a.settings.on {
                                "They are saved online and sync between your PCs. Graphics, sound and controls are separate on each PC."
                            } else {
                                "Your scores sync between your PCs. Your settings stay on this PC."
                            }
                            .into(),
                        ));
                        say.push((
                            "Not backed up online",
                            format!("Your songs, the full record of every play, and your graphics, sound and controls. To back those up, copy this folder: {}", ctx.store.dir().display()),
                        ));
                    }
                    say.push((
                        "Your account",
                        format!(
                            "Go to {}/account to change your name, download your data or delete your account.",
                            ctx.online.address()
                        ),
                    ));
                }
            }
        }
        let f = &ctx.fonts;
        let mut y = panel(ctx, frame, r, &me.to_uppercase(), "") + 24.0;
        for (head, body) in say {
            // Without a heading it is a line of the list above.
            if head.is_empty() {
                y -= 24.0;
            } else {
                text(frame, f.bold, head, r.x + PAD, y, 28.0, WHITE, Align::Left);
                y += 40.0;
            }
            for l in ui::wrap(frame, f.medium, &body, 24.0, r.w - 2.0 * PAD) {
                text(frame, f.medium, &l, r.x + PAD, y, 24.0, soft(), Align::Left);
                y += 34.0;
            }
            y += 30.0;
        }
    }

    fn draw_code(&self, ctx: &Ctx, frame: &mut Frame<'_>, r: Rect, l: &crate::online::Link) {
        let f = &ctx.fonts;
        let y = panel(ctx, frame, r, "SCAN WITH YOUR PHONE", "");
        let rest = Rect::new(r.x, y, r.w, r.y + r.h - y);
        if let Some(e) = &l.error {
            return empty(ctx, frame, rest, e);
        }
        let Some((_, qr)) = &self.qr else {
            return empty(ctx, frame, rest, "Getting a code");
        };
        let cx = r.x + r.w * 0.5;
        // Whole pixels per module, with the quiet border scanners need.
        let n = qr.size() + 8;
        let px = (440.0 / n as f32).floor();
        let size = px * n as f32;
        let (x0, y0) = ((cx - size * 0.5).round(), y + 16.0);
        frame.rect(Rect::new(x0, y0, size, size), WHITE);
        for row in 0..qr.size() {
            let mut col = 0;
            while col < qr.size() {
                // One rectangle per run of dark modules: no seams.
                let from = col;
                while col < qr.size() && qr.get_module(col, row) {
                    col += 1;
                }
                if col > from {
                    let at = |k: i32| (k + 4) as f32 * px;
                    let w = (col - from) as f32 * px;
                    frame.rect(Rect::new(x0 + at(from), y0 + at(row), w, px), Color::BLACK);
                }
                col += 1;
            }
        }
        let mut cy = y0 + size + 50.0;
        let or = format!("or open {}/link and type", ctx.online.address());
        text(frame, f.medium, &or, cx, cy, 24.0, soft(), Align::Center);
        cy += 62.0;
        ui::spaced(
            frame,
            f.heavy,
            &l.code,
            cx,
            cy,
            64.0,
            6.0,
            WHITE,
            Align::Center,
        );
        cy += 70.0;
        let what = "Sign in on your phone and choose your name. This screen then continues.";
        text(frame, f.medium, what, cx, cy, 24.0, soft(), Align::Center);
    }

    fn draw_footer(&self, ctx: &Ctx, frame: &mut Frame<'_>) {
        let f = &ctx.fonts;
        frame.rect(
            Rect::new(0.0, H - FOOT_H, W, FOOT_H),
            look::NEAR_BLACK.with_alpha(SHADE),
        );
        let cy = H - FOOT_H * 0.5;
        let mut x = MARGIN;
        for (cap, what) in [
            (Cap::UpDown, "Choose"),
            (Cap::LeftRight, "Change"),
            (Cap::Text("START"), "Select"),
            (Cap::Text("BACK"), "Songs"),
        ] {
            x += ui::keycap(frame, f, x, cy, cap, false, 68.0) + 12.0;
            text(frame, f.body, what, x, cy, 22.0, WHITE, Align::Left);
            x += frame.measure_text(f.body, what, 22.0)[0] + 40.0;
        }
    }
}

/// A score as sent online (percent times 10,000), rounded like the game's own;
/// only a perfect one says 100.
pub fn percent(score: u32) -> String {
    let c = match (score + 50) / 100 {
        10_000 if score < 1_000_000 => 9_999,
        c => c,
    };
    format!("{}.{:02}%", c / 100, c % 100)
}

/// "3 hours ago".
fn ago(at: u64) -> String {
    let s = stepcraft_config::now_unix().saturating_sub(at);
    let (n, unit) = match s {
        0..=89 => return "just now".into(),
        90..=5_399 => ((s + 30) / 60, "minute"),
        5_400..=129_599 => ((s + 1_800) / 3_600, "hour"),
        _ => ((s + 43_200) / 86_400, "day"),
    };
    format!("{n} {unit}{} ago", if n == 1 { "" } else { "s" })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scores_and_times_read_well() {
        assert_eq!(percent(1_000_000), "100.00%");
        assert_eq!(percent(999_990), "99.99%");
        assert_eq!(percent(796_296), "79.63%");
        assert_eq!(percent(9_020), "0.90%");
        let now = stepcraft_config::now_unix();
        assert_eq!(ago(now), "just now");
        assert_eq!(ago(now - 100), "2 minutes ago");
        assert_eq!(ago(now - 3 * 3600), "3 hours ago");
        assert_eq!(ago(now - 49 * 3600), "2 days ago");
    }
}
