//! Quiet music on the pickers (`settings.audio.launcher_music_volume`): the
//! last song played, from its preview part to its end, then random ones, all
//! of them marked as having no lyrics (docs/SPEC.md "Lyrics and menu music"):
//! with none in the library it stays quiet. The visualizer behind the pickers reacts to it.

use std::path::PathBuf;

use stepcraft_audio::{PreviewConfig, PreviewLoad, PreviewStatus};

use crate::app::Ctx;
use crate::library::{MenuPick, SongMeta};

/// At most this much of a song is decoded, seconds.
const MAX: f64 = 300.0;
const FADE_IN: f64 = 1.2;
const FADE_OUT: f64 = 3.0;
/// Look for a song this often while there is none.
const RETRY: f64 = 1.0;

/// The part of a song that plays, seconds.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Part {
    /// Where the decoded window starts in the song.
    window: f64,
    /// Where playing starts inside the window, and for how long.
    start: f64,
    length: f64,
}

/// From the song's preview part to its end, within [`MAX`].
fn part(sample_start: f64, song_length: f64) -> Part {
    let sample = sample_start.max(0.0);
    let window = if sample < MAX - 30.0 { 0.0 } else { sample };
    // A bit past the last note; a song whose sample is near its end (or
    // whose length isn't known) still gets a while.
    let end = (song_length + 2.0).clamp(sample + 20.0, window + MAX);
    Part {
        window,
        start: sample - window,
        length: end - sample,
    }
}

#[derive(Default)]
pub struct Music {
    load: Option<PreviewLoad>,
    playing: bool,
    /// The first song was picked: random ones follow.
    begun: bool,
    /// When to pick the next song.
    next_at: f64,
}

impl Music {
    pub fn update(&mut self, ctx: &mut Ctx) {
        let volume = ctx.store.machine().audio.launcher_music_volume.min(100);
        if volume == 0 {
            self.stop(ctx);
            return;
        }
        if let Some(load) = self.load.as_mut() {
            if load.poll(&ctx.audio) == PreviewStatus::Done {
                self.load = None;
            }
        }
        if ctx.now < self.next_at {
            return;
        }
        self.next_at = ctx.now + RETRY;
        let Some((path, p)) = self.pick(ctx) else {
            return;
        };
        self.begun = true;
        self.playing = true;
        self.next_at = ctx.now + p.length + 1.0;
        self.load = Some(ctx.audio.start_preview(
            path,
            p.window,
            MAX,
            PreviewConfig {
                start: p.start,
                length: Some(p.length),
                fade_in: FADE_IN,
                fade_out: FADE_OUT,
                looping: false,
                volume: f32::from(volume) / 100.0,
                ..PreviewConfig::default()
            },
        ));
    }

    /// The last song played, else (and from then on) any song; never one that
    /// has lyrics or might.
    fn pick(&self, ctx: &mut Ctx) -> Option<(PathBuf, Part)> {
        let random = ctx.random();
        let usable = |s: &&SongMeta| {
            MenuPick::Instrumental.allows(s.lyrics)
                && s.music.is_some()
                && !ctx.broken_audio.contains(&s.summary.id)
        };
        let songs = &ctx.library.songs;
        let last = || {
            ctx.store
                .profile()
                .recently_played(10)
                .into_iter()
                .find_map(|id| songs.iter().filter(usable).find(|s| s.summary.id == id))
        };
        let any = || {
            let n = songs.iter().filter(usable).count();
            (n > 0)
                .then(|| {
                    songs
                        .iter()
                        .filter(usable)
                        .nth((random % n as u64) as usize)
                })
                .flatten()
        };
        let song = if self.begun { None } else { last() }.or_else(any)?;
        log::debug!("menu music: {}", song.summary.id);
        Some((song.music.clone()?, part(song.sample_start, song.length)))
    }

    pub fn stop(&mut self, ctx: &Ctx) {
        self.load = None;
        self.next_at = 0.0;
        if std::mem::take(&mut self.playing) {
            ctx.audio.stop_preview(0.4);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plays_from_the_sample_to_the_end() {
        let p = part(60.0, 120.0);
        assert_eq!((p.window, p.start, p.length), (0.0, 60.0, 62.0));
        // Unknown length, or a sample near the end: at least 20 s.
        assert_eq!(part(100.0, 0.0).length, 20.0);
        // A long mix: only the decoded five minutes.
        let p = part(400.0, 3000.0);
        assert_eq!((p.window, p.start, p.length), (400.0, 0.0, 300.0));
        assert_eq!(part(10.0, 3000.0).length, 290.0);
    }
}
