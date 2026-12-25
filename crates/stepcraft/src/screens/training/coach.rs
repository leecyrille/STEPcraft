//! The coach: picks a line for each moment, plays it if it was recorded, and
//! always shows it as a caption. Lines and their recordings are in
//! `assets/coach` (`lines.toml`, `voice/<id>.ogg`); see docs/TRAINING.md.

use std::collections::{BTreeMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver};
use std::sync::Arc;

use serde::Deserialize;
use stepcraft_audio::{AudioEngine, Sound};
use stepcraft_config::settings::CoachVoice;
use stepcraft_gameplay::training::Rng;

#[derive(Debug, Clone, Deserialize)]
struct Line {
    id: String,
    moment: String,
    text: String,
    /// Length of the recording.
    #[serde(default)]
    secs: f64,
    /// "pad" or "keys": only there.
    #[serde(default)]
    device: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
struct Moment {
    id: String,
    #[serde(default)]
    priority: i32,
    /// Seconds before it may come again.
    #[serde(default)]
    cooldown_s: f64,
    #[serde(default = "always")]
    chance: f64,
    #[serde(default)]
    kind: Kind,
}

/// What a moment is for. The voice set to "Less" speaks the first two.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Kind {
    Teach,
    Result,
    Drill,
    Diag,
    #[default]
    React,
}

impl Kind {
    /// Always said, however long it has to wait.
    fn matters(self) -> bool {
        matches!(self, Kind::Teach | Kind::Result)
    }
}

fn always() -> f64 {
    1.0
}

#[derive(Debug, Clone, Default, Deserialize)]
struct Lines {
    #[serde(default)]
    line: Vec<Line>,
    #[serde(default)]
    moment: Vec<Moment>,
}

/// A moment that wasn't acted on by then is let go (s).
const STALE: f64 = 1.5;
/// The same for what teaches: later than this it is about something past (s).
const STALE_MATTERS: f64 = 6.0;
/// Air between two lines (s).
const GAP: f64 = 0.35;

struct Wants {
    moment: String,
    at: f64,
    priority: i32,
    matters: bool,
}

struct Now {
    line: usize,
    from: f64,
    until: f64,
    spoken: bool,
}

pub struct Coach {
    lines: Vec<Line>,
    moments: BTreeMap<String, Moment>,
    keys: bool,
    voice: CoachVoice,
    wants: Vec<Wants>,
    now: Option<Now>,
    /// When each moment last came.
    came: BTreeMap<String, f64>,
    /// Lines used lately, newest last.
    used: VecDeque<usize>,
    sounds: BTreeMap<String, Arc<Sound>>,
    loading: Option<Receiver<(String, Arc<Sound>)>>,
    rng: Rng,
}

impl Coach {
    pub fn new(dir: Option<&Path>, keys: bool, voice: CoachVoice, rate: u32, seed: u64) -> Self {
        let lines: Lines = dir
            .and_then(|d| std::fs::read_to_string(d.join("lines.toml")).ok())
            .and_then(|t| {
                toml::from_str(&t)
                    .map_err(|e| log::warn!("coach lines: {e}"))
                    .ok()
            })
            .unwrap_or_default();
        let mut coach = Coach {
            lines: lines.line,
            moments: lines
                .moment
                .into_iter()
                .map(|m| (m.id.clone(), m))
                .collect(),
            keys,
            voice,
            wants: Vec::new(),
            now: None,
            came: BTreeMap::new(),
            used: VecDeque::new(),
            sounds: BTreeMap::new(),
            loading: None,
            rng: Rng::new(seed),
        };
        if let Some(d) = dir.filter(|_| voice != CoachVoice::Off) {
            coach.load(d.join("voice"), rate);
        }
        coach
    }

    /// Decodes the recordings in the background, in the order written.
    fn load(&mut self, dir: PathBuf, rate: u32) {
        let ids: Vec<String> = self
            .lines
            .iter()
            .enumerate()
            .filter(|(i, _)| self.fits(*i))
            .map(|(_, l)| l.id.clone())
            .collect();
        let (tx, rx) = channel();
        self.loading = Some(rx);
        let work = move || {
            for id in ids {
                let path = dir.join(format!("{id}.ogg"));
                if !path.is_file() {
                    continue;
                }
                match Sound::decode_file(&path, rate) {
                    Ok(s) => {
                        if tx.send((id, Arc::new(s))).is_err() {
                            return;
                        }
                    }
                    Err(e) => log::warn!("{}: {e}", path.display()),
                }
            }
        };
        if let Err(e) = std::thread::Builder::new().name("coach".into()).spawn(work) {
            log::warn!("coach: {e}");
        }
    }

    fn fits(&self, line: usize) -> bool {
        match self.lines[line].device.as_deref() {
            Some("keys") => self.keys,
            Some("pad") => !self.keys,
            _ => true,
        }
    }

    /// Something happened that there may be words for.
    pub fn say(&mut self, moment: &str, now: f64) {
        if !self.lines.iter().any(|l| l.moment == moment) {
            return;
        }
        let m = self.moments.get(moment);
        let (priority, cooldown, chance) =
            m.map_or((0, 0.0, 1.0), |m| (m.priority, m.cooldown_s, m.chance));
        let matters = m.is_some_and(|m| m.kind.matters());
        if !matters {
            let again = self.came.get(moment).is_some_and(|t| now - t < cooldown);
            if again || !self.rng.chance(chance) {
                return;
            }
        }
        // An arrow found before its line came up needs no line any more.
        if moment.starts_with("intro.") {
            self.wants.retain(|w| !w.moment.starts_with("intro.try."));
        }
        self.wants.push(Wants {
            moment: moment.to_string(),
            at: now,
            priority,
            matters,
        });
    }

    /// Stop talking and forget what was to be said.
    pub fn hush(&mut self) {
        self.wants.clear();
        self.now = None;
    }

    pub fn update(&mut self, now: f64, audio: &AudioEngine) {
        if let Some(rx) = &self.loading {
            self.sounds.extend(rx.try_iter());
        }
        if self.now.as_ref().is_some_and(|n| now >= n.until + GAP) {
            self.now = None;
        }
        self.wants
            .retain(|w| now - w.at < if w.matters { STALE_MATTERS } else { STALE });
        if self.now.is_some() || self.wants.is_empty() {
            return;
        }
        // The most important first, then in the order they came.
        let best = (0..self.wants.len())
            .rev()
            .max_by_key(|&i| self.wants[i].priority)
            .unwrap_or(0);
        let w = self.wants.remove(best);
        let Some(line) = self.pick(&w.moment) else {
            return;
        };
        self.came.insert(w.moment, now);
        self.used.push_back(line);
        if self.used.len() > 40 {
            self.used.pop_front();
        }
        let l = &self.lines[line];
        let aloud = match self.voice {
            CoachVoice::Full => true,
            CoachVoice::Less => w.matters,
            CoachVoice::Off => false,
        };
        let sound = self.sounds.get(&l.id).filter(|_| aloud);
        if let Some(s) = sound {
            audio.play_sfx(s, 1.0);
        }
        // Long enough to read.
        let read = (0.35 * l.text.split_whitespace().count() as f64).max(1.5);
        let length = if sound.is_some() {
            l.secs.max(1.0)
        } else {
            read
        };
        self.now = Some(Now {
            line,
            from: now,
            until: now + length,
            spoken: sound.is_some(),
        });
    }

    /// The line of this moment that was used longest ago (or never).
    fn pick(&mut self, moment: &str) -> Option<usize> {
        let mut all: Vec<usize> = (0..self.lines.len())
            .filter(|&i| self.lines[i].moment == moment && self.fits(i))
            .collect();
        // Lines with a recording before those without.
        let voiced = |i: &usize| self.sounds.contains_key(&self.lines[*i].id);
        if all.iter().any(voiced) {
            all.retain(voiced);
        }
        let fresh: Vec<usize> = all
            .iter()
            .copied()
            .filter(|i| !self.used.contains(i))
            .collect();
        if !fresh.is_empty() {
            return Some(fresh[self.rng.below(fresh.len())]);
        }
        all.into_iter()
            .min_by_key(|i| self.used.iter().rposition(|u| u == i))
    }

    /// The voice is heard now.
    pub fn speaking(&self, now: f64) -> bool {
        self.now.as_ref().is_some_and(|n| n.spoken && now < n.until)
    }

    /// The words to show and how visible they are.
    pub fn caption(&self, now: f64) -> Option<(&str, f32)> {
        let n = self.now.as_ref()?;
        let a = ((now - n.from) / 0.15).min((n.until + GAP - now) / 0.25);
        Some((&self.lines[n.line].text, a.clamp(0.0, 1.0) as f32))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LINES: &str = r#"
[[line]]
id = "a1"
moment = "praise.good"
text = "Good."
[[line]]
id = "a2"
moment = "praise.good"
text = "Better."
[[line]]
id = "s1"
moment = "intro.stand"
text = "Stand in the middle."
device = "pad"
[[line]]
id = "s2"
moment = "intro.stand"
text = "Find the arrow keys."
device = "keys"
[[moment]]
id = "praise.good"
priority = 1
cooldown_s = 20
[[moment]]
id = "intro.stand"
kind = "teach"
"#;

    fn coach(keys: bool) -> Coach {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("lines.toml"), LINES).unwrap();
        Coach::new(Some(dir.path()), keys, CoachVoice::Full, 48_000, 1)
    }

    #[test]
    fn one_line_at_a_time_and_not_the_same_twice() {
        let audio = AudioEngine::null(48_000);
        let mut c = coach(true);
        c.say("praise.good", 0.0);
        c.say("intro.stand", 0.0);
        c.say("nothing.such", 0.0);
        c.update(0.0, &audio);
        let first = c.caption(0.2).unwrap().0.to_string();
        assert!(first == "Good." || first == "Better.");
        c.update(0.5, &audio);
        assert_eq!(c.caption(0.5).unwrap().0, first);
        // What teaches waits its turn, in the words for this controller.
        c.update(5.0, &audio);
        c.update(5.0, &audio);
        assert_eq!(c.caption(5.2).unwrap().0, "Find the arrow keys.");
        // Too soon again; later it is the other line.
        c.say("praise.good", 10.0);
        c.update(12.0, &audio);
        assert!(c.caption(12.2).is_none());
        // What teaches is let go too when its time has passed.
        c.say("intro.stand", 12.0);
        c.update(20.0, &audio);
        assert!(c.caption(20.2).is_none());
        c.say("praise.good", 30.0);
        c.update(30.0, &audio);
        let second = c.caption(30.2).unwrap().0;
        assert_ne!(second, first);
        assert!(!c.speaking(30.2), "nothing recorded");
    }
}
