//! Changing the song's speed while it plays (Lee, Dec 25): the "Slow down"
//! fail option and the pause card's Song speed row (docs/SPEC.md "Song
//! speed"). The slower version of the song is stretched on the decoder
//! thread ahead of time, then the audio crosses over to it on the spot.

use std::path::PathBuf;
use std::sync::Arc;

use stepcraft_audio::{LoadHandle, Sound};
use stepcraft_config::FailSetting;

use super::{
    pace_target, saved_best, speed_mod, windows_from, ChartStyle, FailNote, GameplayScreen,
    SpeedNote, State, DROP_LIFE,
};
use crate::app::Ctx;
use crate::playlog::RateChange;
use crate::{library::SongMeta, speed};

/// The arrows spread out (or close up) to their new spacing over this long
/// (real seconds), so they don't jump.
const EASE: f64 = 0.6;
/// A speed picked on the pause card is made once it stays put this long.
const SETTLE: f64 = 0.35;

/// The song at a speed it isn't playing at yet.
struct Version {
    rate: f64,
    load: Option<LoadHandle>,
    sound: Option<Arc<Sound>>,
    failed: bool,
}

/// The song's speed changes.
pub(super) struct Tempo {
    /// The speed it started at.
    pub start: f64,
    /// Changes after steps were judged. Any at all, and the song counts at
    /// its average speed; the skill's moments each at the speed they were
    /// played at.
    pub changes: Vec<RateChange>,
    /// The version to change to next, made ahead of time.
    next: Option<Version>,
    /// "Slow down" is waiting for this speed's version.
    slow_to: Option<f64>,
    /// The speed picked on the pause card and when.
    pub picked: Option<(f64, f64)>,
    /// Start was pressed on the pause card before the version was ready.
    resume: bool,
    /// The speed the arrows are spaced for, easing to the song's.
    scroll: f64,
}

impl Tempo {
    pub fn new(rate: f64) -> Self {
        Tempo {
            start: rate,
            changes: Vec::new(),
            next: None,
            slow_to: None,
            picked: None,
            resume: false,
            scroll: rate,
        }
    }

    /// The speed changed after steps were judged.
    pub fn changed(&self) -> bool {
        !self.changes.is_empty()
    }

    /// The average speed over steps at these song times; the speed it
    /// started at when there are none.
    pub fn average(&self, steps: impl Iterator<Item = f64>) -> f64 {
        if !self.changed() {
            return self.start;
        }
        let at = |t: f64| {
            let c = self.changes.iter().rev().find(|c| c.t <= t);
            c.map_or(self.start, |c| c.rate)
        };
        let (sum, n) = steps.fold((0.0, 0u32), |(s, n), t| (s + at(t), n + 1));
        if n == 0 {
            return self.start;
        }
        speed::tidy(sum / f64::from(n))
    }

    /// Start was pressed; the song resumes when its new speed is ready.
    pub fn waiting(&self) -> bool {
        self.resume
    }

    /// The song at `rate`, once it is made.
    pub fn sound_at(&self, rate: f64) -> Option<&Arc<Sound>> {
        self.ready(rate)?.sound.as_ref()
    }

    /// The version at `rate`, if it is ready.
    fn ready(&self, rate: f64) -> Option<&Version> {
        self.next
            .as_ref()
            .filter(|v| v.rate == rate && (v.sound.is_some() || v.failed))
    }

    /// Starts making the version at `rate` unless it is there or under way.
    fn prepare(&mut self, ctx: &Ctx, meta: &SongMeta, rate: f64) {
        if self.next.as_ref().is_some_and(|v| v.rate == rate) {
            return;
        }
        let music: Option<PathBuf> = super::playable_music(meta).ok();
        self.next = Some(Version {
            rate,
            failed: music.is_none(),
            load: music.map(|m| ctx.audio.load_song_at_rate(m, rate)),
            sound: None,
        });
    }

    fn poll(&mut self) {
        let Some(v) = &mut self.next else { return };
        let Some(res) = v.load.as_mut().and_then(|h| h.try_take()) else {
            return;
        };
        v.load = None;
        match res {
            Ok(s) => v.sound = Some(s),
            Err(e) => {
                log::warn!("song speed {}: {e}", speed::label(v.rate));
                v.failed = true;
            }
        }
    }
}

impl GameplayScreen {
    /// Every frame once the song is loaded: makes the version that will be
    /// needed next, and changes to it when it is time.
    pub(super) fn update_tempo(&mut self, ctx: &mut Ctx) {
        self.tempo.poll();
        let paused = matches!(self.state, State::Paused);
        let picked = self.tempo.picked.filter(|(r, _)| *r != self.music_rate);
        let slow_down = self
            .players
            .iter()
            .any(|p| p.preset.fail == FailSetting::SlowDown && !p.session.is_stopped());
        let want = match (picked, self.tempo.slow_to) {
            (Some((r, at)), _) if paused => {
                (self.tempo.resume || ctx.now - at >= SETTLE).then_some(r)
            }
            (_, Some(r)) => Some(r),
            _ if slow_down => speed::slower(self.music_rate),
            _ => {
                // Not needed any more: free it.
                self.tempo.next = None;
                None
            }
        };
        if let Some(r) = want {
            self.tempo.prepare(ctx, &self.meta, r);
        }
        if paused {
            if self.tempo.resume && !ctx.unfocused && self.speed_ready(ctx) {
                self.resume(ctx);
            }
            return;
        }
        // Not on the way back to a pause: the steps go by at the speed they
        // were played at.
        if let Some(r) = self.tempo.slow_to.filter(|_| self.rewind.is_none()) {
            if self.tempo.ready(r).is_some() {
                self.tempo.slow_to = None;
                self.change_speed(ctx, r, true);
            }
        }
        self.ease_scroll(ctx.dt);
    }

    /// The song can resume: no other speed was picked on the pause card, or
    /// its version is ready. Otherwise it resumes by itself once it is.
    pub(super) fn speed_ready(&mut self, ctx: &Ctx) -> bool {
        let Some((r, _)) = self.tempo.picked.filter(|(r, _)| *r != self.music_rate) else {
            return true;
        };
        if self.tempo.ready(r).is_some() {
            return true;
        }
        self.tempo.prepare(ctx, &self.meta, r);
        self.tempo.resume = true;
        false
    }

    /// The pause card's picks take effect and the song goes on, from a few
    /// seconds back. Paused again on the way, it is still that first pause
    /// it goes back to.
    pub(super) fn resume(&mut self, ctx: &mut Ctx) {
        self.tempo.resume = false;
        self.busiest.hide(ctx);
        if self.practice.is_some() {
            self.begin_practice(ctx);
        } else {
            self.resume_song(ctx);
        }
        self.pick_from_now();
        ctx.audio.resume();
        self.state = State::Playing;
        self.idle_pause = false;
        self.idle.reset();
    }

    fn resume_song(&mut self, ctx: &mut Ctx) {
        let at = self.reached();
        self.song_time = at;
        self.change_levels(ctx);
        self.change_fails(ctx);
        self.change_fast_slow(ctx);
        if let Some((r, _)) = self.tempo.picked.take() {
            if r != self.music_rate {
                self.tempo.slow_to = None;
                self.change_speed(ctx, r, false);
                // The rest of the session plays at the speed picked here.
                ctx.song_speed = self.music_rate;
            }
        }
        self.rewind_to_resume(ctx, at);
    }

    /// Plays on at `rate` from here. `slowed`: by the "Slow down" option.
    pub(super) fn change_speed(&mut self, ctx: &Ctx, rate: f64, slowed: bool) {
        let Some(sound) = self
            .tempo
            .next
            .take_if(|v| v.rate == rate)
            .and_then(|v| v.sound)
        else {
            return;
        };
        let (t, old) = (self.song_time, self.music_rate);
        log::info!(
            "song speed {} to {} at {t:.1} s{}",
            speed::label(old),
            speed::label(rate),
            if slowed { " (slow down)" } else { "" }
        );
        ctx.audio.switch_rate(Arc::clone(&sound), rate);
        self.song = Some(sound);
        self.song_time = ctx.audio.song_time();
        self.music_rate = rate;
        // Wall-clock seconds, as the timing windows.
        self.visual_offset *= rate / old;
        let windows = windows_from(&ctx.store.settings().gameplay).scaled(rate);
        // Before the first step it is as if the speed had been picked on the
        // Modifiers screen.
        let fresh = !slowed && self.players.iter().all(|p| p.untouched());
        if fresh {
            self.tempo.start = rate;
        } else {
            self.tempo.changes.push(RateChange {
                t: (t * 1000.0).round() / 1000.0,
                rate,
            });
        }
        let style = ChartStyle::for_mode(self.mode);
        for p in 0..self.players.len() {
            let steps = self.originals.hashes(self.picked_chart(p)).steps;
            let pl = &mut self.players[p];
            pl.session.judge.set_windows(windows.clone());
            let other = !fresh || !speed::is_normal(rate);
            // A mix of two charts still has no result to be held against.
            if pl.changes.is_empty() {
                let picked = (pl.picked.0, steps);
                pl.best = saved_best(ctx, &pl.preset, &self.meta, style, picked, other);
                pl.pace_target = pace_target(
                    pl.best,
                    pl.skill_before.as_ref(),
                    pl.rating,
                    rate,
                    &pl.windows,
                );
            }
            if !fresh {
                pl.speed_note = Some(SpeedNote {
                    to: rate,
                    slowed,
                    at: t,
                });
            }
        }
    }

    /// "Slow down" (docs/SPEC.md "When you fail"): an empty life bar refills
    /// to half and the song slows by 20% for everyone, until it is at half
    /// speed; after that an empty bar is a fail and the song plays on.
    pub(super) fn handle_slow_downs(&mut self) {
        let slower = speed::slower(self.music_rate);
        // The version couldn't be made (it did load at the start, so this is
        // a file gone missing): nothing to slow down to.
        let stuck = slower.is_some_and(|r| self.tempo.ready(r).is_some_and(|v| v.failed));
        let t = self.song_time;
        for pl in &mut self.players {
            if pl.preset.fail != FailSetting::SlowDown
                || !pl.session.life.is_failed()
                || pl.failed_at.is_some()
            {
                continue;
            }
            match slower.filter(|_| !stuck) {
                Some(r) => {
                    pl.session.life.rescue(DROP_LIFE);
                    self.tempo.slow_to = Some(r);
                }
                None if !pl.fail_handled => {
                    pl.fail_handled = true;
                    pl.fail_note = Some((FailNote::KeepGoing { near_end: false }, t));
                }
                None => {}
            }
        }
    }

    /// Moves the arrows' spacing toward the song's speed.
    fn ease_scroll(&mut self, dt: f64) {
        let (to, now) = (self.music_rate, self.tempo.scroll);
        if now == to {
            return;
        }
        let k = 1.0 - (-dt * 4.0 / EASE).exp();
        let next = now + (to - now) * k;
        let next = if (next - to).abs() < 0.002 { to } else { next };
        self.tempo.scroll = next;
        for pl in &mut self.players {
            pl.speed = speed_mod(&pl.preset).for_song_at_rate(&pl.timing, next);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_changed_song_counts_at_its_average_speed() {
        let mut t = Tempo::new(1.0);
        assert_eq!(t.average([1.0, 2.0].into_iter()), 1.0);
        t.changes.push(RateChange { t: 10.0, rate: 0.8 });
        t.changes.push(RateChange { t: 20.0, rate: 0.6 });
        // One step at 100%, one at 80%, two at 60%.
        assert_eq!(t.average([5.0, 10.0, 25.0, 30.0].into_iter()), 0.75);
        assert_eq!(t.average(std::iter::empty()), 1.0);
    }
}
