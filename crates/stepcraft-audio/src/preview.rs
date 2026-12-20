//! Song-wheel previews that start quickly.
//!
//! A preview plays a long window of a song (up to five minutes, looping
//! the whole song), and decoding plus resampling that much takes around a
//! second. So [`PreviewLoad`] works in two steps on one background thread:
//! a short clip from where playback starts, heard within about a tenth of a
//! second, then the whole window, which the mixer splices in at the same
//! moment with a 10 ms crossfade. Dropping the load stops the second step.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::sync::Arc;
use std::thread;

use crate::engine::AudioEngine;
use crate::error::Result;
use crate::mixer::PreviewConfig;
use crate::sound::Sound;

/// Length of the quick first clip, seconds. The whole window is normally
/// ready long before it runs out.
pub const QUICK_CLIP: f64 = 20.0;

enum Stage {
    Quick(Result<Arc<Sound>>),
    /// The whole window, and where the quick clip's first frame sits in it
    /// (seconds).
    Full(Result<Sound>, f64),
}

/// Frames either side of the expected splice point searched for the best
/// match. Seeking and decoding from the top can disagree by an encoder delay
/// (about 25 ms for MP3) or a codec's first block.
const ALIGN_SEARCH: i64 = 4096;
/// Frames compared at each candidate lag.
const ALIGN_SPAN: usize = 2048;

/// Where a [`PreviewLoad`] has got to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PreviewStatus {
    /// Nothing is sounding yet.
    Loading,
    /// The quick clip is playing; the whole window is still decoding.
    Playing,
    /// Finished: the whole window is playing, or loading failed (logged).
    Done,
}

/// A preview being loaded in two steps; see the module docs. Call
/// [`poll`](Self::poll) every frame.
pub struct PreviewLoad {
    rx: Receiver<Stage>,
    cancel: Arc<AtomicBool>,
    config: PreviewConfig,
    path: PathBuf,
    playing: bool,
    done: bool,
}

impl PreviewLoad {
    pub(crate) fn start(
        path: PathBuf,
        sample_rate: u32,
        window_start: f64,
        window_len: f64,
        config: PreviewConfig,
    ) -> Self {
        let (tx, rx) = mpsc::channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let stop = cancel.clone();
        let p = path.clone();
        let from = config.start.max(0.0);
        let spawn = thread::Builder::new()
            .name("stepcraft-preview-decode".into())
            .spawn(move || {
                let quick_len = (window_len - from).clamp(0.0, QUICK_CLIP);
                let quick =
                    Sound::decode_range(&p, sample_rate, window_start + from, Some(quick_len))
                        .map(Arc::new);
                let clip = quick.as_ref().ok().cloned();
                if tx.send(Stage::Quick(quick)).is_err() || stop.load(Ordering::Relaxed) {
                    return;
                }
                if let Some(full) = decode_window(&p, sample_rate, window_start, window_len, &stop)
                {
                    let expected = (from * sample_rate as f64).round() as i64;
                    let at = match (&clip, &full) {
                        (Some(c), Ok(f)) => align(c, f, expected),
                        _ => expected,
                    };
                    let _ = tx.send(Stage::Full(full, at as f64 / sample_rate.max(1) as f64));
                }
            });
        if let Err(e) = spawn {
            log::error!("cannot spawn preview decoder thread: {e}");
        }
        Self {
            rx,
            cancel,
            config,
            path,
            playing: false,
            done: false,
        }
    }

    /// The file being previewed.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Hand whatever has finished decoding to `engine` and say where things
    /// stand. The quick clip plays with `config`'s fades and volume from its
    /// own start; the whole window then carries on from the same moment
    /// with `config` in full (region, loop, fades).
    pub fn poll(&mut self, engine: &AudioEngine) -> PreviewStatus {
        while !self.done {
            match self.rx.try_recv() {
                Ok(Stage::Quick(Ok(sound))) if sound.frames() > 0 => {
                    let quick = PreviewConfig {
                        start: 0.0,
                        length: None,
                        looping: false,
                        loop_start: None,
                        ..self.config
                    };
                    engine.play_preview(sound, quick);
                    self.playing = true;
                }
                // An empty or failed clip (a start past the end, say): wait
                // for the whole window, which plays from its own start.
                Ok(Stage::Quick(r)) => {
                    if let Err(e) = r {
                        log::debug!("preview clip of {}: {e}", self.path.display());
                    }
                }
                Ok(Stage::Full(Ok(sound), offset)) => {
                    let sound = Arc::new(sound);
                    if self.playing {
                        engine.continue_preview(sound, offset, self.config);
                    } else {
                        engine.play_preview(sound, self.config);
                        self.playing = true;
                    }
                    self.done = true;
                }
                Ok(Stage::Full(Err(e), _)) => {
                    log::warn!("preview of {}: {e}", self.path.display());
                    self.done = true;
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => self.done = true,
            }
        }
        match (self.done, self.playing) {
            (true, _) => PreviewStatus::Done,
            (false, true) => PreviewStatus::Playing,
            (false, false) => PreviewStatus::Loading,
        }
    }

    /// Something has been handed to the engine.
    pub fn started(&self) -> bool {
        self.playing
    }
}

impl Drop for PreviewLoad {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

/// Decode and resample the window, giving up (`None`) once `stop` is set.
fn decode_window(
    path: &Path,
    sample_rate: u32,
    start: f64,
    length: f64,
    stop: &AtomicBool,
) -> Option<Result<Sound>> {
    let raw = crate::sound::decode_raw(path, start.max(0.0), Some(length));
    if stop.load(Ordering::Relaxed) {
        return None;
    }
    Some(
        raw.map(|(data, channels, rate)| {
            Sound::from_interleaved(&data, channels, rate, sample_rate)
        }),
    )
}

/// The frame of `full` that lines up with `clip`'s first frame, searched
/// within [`ALIGN_SEARCH`] of `expected` (kept for a silent or short clip).
fn align(clip: &Sound, full: &Sound, expected: i64) -> i64 {
    // Compare a stretch about a second in, past the clip's fade-in.
    let at = (clip.sample_rate() as usize).min(clip.frames().saturating_sub(ALIGN_SPAN));
    if clip.frames() < at + ALIGN_SPAN {
        return expected;
    }
    let mono = |s: &Sound, i: i64| {
        let (l, r) = s.frame(i);
        l + r
    };
    let reference: Vec<f32> = (0..ALIGN_SPAN)
        .map(|i| mono(clip, (at + i) as i64))
        .collect();
    let energy: f32 = reference.iter().map(|x| x * x).sum();
    if energy < 1e-4 {
        return expected;
    }
    let mut best = (expected, f32::MAX);
    for lag in -ALIGN_SEARCH..=ALIGN_SEARCH {
        let base = expected + at as i64 + lag;
        if base < 0 || base as usize + ALIGN_SPAN > full.frames() {
            continue;
        }
        let mut err = 0.0f32;
        for (i, r) in reference.iter().enumerate() {
            let d = r - mono(full, base + i as i64);
            err += d * d;
            if err >= best.1 {
                break;
            }
        }
        if err < best.1 {
            best = (expected + lag, err);
        }
    }
    best.0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn noise(frames: usize, seed: u32) -> Vec<f32> {
        let mut x = seed;
        (0..frames * 2)
            .map(|_| {
                x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                (x >> 8) as f32 / (1u32 << 24) as f32 - 0.5
            })
            .collect()
    }

    #[test]
    fn align_finds_a_clip_that_starts_off_its_expected_frame() {
        let full = Sound::from_stereo(noise(48_000 * 4, 7), 48_000);
        // The clip really starts 1,203 frames before where it was asked for.
        let asked = 60_000i64;
        let real = (asked - 1_203) as usize;
        let clip = Sound::from_stereo(
            full.samples()[real * 2..(real + 96_000) * 2].to_vec(),
            48_000,
        );
        assert_eq!(align(&clip, &full, asked), real as i64);
    }

    #[test]
    fn align_keeps_the_expected_frame_for_silence() {
        let full = Sound::from_stereo(vec![0.0; 48_000 * 8], 48_000);
        let clip = Sound::from_stereo(vec![0.0; 96_000 * 2], 48_000);
        assert_eq!(align(&clip, &full, 1234), 1234);
    }
}
