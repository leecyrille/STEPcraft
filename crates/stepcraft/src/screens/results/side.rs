//! "Saved to your keyboard side": the question after a song played on the
//! other side of the profile than the one picked
//! ([`crate::pressed::PressedOn::side`]): switch to that side, or stay. And
//! moving a result to the other side, for a dance pad the game took for a
//! keyboard. Whoever doesn't answer stays.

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

/// What can be answered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Answer {
    /// It is the right side: nothing changes.
    Right,
    /// Go on with the side the song was played on.
    Switch,
    /// Go on with the side picked before.
    StayOn,
    /// The keyboard or controller is a dance pad.
    WasPad,
}

impl Ask {
    /// The answers, the usual one first.
    fn answers(&self) -> &'static [Answer] {
        match (self.side == self.picked, self.side) {
            (true, _) => &[Answer::Right, Answer::WasPad],
            (false, PlayStyle::Pad) => &[Answer::Switch, Answer::StayOn],
            (false, PlayStyle::Keyboard) => &[Answer::Switch, Answer::StayOn, Answer::WasPad],
        }
    }

    fn label(&self, a: Answer) -> String {
        match a {
            Answer::Right => "That\u{2019}s right".into(),
            Answer::Switch => format!("Switch to {}", side_name(self.side)),
            Answer::StayOn => format!("Stay on {}", side_name(self.picked)),
            Answer::WasPad => "It was a dance pad".into(),
        }
    }
}

fn body(ask: &Ask) -> String {
    let on = match ask.kind.as_str() {
        "pad" => "You played this song on a dance pad",
        "keyboard" => "You played this song on a keyboard",
        "encoder" => "You played this song through an arcade encoder, which counts as a keyboard",
        _ => "You played this song on a controller, which counts as a keyboard",
    };
    if ask.side == ask.picked {
        return format!("{on}.");
    }
    let (side, picked) = (side_name(ask.side), side_name(ask.picked));
    format!(
        "{on}, but you picked the {picked} side. \
         Switch to use your {side} speed and levels for the next songs."
    )
}

impl ResultsScreen {
    /// The player (0-based) being asked.
    pub(crate) fn asking(&self) -> Option<usize> {
        self.data.players.iter().position(|p| p.ask.is_some())
    }

    /// Their buttons, or P1's.
    pub(super) fn ask_input(&mut self, ctx: &mut Ctx, p: usize, i: &Input) -> Next {
        if i.player != 1 && usize::from(i.player) != p + 1 {
            return Next::Stay;
        }
        let Some(ask) = &self.data.players[p].ask else {
            return Next::Stay;
        };
        let all = ask.answers();
        if i.action == Action::Back {
            let keep = [Answer::Right, Answer::StayOn];
            let a = all.iter().find(|a| keep.contains(a));
            return a.map_or(Next::Stay, |a| self.answer(ctx, p, *a));
        }
        match question::pressed(&mut self.ask_focus, all.len(), i.action) {
            Some(k) => self.answer(ctx, p, all[k]),
            None => Next::Stay,
        }
    }

    pub(super) fn ask_mouse(&mut self, ctx: &mut Ctx, p: usize) -> Next {
        ctx.pointer.take_right_click();
        let Some(ask) = &self.data.players[p].ask else {
            return Next::Stay;
        };
        let all = ask.answers();
        match question::clicked(ctx, all.len()) {
            Some(k) => self.answer(ctx, p, all[k]),
            None => Next::Stay,
        }
    }

    fn answer(&mut self, ctx: &mut Ctx, p: usize, a: Answer) -> Next {
        self.ask_focus = 0;
        let Some(ask) = self.data.players[p].ask.take() else {
            return Next::Stay;
        };
        if ask.kind != "pad" {
            let side = if a == Answer::WasPad {
                PlayStyle::Pad
            } else {
                PlayStyle::Keyboard
            };
            if let Err(e) = ctx.store.answer_sides(|all| all.told(&ask.device, side)) {
                log::warn!("answer about {}: {e}", ask.device);
            }
        }
        match a {
            Answer::Right => return Next::Stay,
            Answer::StayOn => {
                if let Some(s) = ctx.stays.get_mut(p) {
                    *s = true;
                }
                return Next::Stay;
            }
            Answer::Switch => ctx.use_side(p, ask.side),
            Answer::WasPad => {
                if !self.move_result(ctx, p, PlayStyle::Pad) {
                    return Next::Stay;
                }
            }
        }
        if self.nonstop {
            return Next::Stay;
        }
        // Up Next again, for the side that is in use now.
        Next::Results(Box::new(self.data.clone()))
    }

    /// Moves player `p`'s result to `side`, and them with it.
    fn move_result(&mut self, ctx: &mut Ctx, p: usize, side: PlayStyle) -> bool {
        let r = &mut self.data.players[p];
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
                return false;
            }
        }
        if let Some(id) = r.online.as_deref().filter(|_| side.is_keyboard()) {
            ctx.online.played_on_keyboard(id);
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
        true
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
        let labels: Vec<String> = ask.answers().iter().map(|a| ask.label(*a)).collect();
        let buttons: Vec<&str> = labels.iter().map(String::as_str).collect();
        let card = question::Card {
            sides: &[ask.side],
            title: &title,
            text: &body(ask),
            buttons: &buttons,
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
