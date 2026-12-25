//! Menu sounds: a light click when moving, a thunk on select, a softer sound
//! on back / exit. Stock CC0 files in `assets/sounds` (Kenney's Interface
//! Sounds, see its CREDITS.md): `move.ogg`, `select.ogg`, `back.ogg`. A file
//! of the same name in `<config>/Sounds` (OGG, MP3, FLAC or WAV under the
//! same stem) replaces the shipped one. A missing file is simply silent.
//!
//! Menus only: the song and the pause screen never make these sounds (the
//! app routes no menu input there, see [`menu_sound_for`]). The one sound
//! a song makes is [`UiSound::Mine`], the explosion when a mine is hit
//! (`mine.ogg`, qubodup's Synthesized Explosion, CC0). Each one plays to its end,
//! over the song and over other mines.

use std::path::PathBuf;
use std::sync::Arc;

use stepcraft_audio::{AudioEngine, Sound};
use stepcraft_config::bindings::Action;

/// Which menu sound.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UiSound {
    /// Light click: cursor, song, difficulty or group moved.
    Move,
    /// Thunk: something picked (Start, a click).
    Select,
    /// Back / exit.
    Back,
    /// A mine was hit (in a song).
    Mine,
}

impl UiSound {
    const ALL: [UiSound; 4] = [UiSound::Move, UiSound::Select, UiSound::Back, UiSound::Mine];

    fn file(self) -> &'static str {
        match self {
            UiSound::Move => "move.ogg",
            UiSound::Select => "select.ogg",
            UiSound::Back => "back.ogg",
            UiSound::Mine => "mine.ogg",
        }
    }

    /// Relative loudness. The move tick is only 22 ms long, so it plays at
    /// full gain to be heard at all (on the launcher it is often the only
    /// sound); the select thunk and back carry more on their own.
    fn gain(self) -> f32 {
        match self {
            UiSound::Move => 1.0,
            UiSound::Select => 0.7,
            UiSound::Back => 0.8,
            UiSound::Mine => 1.0,
        }
    }
}

/// Moves closer together than this play one click (the scroll wheel and
/// spinner rip through the wheel; a click per row would buzz).
const MOVE_GAP: f64 = 0.035;

/// The decoded menu sounds at the output's sample rate.
pub struct UiSounds {
    /// `<config>/Sounds`: the player's own replacements.
    user_dir: Option<PathBuf>,
    rate: u32,
    sounds: [Option<Arc<Sound>>; 4],
    last_move: f64,
}

impl UiSounds {
    /// Nothing loaded yet (loads on first use). `user_dir` holds the
    /// player's replacements (`<config>/Sounds`).
    pub fn empty(user_dir: Option<PathBuf>) -> Self {
        UiSounds {
            user_dir,
            rate: 0,
            sounds: [None, None, None, None],
            last_move: f64::NEG_INFINITY,
        }
    }

    fn ensure(&mut self, rate: u32) {
        if self.rate == rate {
            return;
        }
        self.rate = rate;
        let dir = sounds_dir();
        for (i, s) in UiSound::ALL.iter().enumerate() {
            let user = self.user_dir.as_ref().and_then(|d| user_file(d, s.file()));
            let path = user.or_else(|| dir.as_ref().map(|d| d.join(s.file())));
            self.sounds[i] = path.and_then(|path| match Sound::decode_file(&path, rate) {
                Ok(sound) => Some(Arc::new(sound)),
                Err(e) => {
                    log::warn!("menu sound {}: {e}", path.display());
                    None
                }
            });
        }
        if dir.is_none() {
            log::warn!("menu sounds: no assets/sounds folder found");
        }
    }

    /// Decodes the sounds now, so the first click on the launcher is not
    /// late (they otherwise load on first use).
    pub fn preload(&mut self, audio: &AudioEngine) {
        self.ensure(audio.sample_rate());
    }

    /// Plays `sound` at `volume_pct` (0 = off).
    pub fn play(&mut self, audio: &AudioEngine, sound: UiSound, volume_pct: u8, now: f64) {
        if volume_pct == 0 {
            return;
        }
        if sound == UiSound::Move {
            if now - self.last_move < MOVE_GAP {
                return;
            }
            self.last_move = now;
        }
        self.ensure(audio.sample_rate());
        let i = UiSound::ALL.iter().position(|s| *s == sound).unwrap_or(0);
        if let Some(s) = &self.sounds[i] {
            audio.play_sfx(s, f32::from(volume_pct.min(100)) / 100.0 * sound.gain());
        }
    }
}

/// The player's replacement for `file` (any audio extension), if any.
fn user_file(dir: &std::path::Path, file: &str) -> Option<PathBuf> {
    let stem = std::path::Path::new(file).file_stem()?;
    ["ogg", "opus", "mp3", "flac", "wav"]
        .iter()
        .map(|ext| dir.join(stem).with_extension(ext))
        .find(|p| p.is_file())
}

/// The `assets/sounds` folder, if shipped.
fn sounds_dir() -> Option<PathBuf> {
    crate::assets::asset_dirs()
        .into_iter()
        .map(|d| d.join("sounds"))
        .find(|d| d.is_dir())
}

/// The menu sound a pressed menu action makes, if any.
pub fn menu_sound_for(action: Action) -> Option<UiSound> {
    use Action::*;
    match action {
        Up | Down | Left | Right | PrevGroup | NextGroup | RangeUp | RangeDown | ToggleFilter
        | Random => Some(UiSound::Move),
        Start | Search | Favorite => Some(UiSound::Select),
        Back => Some(UiSound::Back),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn actions_map_to_the_click_family() {
        assert_eq!(menu_sound_for(Action::Down), Some(UiSound::Move));
        assert_eq!(menu_sound_for(Action::NextGroup), Some(UiSound::Move));
        assert_eq!(menu_sound_for(Action::Start), Some(UiSound::Select));
        assert_eq!(menu_sound_for(Action::Back), Some(UiSound::Back));
    }

    #[test]
    fn fast_moves_collapse_into_one_click() {
        let audio = AudioEngine::null(48_000);
        let mut s = UiSounds::empty(None);
        s.play(&audio, UiSound::Move, 80, 1.0);
        assert_eq!(s.last_move, 1.0);
        s.play(&audio, UiSound::Move, 80, 1.01);
        assert_eq!(s.last_move, 1.0, "within the gap: no second click");
        s.play(&audio, UiSound::Move, 80, 1.05);
        assert_eq!(s.last_move, 1.05);
        s.play(&audio, UiSound::Move, 0, 2.0);
        assert_eq!(s.last_move, 1.05, "volume 0 is off");
    }

    #[test]
    fn shipped_sounds_decode() {
        let Some(dir) = sounds_dir() else {
            panic!("assets/sounds missing");
        };
        for s in UiSound::ALL {
            let sound = Sound::decode_file(dir.join(s.file()), 48_000).expect("decodes");
            // Menu clicks stay short; the explosion rings out (Lee, Dec 23:
            // "too short" when cut at 0.32 s).
            let ok = match s {
                UiSound::Mine => 1.0..1.5,
                _ => 0.0..1.0,
            };
            assert!(ok.contains(&sound.duration()), "{s:?}");
        }
    }
}
