//! "Saved to your keyboard side": the question whether a result went to the
//! right side of the profile ([`crate::pressed::PressedOn::side`]), and moving
//! it to the other one. Whoever doesn't answer agrees.

use stepcraft_config::bindings::Action;
use stepcraft_config::{PlayStyle, Profile, ScoreOutcome, SpeedTier};
use stepcraft_gameplay::skill::{Estimate, Skill, Verdict};
use stepcraft_gameplay::TimingWindows;
use stepcraft_render::Frame;

use super::{PlayerResult, ResultsScreen, SkillChange};
use crate::app::{Ctx, Input};
use crate::pressed::Ask;
use crate::screens::{question, Next};
use crate::theme::player_color;

/// A song as the skill rating saw it.
#[derive(Debug, Clone, PartialEq)]
pub struct SongPlayed {
    /// The chart's Overall, Fitness and Technical ratings at the song's speed.
    pub level: (f64, f64, f64),
    /// The accuracy that counted (`crate::skill::steady_accuracy`).
    pub accuracy: f64,
    /// The timing it was played with, in real time.
    pub windows: TimingWindows,
}

impl SongPlayed {
    /// What the song did to the skill of `l`'s side in use: `before` it, and
    /// as estimated with it.
    pub fn change(
        self,
        profile: &Profile,
        l: &stepcraft_config::Launcher,
        before: Skill,
        now: &Estimate,
    ) -> SkillChange {
        let (o, f, t) = self.level;
        let played = |level, on| before.song_level(level, on, self.accuracy);
        SkillChange {
            before,
            after: now.skill,
            held: now.verdicts.last() == Some(&Verdict::Held),
            level: o,
            expected: crate::skill::under(before.expected(o), &self.windows),
            windows: self.windows.clone(),
            song: (
                played(before.overall, o),
                played(before.fitness, f),
                played(before.technical, t),
            ),
            history: crate::skill::overall_history(profile, l, l.play_style.is_keyboard(), 15),
            played: self,
        }
    }
}

impl PlayerResult {
    /// Shows the widest speed tier with a record, else the widest with a best.
    pub fn show_outcome(&mut self, tiers: &[(SpeedTier, ScoreOutcome)]) {
        let widest = |f: fn(&ScoreOutcome) -> bool| tiers.iter().rev().find(|(_, o)| f(o));
        let pick = widest(|o| o.new_record).or_else(|| widest(|o| o.new_best));
        if let Some((t, o)) = pick.or(tiers.last()) {
            self.tier = *t;
            self.outcome = Some(o.clone());
        }
    }
}

fn body(ask: &Ask) -> String {
    let on = match ask.kind.as_str() {
        "keyboard" => "You played this song on a keyboard",
        "encoder" => "You played this song through an arcade encoder, which counts as a keyboard",
        _ => "You played this song on a controller, which counts as a keyboard",
    };
    let feet = "The arrows were held down the way feet do";
    match (ask.side, ask.looks) {
        (PlayStyle::Pad, _) => {
            format!("{feet}, so it went to your dance pad side, with its own skill and bests.")
        }
        (PlayStyle::Keyboard, Some(PlayStyle::Pad)) => {
            format!("{on}. But {}.", feet.replacen('T', "t", 1))
        }
        (PlayStyle::Keyboard, _) => {
            format!("{on}. That side has its own skill, bests, speed and levels.")
        }
    }
}

impl ResultsScreen {
    /// The player (0-based) being asked.
    pub(super) fn asking(&self) -> Option<usize> {
        self.data.players.iter().position(|p| p.ask.is_some())
    }

    /// Their buttons, or P1's.
    pub(super) fn ask_input(&mut self, ctx: &mut Ctx, p: usize, i: &Input) -> Next {
        if i.player != 1 && usize::from(i.player) != p + 1 {
            return Next::Stay;
        }
        if i.action == Action::Back {
            return self.answer(ctx, p, false);
        }
        match question::pressed(&mut self.ask_focus, 2, i.action) {
            Some(k) => self.answer(ctx, p, k == 1),
            None => Next::Stay,
        }
    }

    pub(super) fn ask_mouse(&mut self, ctx: &mut Ctx, p: usize) -> Next {
        ctx.pointer.take_right_click();
        match question::clicked(ctx, 2) {
            Some(k) => self.answer(ctx, p, k == 1),
            None => Next::Stay,
        }
    }

    /// `other`: the result belongs to the other side.
    fn answer(&mut self, ctx: &mut Ctx, p: usize, other: bool) -> Next {
        self.ask_focus = 0;
        let r = &mut self.data.players[p];
        let Some(ask) = r.ask.take() else {
            return Next::Stay;
        };
        let side = if other { ask.side.other() } else { ask.side };
        if let Err(e) = ctx.store.answer_sides(|a| a.told(&ask.device, side)) {
            log::warn!("answer about {}: {e}", ask.device);
        }
        if !other {
            return Next::Stay;
        }
        log::info!("{}: moved to the {} side", r.preset, side.key());
        let name = r.preset.clone();
        let of = |ctx: &Ctx| {
            let saved = ctx.store.launchers().get(&name).cloned();
            let l = saved.or_else(|| ctx.session.as_ref()?.presets.get(p).cloned());
            let l = l.unwrap_or_else(stepcraft_config::Launchers::fallback_default);
            let l = l.on(side);
            let e = crate::skill::estimate(ctx.store.profile(), &l, side.is_keyboard());
            (l, e)
        };
        let before = of(ctx).1.skill;
        match ctx.store.refile_play(&mut r.filed, side) {
            Ok(tiers) => r.show_outcome(&tiers),
            Err(e) => {
                log::warn!("{}: couldn't move the result: {e}", r.preset);
                return Next::Stay;
            }
        }
        let (l, now) = of(ctx);
        if r.taught {
            if let Some(run) = ctx.nonstop.as_mut() {
                run.relearn(p, now.skill, side.is_keyboard());
            }
            r.skill = r.skill.take().map(|s| {
                let played = s.played;
                played.change(ctx.store.profile(), &l, before, &now)
            });
        }
        ctx.use_side(p, side);
        if let Err(e) = ctx.store.drop_unplayed_side(&name) {
            log::warn!("{name}: {e}");
        }
        if self.nonstop {
            return Next::Stay;
        }
        // Up Next again, for the side that is in use now.
        Next::Results(Box::new(self.data.clone()))
    }

    pub(super) fn draw_ask(&self, ctx: &Ctx, frame: &mut Frame<'_>, p: usize) {
        let r = &self.data.players[p];
        let Some(ask) = &r.ask else { return };
        let side = side_name(ask.side);
        let title = if self.multi() {
            format!("{}: saved to the {side} side", r.preset)
        } else {
            format!("Saved to your {side} side")
        };
        let other = format!("It was a {}", side_name(ask.side.other()));
        let card = question::Card {
            sides: &[ask.side],
            title: &title,
            text: &body(ask),
            buttons: &["That\u{2019}s right", &other],
            focus: self.ask_focus,
            color: player_color(p + 1),
        };
        question::draw(ctx, frame, &card);
    }
}

fn side_name(side: PlayStyle) -> &'static str {
    match side {
        PlayStyle::Pad => "dance pad",
        PlayStyle::Keyboard => "keyboard",
    }
}
