//! What each skill play looked like up close: its moments (a few seconds
//! each) and how its patterns went at each speed. The skill rating and the
//! player's abilities learn from these.
//!
//! They are measured from the play log and kept beside `profile.toml` in
//! `skill-moments.json`, not in it: the file can be deleted at any time (the
//! game measures the plays again from the log), and `profile.toml` stays
//! readable by older versions. In memory each [`crate::SkillPlay`] carries its own.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::fsutil::atomic_write;
use crate::{ConfigError, Profile, Result};

/// The file's name in the config directory.
pub const FILE: &str = "skill-moments.json";
/// Bumped when plays have to be measured again.
pub const VERSION: u32 = 1;

/// A few seconds of a play. Stored as `[level, accuracy, rows]`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Moment(
    /// How hard it was: the rating of a chart that is like this throughout.
    pub f32,
    /// Accuracy 0-1, the song's steady offset taken out.
    pub f32,
    /// Rows (a jump is one).
    pub u16,
);

/// How the steps of one ability went at one speed. Stored as an array.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Tally(
    /// The ability (`stepcraft_gameplay::abilities::Ability::ALL` order).
    pub u8,
    /// The speed step (`stepcraft_gameplay::abilities::speed_of`).
    pub i8,
    /// Rows, and how many of them were Boo or missed.
    pub u16,
    pub u16,
    /// Rows hit, and the sum of their squared offsets (ms²).
    pub u16,
    pub f32,
);

/// One play up close.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Moments {
    pub moments: Vec<Moment>,
    pub tallies: Vec<Tally>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct Saved {
    version: u32,
    /// Player profile -> play (Unix seconds) -> its moments.
    players: BTreeMap<String, BTreeMap<u64, Arc<Moments>>>,
}

pub fn path(dir: &Path) -> PathBuf {
    dir.join(FILE)
}

fn load(dir: &Path) -> Option<Saved> {
    let bytes = std::fs::read(path(dir)).ok()?;
    let saved: Saved = serde_json::from_slice(&bytes).ok()?;
    (saved.version == VERSION).then_some(saved)
}

/// Whether there is a file of this version.
pub fn saved(dir: &Path) -> bool {
    load(dir).is_some()
}

/// Gives every skill play in `profile` its saved moments.
pub fn attach(dir: &Path, profile: &mut Profile) {
    let Some(saved) = load(dir) else {
        return;
    };
    for (name, d) in &mut profile.players {
        let Some(of) = saved.players.get(name) else {
            continue;
        };
        for s in &mut d.skill {
            s.moments = of.get(&s.at).cloned();
        }
    }
}

/// Writes the moments of every skill play in `profile`.
pub fn save(dir: &Path, profile: &Profile) -> Result<()> {
    let players = profile
        .players
        .iter()
        .map(|(name, d)| {
            let of = d
                .skill
                .iter()
                .filter_map(|s| Some((s.at, s.moments.clone()?)))
                .collect();
            (name.clone(), of)
        })
        .filter(|(_, of): &(String, BTreeMap<_, _>)| !of.is_empty())
        .collect();
    let path = path(dir);
    let text = serde_json::to_vec(&Saved {
        version: VERSION,
        players,
    })
    .map_err(|e| ConfigError::Parse {
        path: path.clone(),
        message: e.to_string(),
    })?;
    atomic_write(&path, &text)
}
