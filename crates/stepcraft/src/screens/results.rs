//! Results: grade, percent, judgment counts, max combo, FAILED tag.

use stepcraft_chart::Difficulty;
use stepcraft_config::bindings::{Action, PlayMode};
use stepcraft_config::ScoreOutcome;
use stepcraft_gameplay::{Grade, JudgmentCounts, TapJudgment};
use stepcraft_render::{Align, Color, Frame, Rect};

use super::gameplay::PlayRequest;
use super::Next;
use crate::app::{Ctx, Input};
use crate::library::SongMeta;
use crate::theme::{self, difficulty_color, grade_color, judgment_color, pal, plain, style, H, W};

/// Autoplay returns to the wheel after this long.
const AUTOPLAY_RETURN: f64 = 6.0;

#[derive(Debug, Clone)]
pub struct PlayerResult {
    pub grade: Grade,
    /// 0..=1.
    pub percent: f64,
    pub counts: JudgmentCounts,
    pub max_combo: u32,
    pub failed: bool,
    pub difficulty: Difficulty,
    pub meter: i32,
    pub speed_mod: String,
    /// The preset (player profile) the player picked.
    pub preset: String,
    /// Life (0-1) over the song.
    pub life: Vec<f32>,
    /// New best / new record, when the score was saved.
    pub outcome: Option<ScoreOutcome>,
}

#[derive(Debug, Clone)]
pub struct ResultsData {
    pub meta: SongMeta,
    pub mode: PlayMode,
    pub players: Vec<PlayerResult>,
    pub autoplay: bool,
    pub request: PlayRequest,
}

pub struct ResultsScreen {
    data: ResultsData,
    entered: f64,
    /// Start must be pressed on this screen (not still held from gameplay).
    start_down: bool,
}

impl ResultsScreen {
    pub fn new(ctx: &mut Ctx, data: ResultsData) -> Self {
        ResultsScreen {
            data,
            entered: ctx.now,
            start_down: false,
        }
    }

    pub fn update(&mut self, ctx: &mut Ctx, inputs: &[Input]) -> Next {
        // Ignore input for a moment so a mashed panel doesn't skip results.
        let ready = ctx.now - self.entered > 0.6;
        for i in inputs {
            match (i.action, i.pressed) {
                (Action::Start, true) => self.start_down = ready,
                (Action::Start, false) if self.start_down => return Next::Wheel,
                (Action::Back, true) if ready => return Next::Wheel,
                _ => {}
            }
        }
        if self.data.autoplay && ctx.now - self.entered >= AUTOPLAY_RETURN {
            return Next::Wheel;
        }
        Next::Stay
    }

    pub fn draw(&self, ctx: &Ctx, frame: &mut Frame<'_>) {
        let f = ctx.fonts;
        let d = &self.data;
        theme::backdrop(frame);
        frame.text(
            f.heading,
            "RESULTS",
            [W * 0.5, 24.0],
            &style(84.0, pal().accent, Align::Center),
        );
        frame.text(
            f.heading,
            &theme::ellipsize(&d.meta.summary.title, 40),
            [W * 0.5, 130.0],
            &style(52.0, pal().text, Align::Center),
        );
        let sub = match d.players.as_slice() {
            [p] => format!(
                "{}  -  {} {}  -  {}  {}",
                d.meta.summary.artist,
                p.difficulty.as_str(),
                p.meter,
                p.speed_mod,
                d.mode.label()
            ),
            _ => format!("{}  -  {}", d.meta.summary.artist, d.mode.label()),
        };
        let dc = d
            .players
            .first()
            .map_or(pal().text, |p| difficulty_color(p.difficulty));
        frame.text(
            f.body,
            &sub,
            [W * 0.5, 200.0],
            &plain(
                32.0,
                if d.players.len() == 1 {
                    dc.lerp(pal().text, 0.4)
                } else {
                    pal().text_dim
                },
                Align::Center,
            ),
        );

        let n = d.players.len().max(1);
        let slot = W / n as f32;
        let pw = (slot - 60.0).min(760.0);
        for (i, p) in d.players.iter().enumerate() {
            let cx = (i as f32 + 0.5) * slot;
            let x = cx - pw * 0.5;
            let y = 270.0;
            frame.rect(Rect::new(x, y, pw, 690.0), pal().panel);
            if n > 1 {
                frame.text(
                    f.heading,
                    &format!("P{}", i + 1),
                    [x + 24.0, y + 16.0],
                    &style(40.0, theme::player_color(i + 1), Align::Left),
                );
                frame.text(
                    f.body,
                    &format!("{} {}   {}", p.difficulty.as_str(), p.meter, p.speed_mod),
                    [x + 100.0, y + 24.0],
                    &plain(28.0, difficulty_color(p.difficulty), Align::Left),
                );
            }
            // Multiplayer panels carry a P tag and chart line on top.
            let (gy, big) = match n {
                1 => (y + 10.0, 200.0),
                2 => (y + 96.0, 150.0),
                _ => (y + 96.0, 120.0),
            };
            frame.text(
                f.heading,
                p.grade.label(),
                [cx, gy],
                &style(big, grade_color(p.grade), Align::Center).shadow(Color::BLACK, [6.0, 6.0]),
            );
            frame.text(
                f.heading,
                &format!("{:.2}%", p.percent * 100.0),
                [cx, gy + big + 10.0],
                &style(72.0, pal().text, Align::Center),
            );
            if p.failed {
                frame.text(
                    f.heading,
                    "FAILED",
                    [x + pw - 24.0, y + 20.0],
                    &style(44.0, pal().judgment_miss, Align::Right),
                );
            }
            let c = &p.counts;
            let rows: [(String, u32, Color); 9] = [
                (
                    "Marvelous".into(),
                    c.marvelous,
                    judgment_color(TapJudgment::Marvelous),
                ),
                (
                    "Perfect".into(),
                    c.perfect,
                    judgment_color(TapJudgment::Perfect),
                ),
                ("Great".into(), c.great, judgment_color(TapJudgment::Great)),
                ("Good".into(), c.good, judgment_color(TapJudgment::Good)),
                ("Boo".into(), c.boo, judgment_color(TapJudgment::Boo)),
                ("Miss".into(), c.miss, judgment_color(TapJudgment::Miss)),
                ("OK".into(), c.held, pal().hold_ok),
                ("NG".into(), c.let_go + c.missed_hold, pal().hold_ng),
                ("Max Combo".into(), p.max_combo, pal().text),
            ];
            let small = n > 2;
            let row_h = if small { 34.0 } else { 38.0 };
            let ty = gy + big + 100.0;
            let px = if small { 26.0 } else { 30.0 };
            for (k, (label, v, col)) in rows.iter().enumerate() {
                let ry = ty + k as f32 * row_h;
                frame.text(f.body, label, [x + 40.0, ry], &plain(px, *col, Align::Left));
                frame.text(
                    f.body,
                    &v.to_string(),
                    [x + pw - 40.0, ry],
                    &plain(px, pal().text, Align::Right),
                );
            }
        }
        let hint = if d.autoplay {
            "AUTOPLAY - scores are not saved".to_string()
        } else {
            "Press Start to continue".to_string()
        };
        frame.text(
            f.body,
            &hint,
            [W * 0.5, H - 70.0],
            &plain(32.0, pal().text_dim, Align::Center),
        );
    }
}
