//! Song timing check in the game: what to check, the correction when a song
//! is played, and what the arrows were pressed on. The check itself is the
//! stepcraft-sync crate; see docs/SPEC.md, "Song timing check".

use std::collections::HashMap;
use std::path::Path;

use serde::Serialize;
use stepcraft_audio::Sound;
use stepcraft_chart::Song;
use stepcraft_config::bindings::DeviceKey;
use stepcraft_input::{DeviceInfo, Role};
use stepcraft_sync::check::ALGORITHM_VERSION;
use stepcraft_sync::{Check, Checker, Counts, Hits, Item, SongTiming, Verdict};

use crate::app::RawPress;
use crate::library::{SongLibrary, SongMeta};

/// Opens the results in the config directory.
pub fn open(config_dir: &Path) -> Checker {
    let (checker, problem) = Checker::open(config_dir);
    if let Some(e) = problem {
        log::warn!("song timing: {e}");
    }
    checker
}

/// Every song of the library that has audio.
fn items(library: &SongLibrary) -> Vec<Item> {
    library
        .songs
        .iter()
        .filter_map(|m| {
            Some(Item {
                id: m.summary.id.clone(),
                hash: m.hash.clone(),
                file: m.file.clone(),
                music: m.music.clone()?,
            })
        })
        .collect()
}

/// Decodes with the game's own decoder, so the check hears what players do.
fn decode(path: &Path) -> Result<(Vec<f32>, u32), String> {
    let s = Sound::decode_file(path, 48_000).map_err(|e| e.to_string())?;
    let mono = s
        .samples()
        .chunks_exact(2)
        .map(|c| 0.5 * (c[0] + c[1]))
        .collect();
    Ok((mono, s.sample_rate()))
}

/// Checks the songs that aren't checked yet; how many there are.
pub fn start(checker: &Checker, library: &SongLibrary) -> usize {
    checker.start(items(library), decode)
}

/// Moves the steps onto the music if the song has a correction in use.
/// Returns how far, ms mid-song.
pub fn correct(checker: &Checker, meta: &SongMeta, song: &mut Song) -> f64 {
    checker.refresh();
    let Some(bytes) = meta
        .music
        .as_ref()
        .and_then(|m| std::fs::metadata(m).ok())
        .map(|m| m.len())
    else {
        return 0.0;
    };
    let timing = checker.timing();
    let Some((fix, check)) = timing.fix(&meta.hash, bytes) else {
        return 0.0;
    };
    fix.apply(song);
    log::info!(
        "song timing: {} steps moved {:+.1} ms",
        meta.summary.id,
        check.lag_ms
    );
    check.lag_ms
}

/// A song that isn't on time.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Flagged {
    pub song: String,
    #[serde(flatten)]
    pub check: Check,
    /// How players hit it against their usual timing.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hits: Option<Hits>,
}

/// The library's results.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Report {
    /// Corrections are used when songs are played.
    pub fixing: bool,
    pub counts: Counts,
    /// Songs still to check.
    pub unchecked: usize,
    /// Everything but the songs on time: corrections first, largest first.
    pub flagged: Vec<Flagged>,
}

/// Sums up the results for the songs in the library.
pub fn report(timing: &SongTiming, library: &SongLibrary, hits: &HashMap<String, Hits>) -> Report {
    let mut r = Report {
        fixing: timing.enabled,
        ..Report::default()
    };
    for m in library.songs.iter().filter(|m| m.music.is_some()) {
        let entry = timing.songs.get(&m.hash);
        let Some(e) = entry.filter(|e| e.version == ALGORITHM_VERSION) else {
            r.unchecked += usize::from(!m.hash.is_empty());
            continue;
        };
        r.counts.add(e.check.verdict);
        if e.check.verdict != Verdict::OnTime {
            r.flagged.push(Flagged {
                song: m.summary.id.clone(),
                check: e.check.clone(),
                hits: hits.get(&m.hash).copied(),
            });
        }
    }
    let order = |f: &Flagged| {
        let group = match f.check.verdict {
            Verdict::Offset | Verdict::Tempo => 0,
            Verdict::Varies => 1,
            _ => 2,
        };
        let size = f.check.lag_ms.abs().max(0.5 * f.check.drift_ms.abs());
        (group, size)
    };
    r.flagged.sort_by(|a, b| {
        let ((ga, sa), (gb, sb)) = (order(a), order(b));
        ga.cmp(&gb)
            .then(sb.total_cmp(&sa))
            .then_with(|| a.song.cmp(&b.song))
    });
    r
}

impl Flagged {
    /// What is wrong, for people: "steps 34 ms early".
    pub fn describe(&self) -> String {
        let c = &self.check;
        // The audio comes after the steps: the steps are early.
        let side = |ms: f64| {
            let word = if ms > 0.0 { "early" } else { "late" };
            format!("{:.0} ms {word}", ms.abs())
        };
        let mut text = match c.verdict {
            Verdict::OnTime => "on time".to_string(),
            Verdict::Offset => format!("steps {}", side(c.lag_ms)),
            Verdict::Tempo => format!(
                "tempo slightly off: steps {} at the start, {} at the end",
                side(c.lag_ms - 0.5 * c.drift_ms),
                side(c.lag_ms + 0.5 * c.drift_ms)
            ),
            Verdict::Varies => {
                "timing changes during the song, no single correction fits (left as it is)".into()
            }
            Verdict::Unclear => "no clear beat to measure (left as it is)".into(),
        };
        if let Some(h) = self.hits {
            let word = if h.late_ms > 0.0 { "later" } else { "earlier" };
            text.push_str(&format!(
                " \u{b7} you hit it {:.0} ms {word} than your other songs that session",
                h.late_ms.abs()
            ));
        }
        text
    }
}

/// Counts what the arrows are pressed on during a song.
#[derive(Debug, Clone, Default)]
pub struct PressedOn {
    keyboard: usize,
    pad: usize,
    encoder: usize,
    gamepad: usize,
}

impl PressedOn {
    pub fn count(&mut self, presses: &[RawPress], devices: &[DeviceInfo]) {
        for p in presses {
            if p.device == DeviceKey::Keyboard {
                self.keyboard += 1;
                continue;
            }
            match devices.iter().find(|d| d.key == p.device).map(|d| d.role) {
                Some(Role::Pad) => self.pad += 1,
                Some(Role::Encoder) => self.encoder += 1,
                _ => self.gamepad += 1,
            }
        }
    }

    /// The kind with nearly all presses (a stray Start on another device
    /// doesn't matter), `mixed`, or empty when nothing was pressed.
    pub fn name(&self) -> &'static str {
        let kinds = [
            (self.keyboard, "keyboard"),
            (self.pad, "pad"),
            (self.encoder, "encoder"),
            (self.gamepad, "gamepad"),
        ];
        let total: usize = kinds.iter().map(|k| k.0).sum();
        if total == 0 {
            return "";
        }
        kinds
            .iter()
            .find(|k| k.0 * 10 >= total * 9)
            .map_or("mixed", |k| k.1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn input_kind_ignores_strays() {
        let on = |keyboard, pad| PressedOn {
            keyboard,
            pad,
            ..PressedOn::default()
        };
        assert_eq!(on(0, 0).name(), "");
        assert_eq!(on(1, 300).name(), "pad");
        assert_eq!(on(300, 0).name(), "keyboard");
        assert_eq!(on(150, 150).name(), "mixed");
    }

    #[test]
    fn wording_says_which_way() {
        let f = |verdict, lag_ms, drift_ms| Flagged {
            song: "P/S".into(),
            check: Check {
                verdict,
                lag_ms,
                drift_ms,
                fix: None,
            },
            hits: None,
        };
        assert_eq!(
            f(Verdict::Offset, 34.0, 0.0).describe(),
            "steps 34 ms early"
        );
        assert_eq!(
            f(Verdict::Offset, -51.0, 0.0).describe(),
            "steps 51 ms late"
        );
        assert_eq!(
            f(Verdict::Tempo, 20.0, 60.0).describe(),
            "tempo slightly off: steps 10 ms late at the start, 50 ms early at the end"
        );
    }
}
