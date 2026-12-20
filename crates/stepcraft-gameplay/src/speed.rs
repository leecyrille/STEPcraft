//! Speed mods and note scroll positions.
//!
//! Positions are in "beat spacings": 1.0 is the distance between two beats at
//! 1X (StepMania's `ARROW_SPACING`, 64 px at 480p). Positive values are
//! notes still to come; the renderer multiplies by its arrow spacing.

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};
use stepcraft_chart::{SongPosition, TimingData};

/// A scroll speed.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub enum SpeedMod {
    /// Beat-based multiplier in 0.25 steps (`1X`, `1.5X`). Follows BPM
    /// changes and stops.
    X(f32),
    /// Constant speed: notes scroll as if the song were always this many BPM
    /// at 1X (`C450`). Time-based; ignores BPM changes and stops.
    C(f32),
    /// Max speed (`M500`): an X multiplier picked per song so its fastest
    /// BPM scrolls at this many BPM. Turn it into that X with
    /// [`SpeedMod::for_song`] before placing notes.
    M(f32),
}

impl Default for SpeedMod {
    fn default() -> Self {
        SpeedMod::X(1.0)
    }
}

/// Why a speed mod string was rejected.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SpeedModError {
    #[error("speed mod {0:?} is not like \"1.5x\" or \"C450\"")]
    Syntax(String),
    #[error("speed mod {0:?} must be greater than zero")]
    NotPositive(String),
    #[error("x speed mod {0:?} must be a multiple of 0.25")]
    NotQuarterStep(String),
}

impl FromStr for SpeedMod {
    type Err = SpeedModError;

    /// Accepts `C450`, `c450`, `1X`, `1.5x`, `x2` (surrounding spaces ignored).
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let t = s.trim().to_ascii_lowercase();
        let syntax = || SpeedModError::Syntax(s.to_string());
        let num = |n: &str| -> Result<f32, SpeedModError> {
            let v: f32 = n.trim().parse().map_err(|_| syntax())?;
            if !v.is_finite() {
                return Err(syntax());
            }
            if v <= 0.0 {
                return Err(SpeedModError::NotPositive(s.to_string()));
            }
            Ok(v)
        };
        if let Some(rest) = t.strip_prefix('c') {
            return Ok(SpeedMod::C(num(rest)?));
        }
        if let Some(rest) = t.strip_prefix('m') {
            return Ok(SpeedMod::M(num(rest)?));
        }
        let rest = t
            .strip_suffix('x')
            .or_else(|| t.strip_prefix('x'))
            .ok_or_else(syntax)?;
        let v = num(rest)?;
        let quarters = v * 4.0;
        if (quarters - quarters.round()).abs() > 1e-4 {
            return Err(SpeedModError::NotQuarterStep(s.to_string()));
        }
        Ok(SpeedMod::X(quarters.round() / 4.0))
    }
}

impl fmt::Display for SpeedMod {
    /// `1X`, `1.5X`, `0.25X`, `C450`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            SpeedMod::X(x) => write!(f, "{x}X"),
            SpeedMod::C(c) => write!(f, "C{c}"),
            SpeedMod::M(m) => write!(f, "M{m}"),
        }
    }
}

impl TryFrom<String> for SpeedMod {
    type Error = SpeedModError;
    fn try_from(s: String) -> Result<Self, Self::Error> {
        s.parse()
    }
}

impl From<SpeedMod> for String {
    fn from(m: SpeedMod) -> Self {
        m.to_string()
    }
}

impl SpeedMod {
    /// The mod to place notes with in a song whose timing is `timing`: an
    /// M mod becomes the X that puts the fastest BPM at M (SM5's MMod; not
    /// rounded to 0.25). X and C are unchanged.
    pub fn for_song(self, timing: &TimingData) -> SpeedMod {
        match self {
            SpeedMod::M(m) => {
                let (_, hi) = timing.bpm_range();
                if hi.is_finite() && hi > 0.0 {
                    SpeedMod::X((f64::from(m) / hi) as f32)
                } else {
                    SpeedMod::X(1.0)
                }
            }
            s => s,
        }
    }

    /// [`for_song`](Self::for_song) at a music rate, so the arrows move as
    /// fast on screen as the mod says in real time (as in StepMania): a C mod
    /// becomes C / rate in song seconds, an M mod puts the fastest BPM
    /// heard (top BPM x rate) at M. X mods are unchanged (they follow the
    /// faster music).
    pub fn for_song_at_rate(self, timing: &TimingData, music_rate: f64) -> SpeedMod {
        let r = if music_rate.is_finite() && music_rate > 0.0 {
            music_rate
        } else {
            1.0
        };
        match self {
            SpeedMod::C(c) => SpeedMod::C((f64::from(c) / r) as f32),
            SpeedMod::M(m) => SpeedMod::M((f64::from(m) / r) as f32).for_song(timing),
            x => x,
        }
    }

    /// Scroll offset of a note from the receptor, given the song position
    /// computed once per frame ([`TimingData::position_at`]).
    ///
    /// X mods use beats (`(note_beat - now.beat) * x`), so notes freeze during
    /// stops and speed up with the BPM. C mods use seconds
    /// (`(note_time - now.time) * c / 60`).
    pub fn scroll_offset(self, note_beat: f64, note_time: f64, now: &SongPosition) -> f64 {
        match self {
            SpeedMod::X(x) => (note_beat - now.beat) * f64::from(x),
            SpeedMod::C(c) => (note_time - now.time) * f64::from(c) / 60.0,
            // Not resolved with `for_song`: read as if the top BPM were 150.
            SpeedMod::M(m) => (note_beat - now.beat) * f64::from(m) / 150.0,
        }
    }

    /// Effective on-screen BPM at a song BPM (`bpm * x`, or `c`).
    pub fn scroll_bpm(self, song_bpm: f64) -> f64 {
        match self {
            SpeedMod::X(x) => song_bpm * f64::from(x),
            SpeedMod::C(c) => f64::from(c),
            SpeedMod::M(m) => song_bpm * f64::from(m) / 150.0,
        }
    }
}

/// Convenience: [`SpeedMod::scroll_offset`] for a note on `note_beat` at song
/// time `now_time`. Prefer computing the [`SongPosition`] once per frame when
/// placing many notes.
pub fn scroll_offset(speed: SpeedMod, note_beat: f64, now_time: f64, timing: &TimingData) -> f64 {
    let now = timing.position_at(now_time);
    let note_time = match speed {
        SpeedMod::C(_) => timing.time_at_beat(note_beat),
        SpeedMod::X(_) | SpeedMod::M(_) => 0.0,
    };
    speed.scroll_offset(note_beat, note_time, &now)
}

#[cfg(test)]
mod tests {
    use super::*;
    use stepcraft_chart::{BeatValue, TimingSegments};

    #[test]
    fn parse_and_display() {
        assert_eq!("C450".parse(), Ok(SpeedMod::C(450.0)));
        assert_eq!(" c150 ".parse(), Ok(SpeedMod::C(150.0)));
        assert_eq!("1X".parse(), Ok(SpeedMod::X(1.0)));
        assert_eq!("1.5x".parse(), Ok(SpeedMod::X(1.5)));
        assert_eq!("x2".parse(), Ok(SpeedMod::X(2.0)));
        assert_eq!("0.25x".parse(), Ok(SpeedMod::X(0.25)));
        assert!(matches!(
            "1.3x".parse::<SpeedMod>(),
            Err(SpeedModError::NotQuarterStep(_))
        ));
        assert!(matches!(
            "C0".parse::<SpeedMod>(),
            Err(SpeedModError::NotPositive(_))
        ));
        assert!(matches!(
            "fast".parse::<SpeedMod>(),
            Err(SpeedModError::Syntax(_))
        ));
        assert!(matches!(
            "1.5".parse::<SpeedMod>(),
            Err(SpeedModError::Syntax(_))
        ));
        assert_eq!(SpeedMod::X(1.0).to_string(), "1X");
        assert_eq!(SpeedMod::X(1.25).to_string(), "1.25X");
        assert_eq!(SpeedMod::C(450.0).to_string(), "C450");
    }

    #[test]
    fn serde_as_string() {
        let json = serde_json::to_string(&SpeedMod::C(450.0)).unwrap();
        assert_eq!(json, "\"C450\"");
        let back: SpeedMod = serde_json::from_str("\"1.5x\"").unwrap();
        assert_eq!(back, SpeedMod::X(1.5));
        assert!(serde_json::from_str::<SpeedMod>("\"1.1x\"").is_err());
    }

    fn timing() -> TimingData {
        // 120 BPM, 240 from beat 4, 1 s stop at beat 8.
        TimingData::new(TimingSegments {
            bpms: vec![BeatValue::new(0.0, 120.0), BeatValue::new(4.0, 240.0)],
            stops: vec![BeatValue::new(8.0, 1.0)],
            ..Default::default()
        })
    }

    #[test]
    fn m_mod_puts_the_top_bpm_at_m() {
        let t = timing();
        assert_eq!("m500".parse(), Ok(SpeedMod::M(500.0)));
        assert_eq!(SpeedMod::M(500.0).to_string(), "M500");
        // Top BPM 240: M480 is 2X; X and C pass through.
        assert_eq!(SpeedMod::M(480.0).for_song(&t), SpeedMod::X(2.0));
        assert_eq!(SpeedMod::C(450.0).for_song(&t), SpeedMod::C(450.0));
        assert_eq!(SpeedMod::X(1.5).for_song(&t), SpeedMod::X(1.5));
    }

    #[test]
    fn mods_at_a_music_rate_keep_real_time_speed() {
        let t = timing();
        // 2x: C450 scrolls 225 per song second (450 per real second).
        assert_eq!(
            SpeedMod::C(450.0).for_song_at_rate(&t, 2.0),
            SpeedMod::C(225.0)
        );
        // Top BPM 240 heard as 480 at 2x: M480 is 1X.
        assert_eq!(
            SpeedMod::M(480.0).for_song_at_rate(&t, 2.0),
            SpeedMod::X(1.0)
        );
        assert_eq!(SpeedMod::X(1.5).for_song_at_rate(&t, 2.0), SpeedMod::X(1.5));
        assert_eq!(
            SpeedMod::C(450.0).for_song_at_rate(&t, 1.0),
            SpeedMod::C(450.0)
        );
    }

    #[test]
    fn x_mod_uses_beats() {
        let t = timing();
        assert!((scroll_offset(SpeedMod::X(2.0), 4.0, 0.0, &t) - 8.0).abs() < 1e-9);
        // During the stop (t = 3.0..4.0) notes don't move.
        let a = scroll_offset(SpeedMod::X(1.0), 9.0, 3.2, &t);
        let b = scroll_offset(SpeedMod::X(1.0), 9.0, 3.8, &t);
        assert!((a - 1.0).abs() < 1e-9 && (a - b).abs() < 1e-9);
    }

    #[test]
    fn c_mod_uses_time_and_ignores_bpm() {
        let t = timing();
        // C120: one beat-spacing per 0.5 s regardless of BPM.
        assert!((scroll_offset(SpeedMod::C(120.0), 4.0, 0.0, &t) - 4.0).abs() < 1e-9);
        // Beat 6 is at 2.5 s (240 BPM section): 2.5 s * 2 = 5.
        assert!((scroll_offset(SpeedMod::C(120.0), 6.0, 0.0, &t) - 5.0).abs() < 1e-9);
        // Notes keep moving through a stop.
        let a = scroll_offset(SpeedMod::C(120.0), 9.0, 3.2, &t);
        let b = scroll_offset(SpeedMod::C(120.0), 9.0, 3.8, &t);
        assert!((a - b - 1.2).abs() < 1e-9);
        assert_eq!(SpeedMod::C(450.0).scroll_bpm(200.0), 450.0);
        assert_eq!(SpeedMod::X(1.5).scroll_bpm(200.0), 300.0);
    }
}
