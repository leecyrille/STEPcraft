//! Practice a section of a song: a few measures of the chart on a loop, at
//! any speed, with an optional clap on every arrow (docs/SPEC.md "Practice a
//! section"). Opened from the wheel's Start menu or the pause card.
//!
//! It is a song like any other whose chart is cut down to the section. While
//! it is paused the section is picked on a screen of its own ([`setup`]);
//! Start plays it round and round. Nothing about it is saved.

mod setup;

use std::sync::Arc;

use stepcraft_audio::Sound;
use stepcraft_chart::{Note, TimingData};
use stepcraft_config::bindings::Action;
use stepcraft_config::FailSetting;
use stepcraft_gameplay::{FailMode, GameplayConfig, PlayerSession, Screen as FlowScreen};
use stepcraft_render::{Align, Frame};

use super::{versus, windows_from, GameplayScreen, PlayRequest, Player, State};
use crate::app::Ctx;
use crate::autoplay::{self, AutoPlayer};
use crate::busiest;
use crate::notes;
use crate::theme::pal;
use crate::ui;

/// Music before the section's first beat (real seconds, at least): time to get in
/// position, and to see the first arrows come.
const LEAD_IN: f64 = 2.0;
/// After the last step before it goes round again (real seconds, at least): more than
/// the widest timing window, so that step is always judged.
const TAIL: f64 = 0.4;
/// The section it opens with is about this long (song seconds).
const USUAL: f64 = 15.0;
/// Beats in a measure (charts carry no time signature).
const MEASURE: f64 = 4.0;
/// Measures a section can have, besides the whole song.
const LENGTHS: [i32; 12] = [1, 2, 3, 4, 6, 8, 12, 16, 24, 32, 48, 64];
/// Loudness of the clap.
const CLAP_VOLUME: f32 = 0.7;
/// An arrow held in the setup repeats after the first and then every second,
/// ever quicker down to the third.
const REPEAT: (f64, f64, f64) = (0.4, 0.12, 0.03);
const QUICKER: f64 = 0.92;
/// Bars of the map of how busy the song is.
const BARS: usize = 224;
/// A bar counts the steps up to this far around it (seconds), the nearest
/// the most.
const AROUND: f64 = 1.0;

/// What to practice.
#[derive(Debug, Clone, PartialEq)]
pub struct PracticeRequest {
    pub play: PlayRequest,
    /// Opens on the part leading up to this song time, else on the busiest.
    pub upto: Option<f64>,
    /// Song speed to start with.
    pub speed: f64,
}

/// Measures of the song: from `start`, `len` of them, within `0..total`
/// counted from the measure the steps begin in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Section {
    start: i32,
    len: i32,
    total: i32,
}

impl Section {
    /// `dir` measures later or earlier.
    fn shift(&mut self, dir: i32) {
        self.start = (self.start + dir).clamp(0, self.total - self.len);
    }

    /// The next longer or shorter length. The start stays, unless the
    /// section would run past the song's end.
    fn resize(&mut self, dir: i32) {
        let lengths = Self::lengths(self.total);
        // The mouse makes any length, so it may be between two of them.
        let next = if dir > 0 {
            lengths.iter().find(|l| **l > self.len)
        } else {
            lengths.iter().rev().find(|l| **l < self.len)
        };
        self.len = next.copied().unwrap_or(self.len);
        self.shift(0);
    }

    /// The lengths to choose from; the last is the whole song.
    fn lengths(total: i32) -> Vec<i32> {
        let shorter = LENGTHS.into_iter().filter(|l| *l < total);
        shorter.chain([total]).collect()
    }
}

/// How one player's passes went, since the section or speed last changed.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
struct Passes {
    /// Percent (0-100) of the last one and of the best.
    last: Option<f64>,
    best: Option<f64>,
    /// The last one beat the ones before it.
    new_best: bool,
}

impl Passes {
    fn add(&mut self, percent: f64) {
        self.new_best = self.best.is_some_and(|b| percent > b);
        self.best = Some(self.best.map_or(percent, |b| b.max(percent)));
        self.last = Some(percent);
    }
}

pub(super) struct Practice {
    section: Section,
    /// Song measure `section` counts from.
    first: i32,
    /// The song's timing (player 1's).
    timing: TimingData,
    /// Each player's steps, the whole song's.
    steps: Vec<Vec<Note>>,
    /// How busy the song is, start to end (0-1).
    map: Vec<f32>,
    /// Clap on every arrow, and the sound.
    clap: bool,
    clap_sound: Arc<Sound>,
    passes: Vec<Passes>,
    /// Passes finished.
    count: u32,
    /// The section and speed `passes` are of.
    played: Option<(Section, f64)>,
    /// Song time a pass begins (its lead-in) and ends at.
    lead: f64,
    end: f64,
    /// An arrow held in the setup, when it next counts as pressed and how
    /// long after that again.
    held: Option<(usize, Action, f64, f64)>,
    /// What the mouse holds on the time bar.
    grab: Option<setup::Grab>,
}

impl Practice {
    pub fn new(ctx: &Ctx, players: &[Player], columns: u8, upto: Option<f64>) -> Option<Self> {
        let timing = players.first()?.timing.clone();
        let mut times: Vec<f64> = players
            .iter()
            .flat_map(|p| busiest::step_times(&p.chart.notes, &p.timing, columns))
            .collect();
        times.sort_by(f64::total_cmp);
        let (&from, &to) = (times.first()?, times.last()?);
        // The measure a step is in; one a hair early is on the beat.
        let measure = |t: f64| ((timing.beat_at_time(t) + 0.01) / MEASURE).floor() as i32;
        let first = measure(from);
        let total = (measure(to) - first + 1).max(1);
        let at = |m: i32| timing.time_at_beat(f64::from(first + m) * MEASURE);
        let section = match upto {
            // Up to and with the measure it was left in.
            Some(t) => {
                let last = (measure(t) - first).clamp(0, total - 1);
                let len = usual_length(total, |len| at(last + 1) - at(last + 1 - len));
                (last + 1 - len, len)
            }
            None => {
                let (t, _) = busiest::busiest(&times, USUAL)?;
                let start = measure(t) - first;
                (
                    start,
                    usual_length(total, |len| at(start + len) - at(start)),
                )
            }
        };
        let mut section = Section {
            start: section.0,
            len: section.1,
            total,
        };
        section.shift(0);
        let map = map(&times, at(0), at(total));
        let (lead, end) = (at(section.start), at(section.start + section.len));
        Some(Practice {
            section,
            first,
            timing,
            steps: players.iter().map(|p| p.chart.notes.clone()).collect(),
            map,
            clap: ctx.practice_clap,
            clap_sound: Arc::new(stepcraft_audio::clap(ctx.audio.sample_rate())),
            passes: vec![Passes::default(); players.len()],
            count: 0,
            played: None,
            lead,
            end,
            held: None,
            grab: None,
        })
    }

    /// Song time of the section's start and end.
    fn span(&self) -> (f64, f64) {
        let s = &self.section;
        (self.at(s.start), self.at(s.start + s.len))
    }

    fn at(&self, measure: i32) -> f64 {
        let beat = f64::from(self.first + measure) * MEASURE;
        self.timing.time_at_beat(beat)
    }

    /// Where a pass begins and ends (song time) at song speed `rate`, its
    /// last step ending at `last`. Both on a beat, so the music goes round
    /// without missing one.
    fn pass(&self, last: f64, rate: f64) -> (f64, f64) {
        let (from, to) = self.span();
        let (from, to) = (from - LEAD_IN * rate, to.max(last + TAIL * rate));
        let beat = |t: f64| self.timing.beat_at_time(t);
        let lead = self.timing.time_at_beat((beat(from) + 0.01).floor());
        let end = self.timing.time_at_beat((beat(to) - 0.01).ceil());
        // Not where a beat takes very long (a stop, a crawl).
        let near = |t: f64, plain: f64| (t - plain).abs() <= 1.5 * rate;
        (
            if near(lead, from) { lead } else { from },
            if near(end, to) {
                end.max(to - 0.01)
            } else {
                to
            },
        )
    }

    /// Player `p`'s steps in the section.
    fn cut(&self, p: usize, timing: &TimingData) -> Vec<Note> {
        let (from, to) = self.span();
        let inside = |n: &&Note| {
            let t = timing.time_at_row(n.row) + 0.001;
            t >= from && t < to
        };
        self.steps[p].iter().filter(inside).copied().collect()
    }

    /// Where the section starts, song time.
    pub fn from(&self) -> f64 {
        self.span().0
    }

    /// Left or Right on the section's rows.
    pub fn shift(&mut self, dir: i32) {
        self.section.shift(dir);
    }

    pub fn resize(&mut self, dir: i32) {
        self.section.resize(dir);
    }

    pub fn flip_clap(&mut self) {
        self.clap = !self.clap;
    }

    pub fn claps(&self) -> bool {
        self.clap
    }

    /// The section row's value, and whether it can go earlier and later.
    pub fn section_label(&self) -> (String, [bool; 2]) {
        let ((from, to), s) = (self.span(), &self.section);
        let text = format!("{} \u{2013} {}", busiest::clock(from), busiest::clock(to));
        (text, [s.start > 0, s.start + s.len < s.total])
    }

    /// The length row's: measures, then real seconds at `rate`.
    pub fn length_label(&self, rate: f64) -> (String, String, [bool; 2]) {
        let ((from, to), s) = (self.span(), &self.section);
        let text = match s.len {
            n if n == s.total => "WHOLE SONG".to_string(),
            1 => "1 MEASURE".to_string(),
            n => format!("{n} MEASURES"),
        };
        let secs = format!("{:.0} s", (to - from) / rate);
        (text, secs, [s.len > 1, s.len < s.total])
    }
}

/// The length nearest [`USUAL`] seconds, with `seconds` giving a length's.
fn usual_length(total: i32, seconds: impl Fn(i32) -> f64) -> i32 {
    let off = |len: &i32| (seconds(*len) - USUAL).abs();
    Section::lengths(total)
        .into_iter()
        .min_by(|a, b| off(a).total_cmp(&off(b)))
        .unwrap_or(total)
}

/// How busy it is around each of [`BARS`] moments from `from` to `to`, with
/// steps at `times`; the busiest is 1.
fn map(times: &[f64], from: f64, to: f64) -> Vec<f32> {
    let each = (to - from).max(0.001) / BARS as f64;
    let around = AROUND.max(each);
    let mut bars = vec![0.0f64; BARS];
    for (k, bar) in bars.iter_mut().enumerate() {
        let mid = from + (k as f64 + 0.5) * each;
        let near = |t: &f64| (1.0 - (t - mid).abs() / around).max(0.0);
        *bar = times.iter().map(near).sum();
    }
    let top = bars.iter().copied().fold(0.001, f64::max);
    bars.iter().map(|b| (b / top) as f32).collect()
}

impl GameplayScreen {
    /// Makes this song a practice of one: called once, before it loads.
    /// `None`: there are no steps to practice.
    pub(super) fn into_practice(mut self, ctx: &Ctx, upto: Option<f64>) -> Option<Self> {
        let practice = Practice::new(ctx, &self.players, self.columns, upto)?;
        // Nothing of it is saved, not even in the play log.
        self.recorded = true;
        self.can_practice = false;
        for pl in &mut self.players {
            // Life never ends a pass, drops the level or slows the song.
            pl.preset.fail = FailSetting::Off;
            pl.drop = None;
            // Skill and the result expected of it are about whole songs.
            pl.skill_before = None;
            pl.best = None;
            pl.pace_target = None;
        }
        self.start = practice.from() - LEAD_IN * self.music_rate;
        self.song_time = self.start;
        self.practice = Some(practice);
        Some(self)
    }

    /// The song is loaded: the card comes up first.
    pub(super) fn open_practice(&mut self, ctx: &Ctx) {
        ctx.audio.pause();
        self.pick_from_now();
        self.state = State::Paused;
    }

    /// Every player starts over on the section's steps.
    fn reset_players(&mut self, ctx: &Ctx) {
        let Some(practice) = &self.practice else {
            return;
        };
        let rate = self.music_rate;
        let config = GameplayConfig {
            windows: windows_from(&ctx.store.settings().gameplay).scaled(rate),
            fail: FailMode::Never,
            ..GameplayConfig::default()
        };
        let columns = self.columns;
        let mut last = practice.span().0;
        for (p, pl) in self.players.iter_mut().enumerate() {
            let steps = practice.cut(p, &pl.timing);
            let mut session = PlayerSession::new(&steps, &pl.timing, columns, &config);
            // Feet stay where they are.
            for c in 0..columns {
                session.judge.set_held(c, pl.session.judge.is_held(c));
            }
            pl.session = session;
            pl.notes = notes::prepare(&steps, &pl.timing, columns);
            pl.auto = pl.auto.is_some().then(|| {
                let slop = autoplay::slop_from_env();
                AutoPlayer::new(autoplay::script_sloppy(&steps, &pl.timing, columns, slop))
            });
            pl.chart.notes = steps;
            pl.best = practice.passes[p].best;
            pl.pace_target = pl.best;
            pl.judgment = None;
            pl.uncounted = None;
            pl.hold = None;
            pl.life_trace.clear();
            pl.offsets_ms.clear();
            pl.events.clear();
            pl.runs.clear();
            pl.running = false;
            pl.last_combo = 0;
            pl.milestone = None;
            pl.broke = None;
            pl.full_combo_fx = None;
            pl.speed_note = None;
            last = pl.notes.iter().map(|n| n.end_time).fold(last, f64::max);
        }
        if let Some(practice) = &mut self.practice {
            (practice.lead, practice.end) = practice.pass(last, rate);
            self.last_time = practice.end;
        }
    }

    /// Start on the card: the section as picked, from its lead-in.
    pub(super) fn begin_practice(&mut self, ctx: &mut Ctx) {
        // Nothing played, so a new speed is as if it had been picked before.
        self.reset_players(ctx);
        if let Some((r, _)) = self.tempo.picked.take() {
            if r != self.music_rate {
                self.change_speed(ctx, r, false);
            }
        }
        let rate = self.music_rate;
        let Some(practice) = &mut self.practice else {
            return;
        };
        practice.held = None;
        practice.grab = None;
        ctx.practice_clap = practice.clap;
        let now = Some((practice.section, rate));
        if practice.played != now {
            practice.played = now;
            practice.count = 0;
            practice.passes.fill(Passes::default());
            let (from, to) = practice.span();
            log::info!(
                "practice: {from:.1}-{to:.1} s at {}",
                crate::speed::label(rate)
            );
        }
        self.start_pass(ctx, 0.0);
        self.set_claps(ctx);
    }

    /// To the lead-in, `into` song seconds into it.
    fn start_pass(&mut self, ctx: &Ctx, into: f64) {
        self.reset_players(ctx);
        let Some(practice) = &self.practice else {
            return;
        };
        let rate = self.music_rate;
        let from = practice.lead + into;
        // The clock adds the global offset (real seconds).
        ctx.audio.seek(from - ctx.audio.global_offset() * rate);
        self.song_time = ctx.audio.song_time();
        self.beat_index = None;
    }

    /// A clap on each of the section's steps, on the music's own beat (so
    /// without the audio offset, which is about the player's equipment).
    fn set_claps(&self, ctx: &Ctx) {
        let Some(practice) = self.practice.as_ref().filter(|p| p.clap) else {
            ctx.audio.clear_claps();
            return;
        };
        let mut times: Vec<f64> = self
            .players
            .iter()
            .flat_map(|p| busiest::step_times(&p.chart.notes, &p.timing, self.columns))
            .collect();
        times.sort_by(f64::total_cmp);
        // Two players' steps at one moment are one clap.
        times.dedup_by(|b, a| *b - *a < 0.002);
        ctx.audio
            .set_claps(&practice.clap_sound, &times, CLAP_VOLUME);
    }

    /// Every frame while it plays: at the section's end it goes round again.
    pub(super) fn update_practice(&mut self, ctx: &Ctx) {
        let playing = matches!(self.state, State::Playing);
        let Some(practice) = self.practice.as_mut().filter(|_| playing) else {
            return;
        };
        let over = self.song_time - practice.end;
        if over < 0.0 {
            return;
        }
        practice.count += 1;
        for (passes, pl) in practice.passes.iter_mut().zip(&self.players) {
            if pl.session.judge.totals().steps > 0 {
                passes.add(pl.session.score.percent() * 100.0);
            }
        }
        // What was heard past the end, and what is on its way to the speakers
        // already, comes off the lead-in: the beat goes on.
        let sent = ctx.audio.output_latency() * self.music_rate;
        self.start_pass(ctx, (over + sent).min(LEAD_IN * 0.5));
    }

    /// An arrow held on the card repeats. `None`: it was let go.
    pub(super) fn hold_arrow(&mut self, p: usize, a: Action, now: Option<f64>) {
        let Some(practice) = &mut self.practice else {
            return;
        };
        match now {
            Some(now) => practice.held = Some((p, a, now + REPEAT.0, REPEAT.1)),
            None if practice.held.is_some_and(|(q, b, ..)| (q, b) == (p, a)) => {
                practice.held = None;
            }
            None => {}
        }
    }

    pub(super) fn repeat_arrow(&mut self, now: f64) {
        if self.flow_screen() != FlowScreen::Paused {
            return;
        }
        let Some((p, a, at, gap)) = self.practice.as_ref().and_then(|x| x.held) else {
            return;
        };
        if now >= at {
            self.pause_arrow(p, a, now);
            if let Some(practice) = &mut self.practice {
                practice.held = Some((p, a, now + gap, (gap * QUICKER).max(REPEAT.2)));
            }
        }
    }

    /// The section's steps and music loop in the setup.
    pub(super) fn update_section_preview(&mut self, ctx: &Ctx) {
        let on = self.flow_screen() == FlowScreen::Paused && !self.tempo.waiting();
        let Some(practice) = self.practice.as_ref().filter(|_| on) else {
            self.busiest.hide(ctx);
            return;
        };
        let rate = self.speed_pick();
        let shown = busiest::Shown {
            lanes: (0..self.players.len())
                .map(|p| self.preview_lane(ctx, p))
                .collect(),
            columns: self.columns,
            rate,
            music: None,
            part: Some(practice.span()),
        };
        let players = &self.players;
        self.busiest.show(ctx, shown, |l| {
            let timing = &players[l.player - 1].timing;
            Some((practice.cut(l.player - 1, timing), timing.clone()))
        });
        self.busiest.update(ctx);
        // The whole song is decoded already, at this speed or soon at the
        // one picked.
        let sound = if rate == self.music_rate {
            self.song.as_ref()
        } else {
            self.tempo.sound_at(rate)
        };
        if let Some(sound) = sound {
            self.busiest.play_along(ctx, sound);
        }
    }

    // ---- drawing ---------------------------------------------------------

    /// Between passes: how the last one went, where the judgment and combo
    /// go. False once the section's first beat is there.
    pub(super) fn draw_practice_message(
        &self,
        ctx: &Ctx,
        frame: &mut Frame<'_>,
        fi: usize,
    ) -> bool {
        let Some(practice) = &self.practice else {
            return false;
        };
        let left = (practice.from() - self.song_time) / self.music_rate;
        if left <= 0.0 {
            return false;
        }
        if !matches!(self.state, State::Playing) {
            return true;
        }
        let passes = practice.passes[fi];
        let (top, big, below) = match (passes.last, passes.best) {
            (Some(last), Some(best)) => (
                format!("PASS {}", practice.count),
                format!("{last:.2}%"),
                if passes.new_best {
                    "NEW BEST".to_string()
                } else if practice.count < 2 {
                    String::new()
                } else {
                    format!("BEST {best:.2}%")
                },
            ),
            _ => ("GET READY".to_string(), String::new(), String::new()),
        };
        let (f, hud) = (&ctx.fonts, &self.hud);
        let room = (hud.lane * f32::from(hud.columns)).min(560.0) - 16.0;
        let k = if hud.big { 1.0 } else { 0.75 };
        // Gone smoothly by the first beat.
        let a = (left / 0.3).clamp(0.0, 1.0) as f32;
        let gold = if passes.new_best {
            super::GOLD
        } else {
            pal().text
        };
        for (text, y, px, color) in [
            (&top, 446.0, 40.0, pal().text),
            (&big, 530.0, 104.0, gold),
            (&below, 612.0, 34.0, gold),
        ] {
            if text.is_empty() {
                continue;
            }
            let (y, px) = (530.0 + (y - 530.0) * k, px * k);
            let px = versus::shrink(frame, f.heavy, text, px, room);
            let edge = (px * 0.09).clamp(3.0, 8.0);
            let at = hud.centers[fi];
            let color = color.with_alpha(a);
            ui::outlined(
                frame,
                f.heavy,
                text,
                at,
                y,
                px,
                1.0,
                color,
                edge,
                None,
                Align::Center,
            );
        }
        true
    }

    /// "PRACTICE · PASS 3" in the progress bar, left end.
    pub(super) fn draw_practice_tag(&self, ctx: &Ctx, frame: &mut Frame<'_>, cy: f32) {
        let Some(practice) = &self.practice else {
            return;
        };
        let text = format!("PRACTICE \u{b7} PASS {}", practice.count + 1);
        ui::outlined(
            frame,
            ctx.fonts.heavy,
            &text,
            16.0,
            cy,
            18.0,
            2.0,
            pal().text,
            2.0,
            None,
            Align::Left,
        );
    }

    /// How far through the pass it is (0-1), lead-in and all, and the real
    /// seconds left.
    pub(super) fn pass_progress(&self) -> Option<(f32, f64)> {
        let practice = self.practice.as_ref()?;
        let start = practice.lead;
        let p = (self.song_time - start) / (practice.end - start).max(0.001);
        let left = (practice.end - self.song_time.max(start)).max(0.0);
        Some((p.clamp(0.0, 1.0) as f32, left / self.music_rate))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_section_stays_in_the_song() {
        let mut s = Section {
            start: 5,
            len: 8,
            total: 20,
        };
        for _ in 0..30 {
            s.shift(1);
        }
        assert_eq!(s.start, 12);
        // Longer: it moves back rather than run over the end.
        s.resize(1);
        assert_eq!((s.start, s.len), (8, 12));
        s.resize(1);
        assert_eq!((s.start, s.len), (4, 16));
        s.resize(1);
        assert_eq!((s.start, s.len), (0, 20));
        s.resize(1);
        assert_eq!((s.start, s.len), (0, 20));
        // And down again, the same steps.
        s.resize(-1);
        assert_eq!((s.start, s.len), (0, 16));
        for _ in 0..30 {
            s.resize(-1);
            s.shift(-1);
        }
        assert_eq!((s.start, s.len), (0, 1));
    }

    #[test]
    fn a_very_short_song_is_one_section() {
        let mut s = Section {
            start: 0,
            len: 1,
            total: 1,
        };
        s.resize(1);
        s.shift(1);
        s.shift(-1);
        assert_eq!((s.start, s.len), (0, 1));
    }

    #[test]
    fn opens_about_fifteen_seconds_long() {
        // 150 BPM: 1.6 s a measure. 8 of them are 12.8 s, 12 are 19.2 s.
        assert_eq!(usual_length(100, |n| f64::from(n) * 1.6), 8);
        // 75 BPM: 3.2 s.
        assert_eq!(usual_length(100, |n| f64::from(n) * 3.2), 4);
        assert_eq!(usual_length(3, |n| f64::from(n) * 1.6), 3);
    }

    #[test]
    fn passes_keep_the_best() {
        let mut p = Passes::default();
        p.add(80.0);
        // The first one has nothing to beat.
        assert_eq!(
            (p.last, p.best, p.new_best),
            (Some(80.0), Some(80.0), false)
        );
        p.add(90.0);
        assert!(p.new_best);
        p.add(85.0);
        assert_eq!(
            (p.last, p.best, p.new_best),
            (Some(85.0), Some(90.0), false)
        );
    }

    #[test]
    fn any_length_goes_to_the_next_one() {
        let mut s = Section {
            start: 0,
            len: 5,
            total: 20,
        };
        s.resize(1);
        assert_eq!(s.len, 6);
        s.len = 5;
        s.resize(-1);
        assert_eq!(s.len, 4);
    }

    #[test]
    fn the_map_shows_the_busy_part() {
        // A step a second, and 8 a second from 50 to 60 s.
        let mut t: Vec<f64> = (0..100).map(f64::from).collect();
        t.extend((0..80).map(|i| 50.0 + f64::from(i) / 8.0));
        let m = map(&t, 0.0, 100.0);
        assert_eq!(m.len(), BARS);
        let at = |secs: usize| m[secs * BARS / 100];
        assert!(at(55) > 0.95);
        assert!((0.05..0.3).contains(&at(20)), "{}", at(20));
        assert!(map(&[], 0.0, 100.0).iter().all(|b| *b == 0.0));
    }
}
