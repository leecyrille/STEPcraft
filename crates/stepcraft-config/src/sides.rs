//! One profile per person, with a dance pad side and a keyboard side.
//!
//! The two are played so differently that each side has its own learned skill
//! and training, bests and records, scroll speed and other settings
//! ([`SideSettings`]). A profile starts with one side; the other one comes
//! when it is first used, with a copy of the settings ([`Launcher::on`]).
//! Which side is in use is the preset's `play_style`.
//!
//! Until Dec 26, 2026 someone who played on both kept two profiles.
//! [`ConfigStore::join_profiles`] makes one of them, after a copy of the files
//! ([`ConfigStore::backup`]); [`ConfigStore::split_profile`] is the way back.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::launchers::{DifficultyMode, Launcher, Launchers, PlayStyle};
use crate::mods::Modifiers;
use crate::profile::{Profile, Score, ScoreEntry, ScoreKey, ScoreOutcome, SkillPlay, SpeedTier};
use crate::speed::SpeedMod;
use crate::store::ConfigFile;
use crate::{ConfigError, ConfigStore, JudgeTiming, Result, SKILL_PLAYS};

/// Where [`ConfigStore::backup`] keeps its copies, in the config directory.
pub const BACKUPS: &str = "backups";

/// `side-answers.json`: what people answered when asked about sides.
pub const FILE: &str = "side-answers.json";

/// This often "No, that was a dance pad" and a kind of device is no longer
/// taken for a keyboard or controller by itself (Lee, Dec 26, 2026: "rejected
/// more than twice"): it may be the encoder of a homemade pad.
const DENIED: u32 = 3;

/// The answers to the questions about sides.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SideAnswers {
    /// How often in a row a device turned out to be a dance pad.
    pub pads: BTreeMap<String, u32>,
    /// Pairs of profiles (dance pad, keyboard) not to offer to join again.
    pub apart: BTreeSet<(String, String)>,
}

impl SideAnswers {
    /// Whether this device has been a dance pad so often that it no longer
    /// counts as a keyboard by itself.
    pub fn may_be_pad(&self, device: &str) -> bool {
        self.pads.get(device).is_some_and(|n| *n >= DENIED)
    }

    /// Someone said what this device was.
    pub fn told(&mut self, device: &str, side: PlayStyle) {
        match side {
            PlayStyle::Pad => *self.pads.entry(device.to_string()).or_default() += 1,
            PlayStyle::Keyboard => {
                self.pads.remove(device);
            }
        }
    }

    pub(crate) fn load(dir: &Path) -> SideAnswers {
        std::fs::read(dir.join(FILE))
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }

    fn save(&self, dir: &Path) -> Result<()> {
        let text = serde_json::to_string_pretty(self).unwrap_or_default();
        crate::atomic_write(&dir.join(FILE), text.as_bytes())
    }
}

/// The settings a profile keeps for each side; everything else is the same on
/// both.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SideSettings {
    pub speed_mod: SpeedMod,
    pub min: u8,
    pub nominal: u8,
    pub max: u8,
    #[serde(default)]
    pub difficulty: DifficultyMode,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub noteskin: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fast_slow: Option<bool>,
    #[serde(default, skip_serializing_if = "Modifiers::is_default")]
    pub mods: Modifiers,
}

impl PlayStyle {
    pub fn other(self) -> PlayStyle {
        match self {
            PlayStyle::Pad => PlayStyle::Keyboard,
            PlayStyle::Keyboard => PlayStyle::Pad,
        }
    }

    /// The side of a play on a keyboard (or a controller, which counts as
    /// one), or on a dance pad.
    pub fn of(keyboard: bool) -> PlayStyle {
        if keyboard {
            PlayStyle::Keyboard
        } else {
            PlayStyle::Pad
        }
    }

    pub fn is_keyboard(self) -> bool {
        self == PlayStyle::Keyboard
    }
}

impl Launcher {
    fn side_settings(&self) -> SideSettings {
        SideSettings {
            speed_mod: self.speed_mod,
            min: self.min,
            nominal: self.nominal,
            max: self.max,
            difficulty: self.difficulty,
            noteskin: self.noteskin.clone(),
            fast_slow: self.fast_slow,
            mods: self.mods.clone(),
        }
    }

    fn put_side(&mut self, s: SideSettings) {
        self.speed_mod = s.speed_mod;
        self.min = s.min;
        self.nominal = s.nominal;
        self.max = s.max;
        self.difficulty = s.difficulty;
        self.noteskin = s.noteskin;
        self.fast_slow = s.fast_slow;
        self.mods = s.mods;
    }

    /// The profile with `side` in use. A side it doesn't have yet starts with
    /// the settings of the one it has. Guest has no sides: only what it is
    /// played on changes.
    pub fn on(&self, side: PlayStyle) -> Launcher {
        let mut l = self.clone();
        if l.play_style == side {
            return l;
        }
        l.play_style = side;
        if l.guest() {
            return l;
        }
        let now = self.side_settings();
        if let Some(s) = l.other_side.replace(now) {
            l.put_side(s);
        }
        l
    }

    /// The settings of each side it has.
    pub fn sides(&self) -> BTreeMap<PlayStyle, SideSettings> {
        let other = self
            .other_side
            .clone()
            .map(|s| (self.play_style.other(), s));
        let mut all = BTreeMap::from([(self.play_style, self.side_settings())]);
        all.extend(other);
        all
    }

    /// Takes over what [`sides`](Self::sides) gave on another PC. The side in
    /// use stays in use, unless it is the only one here and the other PC
    /// hasn't got it: then it was never set up.
    pub fn take_sides(&mut self, v: &serde_json::Value) {
        let of = |side: PlayStyle| serde_json::from_value(v[side.key()].clone()).ok();
        let here: Option<SideSettings> = of(self.play_style);
        let other: Option<SideSettings> = of(self.play_style.other());
        match (here, other) {
            (None, Some(s)) if self.other_side.is_none() => {
                self.play_style = self.play_style.other();
                self.put_side(s);
            }
            (here, other) => {
                if let Some(s) = here {
                    self.put_side(s);
                }
                self.other_side = other.or_else(|| self.other_side.take());
            }
        }
    }

    /// It as the player lists show it: once for each side it has, the dance
    /// pad first.
    pub fn entries(&self) -> Vec<Launcher> {
        if self.other_side.is_none() {
            return vec![self.clone()];
        }
        vec![self.on(PlayStyle::Pad), self.on(PlayStyle::Keyboard)]
    }

    /// Whether it has this side already.
    pub fn has_side(&self, side: PlayStyle) -> bool {
        self.play_style == side || self.other_side.is_some()
    }
}

/// Keeps the last [`SKILL_PLAYS`] of each side.
pub fn trim_skill_plays(plays: &mut Vec<SkillPlay>) {
    for keyboard in [false, true] {
        let n = plays.iter().filter(|p| p.keyboard == keyboard).count();
        let mut cut = n.saturating_sub(SKILL_PLAYS);
        plays.retain(|p| {
            let drop = cut > 0 && p.keyboard == keyboard;
            cut -= usize::from(drop);
            !drop
        });
    }
}

/// A play's results where they were filed, for [`Profile::refile`].
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Filed {
    pub player: String,
    /// The chart, with the side it is filed under (the speed tier is ignored).
    pub key: ScoreKey,
    /// Its score under each timing; empty where it wasn't saved.
    pub scores: Vec<(JudgeTiming, Score)>,
    /// The time of its [`SkillPlay`], if it has one.
    pub skill_at: Option<u64>,
    /// The player's bests on the chart before it ([`Profile::chart_bests`]).
    pub before: Vec<(JudgeTiming, ScoreEntry)>,
}

impl Profile {
    /// Runs `f` on the bests under every timing.
    fn every_timing(&mut self, mut f: impl FnMut(JudgeTiming, &mut Vec<ScoreEntry>)) {
        for t in JudgeTiming::ALL {
            f(t, self.under_mut(t));
        }
    }

    /// `player`'s bests on a chart under every timing, in every speed tier.
    pub fn chart_bests(&self, player: &str, key: &ScoreKey) -> Vec<(JudgeTiming, ScoreEntry)> {
        let mut out = Vec::new();
        for t in JudgeTiming::ALL {
            let of = self.timed.of(t).unwrap_or(&self.scores);
            let on = of.iter().filter(|e| on_chart(e, player, key));
            out.extend(on.map(|e| (t, e.clone())));
        }
        out
    }

    /// Files a play under the other side: its skill play and its bests move
    /// there, and the side it leaves gets back the bests it had before. What
    /// changed there, as from [`record_timed_scores`](Self::record_timed_scores).
    pub fn refile(&mut self, play: &mut Filed, side: PlayStyle) -> Vec<(SpeedTier, ScoreOutcome)> {
        if play.key.side == Some(side) {
            return Vec::new();
        }
        if let (Some(at), Some(d)) = (play.skill_at, self.players.get_mut(&play.player)) {
            for s in d.skill.iter_mut().filter(|s| s.at == at) {
                s.keyboard = side.is_keyboard();
            }
            trim_skill_plays(&mut d.skill);
        }
        if play.scores.is_empty() {
            play.key.side = Some(side);
            return Vec::new();
        }
        let (player, key) = (&play.player, &play.key);
        self.every_timing(|t, bests| {
            bests.retain(|e| !on_chart(e, player, key));
            let old = play.before.iter().filter(|b| b.0 == t);
            bests.extend(old.map(|b| b.1.clone()));
        });
        play.key.side = Some(side);
        play.before = self.chart_bests(&play.player, &play.key);
        self.record_timed_scores(&play.player, play.key.clone(), play.scores.clone())
    }

    /// Bests from before there were sides go to the side they were played on:
    /// what the skill play of the same moment says, else the one nearest in
    /// time (within a day), else the side the profile was set to. Returns
    /// whether there were any.
    pub fn sort_sides(&mut self, launchers: &Launchers) -> bool {
        let mut old: Vec<(JudgeTiming, ScoreEntry)> = Vec::new();
        self.every_timing(|t, bests| {
            let (sideless, sided) = std::mem::take(bests)
                .into_iter()
                .partition(|e| e.key.side.is_none());
            *bests = sided;
            let sideless: Vec<ScoreEntry> = sideless;
            old.extend(sideless.into_iter().map(|e| (t, e)));
        });
        let found = !old.is_empty();
        for (t, mut e) in old {
            e.key.side = Some(self.side_of(&e, launchers));
            self.under(t, |p| p.record_score(&e.profile, e.key, e.score));
        }
        found
    }

    fn side_of(&self, e: &ScoreEntry, launchers: &Launchers) -> PlayStyle {
        const SAME: u64 = 2;
        const NEAR: u64 = 24 * 60 * 60;
        let plays = self.players.get(&e.profile).map_or(&[][..], |d| &d.skill);
        let away = |p: &SkillPlay| p.at.abs_diff(e.score.achieved);
        let chart = format!("{}|{}|{}", e.key.song, e.key.style, e.key.difficulty);
        plays
            .iter()
            .find(|p| p.chart == chart && away(p) <= SAME)
            .or_else(|| {
                let near = plays.iter().filter(|p| away(p) <= NEAR);
                near.min_by_key(|p| away(p))
            })
            .map(|p| PlayStyle::of(p.keyboard))
            .or_else(|| Some(launchers.find(&e.profile)?.play_style))
            .unwrap_or_default()
    }

    /// Everything of `from` becomes `to`'s, together with what `to` has.
    fn move_player(&mut self, from: &str, to: &str) {
        if from == to {
            return;
        }
        if let Some(d) = self.players.remove(from) {
            let into = self.players.entry(to.to_string()).or_default();
            into.plays_total = into.plays_total.saturating_add(d.plays_total);
            into.sessions_total = into.sessions_total.saturating_add(d.sessions_total);
            into.steps_total = into.steps_total.saturating_add(d.steps_total);
            if into.day == d.day {
                into.steps_today = into.steps_today.saturating_add(d.steps_today);
            } else if d.day > into.day {
                into.day = d.day;
                into.steps_today = d.steps_today;
            }
            if into.up_next.is_empty() || (d.last_play > into.last_play && !d.up_next.is_empty()) {
                into.up_next = d.up_next;
            }
            into.last_play = into.last_play.max(d.last_play);
            into.skill.extend(d.skill);
            into.skill.sort_by_key(|p| p.at);
            trim_skill_plays(&mut into.skill);
        }
        let mut moved = Vec::new();
        self.every_timing(|t, bests| {
            let (theirs, rest): (Vec<_>, Vec<_>) = std::mem::take(bests)
                .into_iter()
                .partition(|e| e.profile == from);
            *bests = rest;
            moved.extend(theirs.into_iter().map(|e| (t, e)));
        });
        for (t, e) in moved {
            self.under(t, |p| p.record_score(to, e.key, e.score));
        }
        for (kind, t) in self.training.profiles.remove(from).unwrap_or_default() {
            let into = self.training.profiles.entry(to.to_string()).or_default();
            // Trained on this side under both names: the one that did more.
            if into.get(&kind).is_none_or(|have| have.runs < t.runs) {
                into.insert(kind, t);
            }
        }
    }

    /// `from`'s plays, bests and training on `side` become `to`'s.
    fn move_side(&mut self, from: &str, side: PlayStyle, to: &str) {
        let keyboard = side.is_keyboard();
        if let Some(d) = self.players.get_mut(from) {
            let (moved, stay): (Vec<_>, Vec<_>) = std::mem::take(&mut d.skill)
                .into_iter()
                .partition(|p| p.keyboard == keyboard);
            d.skill = stay;
            let new = crate::PlayerStats {
                // The other totals were never counted by side.
                plays_total: moved.len() as u32,
                last_play: moved.last().map_or(0, |p| p.at),
                skill: moved,
                ..crate::PlayerStats::default()
            };
            self.players.insert(to.to_string(), new);
        }
        self.every_timing(|_, bests| {
            for e in bests
                .iter_mut()
                .filter(|e| e.profile == from && e.key.side == Some(side))
            {
                e.profile = to.to_string();
            }
        });
        let kind = crate::training::kind(keyboard);
        let of = self.training.profiles.get_mut(from);
        if let Some(t) = of.and_then(|of| of.remove(kind)) {
            let into = self.training.profiles.entry(to.to_string()).or_default();
            into.insert(kind.to_string(), t);
        }
    }

    /// Whether anything is saved under this name.
    pub fn knows(&self, player: &str) -> bool {
        self.players.contains_key(player) || self.scores.iter().any(|e| e.profile == player)
    }
}

fn on_chart(e: &ScoreEntry, player: &str, key: &ScoreKey) -> bool {
    let any = |k: &ScoreKey| ScoreKey {
        speed: SpeedTier::Any,
        ..k.clone()
    };
    e.profile == player && any(&e.key) == any(key)
}

/// Two profiles that look like one person's: one for each side.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pair {
    pub pad: String,
    pub keyboard: String,
    /// What to call the two together.
    pub name: String,
}

/// Words that say what a profile is played on, not whose it is.
const SIDE_WORDS: [&str; 6] = ["pad", "dance", "dancepad", "keyboard", "keys", "kb"];

/// A name without the words for a side: "Sam-Pad" and "Sam Keyboard" are
/// "Sam".
fn stem(name: &str) -> String {
    let words = name.split([' ', '-', '_', '(', ')']);
    let words =
        words.filter(|w| !w.is_empty() && !SIDE_WORDS.iter().any(|s| s.eq_ignore_ascii_case(w)));
    words.collect::<Vec<_>>().join(" ")
}

impl ConfigStore {
    /// What to call `a` and `b` joined: their common name without the words
    /// for a side, else `a`'s name.
    pub fn joined_name(&self, a: &str, b: &str) -> String {
        let of = stem(a);
        let other = |l: &Launcher| l.name != a && l.name != b && l.name.eq_ignore_ascii_case(&of);
        let taken = self.launchers().launchers.iter().any(other);
        if of.is_empty() || taken || !of.eq_ignore_ascii_case(&stem(b)) {
            return a.to_string();
        }
        of
    }

    /// Profiles that might be the same person's, going by their names ("Sam"
    /// and "Sam Keyboard"), on different sides. Only to be asked about: a name
    /// is no proof.
    pub fn likely_pairs(&self) -> Vec<Pair> {
        // A side nobody has played on doesn't count.
        let one_side = |side: PlayStyle| {
            let own = self.launchers().own();
            own.filter(move |l| l.play_style == side && !self.played(&l.name, side.other()))
        };
        let mut out = Vec::new();
        for pad in one_side(PlayStyle::Pad) {
            for keys in one_side(PlayStyle::Keyboard) {
                let pair = (pad.name.clone(), keys.name.clone());
                if self.profile.sides.apart.contains(&pair) {
                    continue;
                }
                let of = stem(&pad.name);
                if of.is_empty() || !of.eq_ignore_ascii_case(&stem(&keys.name)) {
                    continue;
                }
                out.push(Pair {
                    pad: pad.name.clone(),
                    keyboard: keys.name.clone(),
                    name: self.joined_name(&pad.name, &keys.name),
                });
            }
        }
        out
    }

    /// Copies the config files to a new folder in [`BACKUPS`] and returns it.
    /// Copied back by hand (with the game closed) they undo everything since.
    pub fn backup(&self, why: &str) -> Result<PathBuf> {
        let stamp: String = crate::rfc3339(crate::now_unix())
            .chars()
            .filter(char::is_ascii_alphanumeric)
            .collect();
        let base = self.dir().join(BACKUPS);
        let folder = (1..)
            .map(|n| match n {
                1 => base.join(format!("{stamp}-{why}")),
                n => base.join(format!("{stamp}-{why}-{n}")),
            })
            .find(|p| !p.exists())
            .expect("some number is free");
        std::fs::create_dir_all(&folder).map_err(|e| ConfigError::io(&folder, e))?;
        for name in person_files() {
            let from = self.dir().join(name);
            if from.is_file() {
                std::fs::copy(&from, folder.join(name)).map_err(|e| ConfigError::io(&from, e))?;
            }
        }
        Ok(folder)
    }

    /// Changes presets, results and the settings that name presets together,
    /// after a [`backup`](Self::backup). Where saving fails, the files are put
    /// back as they were.
    fn change_people(
        &mut self,
        why: &str,
        f: impl FnOnce(&mut Launchers, &mut Profile, &mut Option<String>),
    ) -> Result<PathBuf> {
        let (mut l, mut p) = (self.launchers.clone(), self.profile.clone());
        let mut s = self.settings.clone();
        f(&mut l, &mut p, &mut s.launcher.default_preset);
        l.validate()
            .map_err(|m| ConfigError::invalid("launchers", m))?;
        let folder = self.backup(why)?;
        let l = std::mem::replace(&mut self.launchers, l);
        let p = std::mem::replace(&mut self.profile, p);
        let s = std::mem::replace(&mut self.settings, s);
        let files = [
            ConfigFile::Profile,
            ConfigFile::Launchers,
            ConfigFile::Settings,
        ];
        let save = |store: &mut Self| -> Result<()> {
            store.save_beside_profile()?;
            files.iter().try_for_each(|f| store.save(*f))
        };
        if let Err(e) = save(self) {
            (self.launchers, self.profile, self.settings) = (l, p, s);
            for name in person_files() {
                let _ = std::fs::copy(folder.join(name), self.dir().join(name));
            }
            return Err(e);
        }
        for f in files {
            self.notify(f, None);
        }
        Ok(folder)
    }

    /// Makes one profile called `name` of two that are set to different sides:
    /// each keeps its settings, skill, bests and training as a side of it. The
    /// dance pad one's other settings (when you fail, background) are the ones
    /// kept. The old names still find it. Returns the folder with the files as
    /// they were.
    pub fn join_profiles(&mut self, a: &str, b: &str, name: &str) -> Result<PathBuf> {
        let get = |n: &str| {
            let l = self.launchers.get(n).filter(|l| !l.guest());
            l.cloned()
                .ok_or_else(|| ConfigError::NotFound(format!("launcher {n:?}")))
        };
        let (a, b) = (get(a)?, get(b)?);
        if a.play_style == b.play_style {
            return Err(ConfigError::invalid(
                format!("launchers.{}", b.name),
                format!(
                    "both profiles are set to {}: switch one of them to its other side first",
                    a.play_style.key()
                ),
            ));
        }
        let (pad, keys) = if a.play_style == PlayStyle::Pad {
            (a, b)
        } else {
            (b, a)
        };
        let mut one = pad.clone();
        one.name = name.to_string();
        one.other_side = Some(keys.side_settings());
        for old in [&pad, &keys] {
            one.joined.push(old.name.clone());
            one.joined.extend(old.joined.iter().cloned());
        }
        one.joined.retain(|n| n != name);
        one.joined.sort();
        one.joined.dedup();
        // The side played last is the one in use.
        let last = |l: &Launcher| {
            let d = self.profile.players.get(&l.name);
            d.map_or(0, |d| d.last_play)
        };
        if last(&keys) > last(&pad) {
            one = one.on(PlayStyle::Keyboard);
        }
        self.change_people("join", |launchers, profile, default| {
            launchers.launchers.retain(|l| l.name != keys.name);
            let mut all = launchers.launchers.iter_mut();
            if let Some(l) = all.find(|l| l.name == pad.name) {
                *l = one;
            }
            for old in [&pad.name, &keys.name] {
                profile.move_player(old, name);
                if default.as_ref() == Some(old) {
                    *default = Some(name.to_string());
                }
            }
        })
    }

    /// Makes the side of `name` that isn't in use a profile of its own again,
    /// called `new_name`. Play totals were never counted by side and stay.
    /// Returns the folder with the files as they were.
    pub fn split_profile(&mut self, name: &str, new_name: &str) -> Result<PathBuf> {
        let found = self.launchers.launchers.iter().position(|l| l.name == name);
        let i = found.ok_or_else(|| ConfigError::NotFound(format!("launcher {name:?}")))?;
        let one = self.launchers.launchers[i].clone();
        let side = one.play_style.other();
        if one.other_side.is_none() {
            return Err(ConfigError::invalid(
                format!("launchers.{name}"),
                "this profile has only one side",
            ));
        }
        if self.launchers.name_taken(new_name, None) || self.profile.knows(new_name) {
            return Err(ConfigError::AlreadyExists(format!("launcher {new_name:?}")));
        }
        let mut split = one.on(side);
        split.name = new_name.to_string();
        split.other_side = None;
        split.joined.clear();
        let from = name.to_string();
        self.change_people("split", |launchers, profile, _| {
            launchers.launchers[i].other_side = None;
            launchers.launchers[i].joined.retain(|n| n != new_name);
            launchers.launchers.insert(i + 1, split);
            profile.move_side(&from, side, new_name);
        })
    }

    /// Files a play under the other side (see [`Profile::refile`]).
    pub fn refile_play(
        &mut self,
        play: &mut Filed,
        side: PlayStyle,
    ) -> Result<Vec<(SpeedTier, ScoreOutcome)>> {
        let mut moved = play.clone();
        let out = self.update_profile("profile.players", |p| p.refile(&mut moved, side))?;
        *play = moved;
        self.save_beside_profile()?;
        Ok(out)
    }

    /// Forgets the side of `name` that isn't in use if it is an untouched copy
    /// of the other: made for a result that turned out to belong to this one.
    pub fn drop_unplayed_side(&mut self, name: &str) -> Result<()> {
        let mut new = self.launchers.clone();
        let Some(l) = new.launchers.iter_mut().find(|l| l.name == name) else {
            return Ok(());
        };
        let copy = l.other_side.as_ref() == Some(&l.side_settings());
        if !copy || self.played(name, l.play_style.other()) {
            return Ok(());
        }
        l.other_side = None;
        self.save_launchers(new, Some(format!("launchers.{name}")))
    }

    /// Whether `name` has a result on `side`.
    fn played(&self, name: &str, side: PlayStyle) -> bool {
        let known = self.profile.players.get(name);
        let mut scores = self.profile.scores.iter();
        known.is_some_and(|d| d.skill.iter().any(|p| p.keyboard == side.is_keyboard()))
            || scores.any(|e| e.profile == name && e.key.side == Some(side))
    }

    /// Remembers an answer about sides.
    pub fn answer_sides(&mut self, f: impl FnOnce(&mut SideAnswers)) -> Result<()> {
        f(&mut self.profile.sides);
        self.profile.sides.save(self.dir())
    }

    /// The saved profile that `l` is, on the side `l` is on.
    pub fn saved(&self, l: &Launcher) -> Option<Launcher> {
        Some(self.launchers().get(&l.name)?.on(l.play_style))
    }

    /// Gives a profile `side`, for a result played there. The side in use
    /// stays.
    pub fn add_side(&mut self, name: &str, side: PlayStyle) -> Result<()> {
        let Some(l) = self.launchers.get(name).filter(|l| !l.has_side(side)) else {
            return Ok(());
        };
        let now = l.play_style;
        self.use_side(name, side)?;
        self.use_side(name, now)?;
        Ok(())
    }

    /// Puts `side` of a profile in use, as saved.
    pub fn use_side(&mut self, name: &str, side: PlayStyle) -> Result<Launcher> {
        let patch = [("play_style".to_string(), side.key().into())];
        self.launcher_update(name, &serde_json::Map::from_iter(patch))
    }
}

/// The files with people's settings and results.
fn person_files() -> impl Iterator<Item = &'static str> {
    let files = ConfigFile::ALL.into_iter().map(ConfigFile::file_name);
    files.chain([
        crate::timed_scores::FILE,
        crate::moments::FILE,
        crate::training::FILE,
    ])
}
