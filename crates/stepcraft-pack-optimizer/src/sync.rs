//! Measuring how far a re-encoded song has drifted from the original, so the
//! chart's `#OFFSET` can be corrected.
//!
//! Charts were synced by ear against how StepMania played the original file.
//! StepMania's MP3 reader (libmad) does not trim the encoder and decoder delay
//! that LAME records for gapless playback, and it plays the frame that holds a
//! CBR "Info" tag as 1152 samples of silence. FFmpeg trims all of that, and
//! Opus files carry their own pre-skip, so converting an MP3 moves the music
//! earlier by roughly 25 to 50 ms. Rather than trusting header arithmetic, we
//! decode both files, line them up by cross-correlation and measure the shift.

use std::path::Path;

use anyhow::{bail, Result};

use crate::ffmpeg::Ffmpeg;

/// Sample rate used for the comparison.
const RATE: u32 = 48_000;
/// Coarse search runs at RATE / DECIMATE.
const DECIMATE: usize = 12;
/// Largest shift we look for, in seconds.
const MAX_LAG_S: f64 = 0.25;
/// Length of the compared window, in seconds.
const WINDOW_S: f64 = 20.0;

/// How the original file is assumed to have been played when it was synced.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize, clap::ValueEnum,
)]
#[serde(rename_all = "kebab-case")]
pub enum Mp3Reference {
    /// As StepMania 5, ITGmania and OutFox play MP3s: no gapless trimming,
    /// and a CBR Info frame plays as silence.
    Stepmania,
    /// As a gapless-aware decoder plays them (FFmpeg, foobar2000).
    Gapless,
}

/// Result of comparing two decodes.
#[derive(Debug, Clone, Copy, serde::Serialize)]
pub struct Shift {
    /// How much later the music plays in the new file, in seconds.
    /// Negative means the new file plays earlier.
    pub lag_s: f64,
    /// Normalised correlation at the best lag, 0 to 1. Below about 0.6 the
    /// measurement should not be trusted.
    pub confidence: f64,
}

/// What kind of Xing/Info tag the first MP3 frame carries.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Mp3Tag {
    None,
    Xing,
    Info,
}

/// Looks at the first MPEG audio frame for a Xing (VBR) or Info (CBR) tag.
pub(crate) fn mp3_tag(data: &[u8]) -> Mp3Tag {
    let mut pos = 0usize;
    // Skip an ID3v2 tag.
    if data.len() > 10 && &data[..3] == b"ID3" {
        let size = data[6..10]
            .iter()
            .fold(0usize, |acc, b| (acc << 7) | (*b as usize & 0x7f));
        pos = 10 + size + if data[5] & 0x10 != 0 { 10 } else { 0 };
    }
    // Find the first frame sync.
    let end = data.len().min(pos + 64 * 1024);
    while pos + 4 < end {
        if data[pos] == 0xff && data[pos + 1] & 0xe0 == 0xe0 && data[pos + 1] & 0x06 != 0 {
            break;
        }
        pos += 1;
    }
    if pos + 4 >= end {
        return Mp3Tag::None;
    }
    let window = &data[pos..data.len().min(pos + 200)];
    let has = |tag: &[u8]| window.windows(4).any(|w| w == tag);
    if has(b"Xing") {
        Mp3Tag::Xing
    } else if has(b"Info") {
        Mp3Tag::Info
    } else {
        Mp3Tag::None
    }
}

/// Decodes up to `secs` seconds of a file to 48 kHz mono floats.
/// `raw_mp3` turns off FFmpeg's gapless trimming, which mirrors libmad.
fn decode(ff: &Ffmpeg, file: &Path, secs: f64, raw_mp3: bool) -> Result<Vec<f32>> {
    let mut args: Vec<std::ffi::OsString> = Vec::new();
    if raw_mp3 {
        args.extend(["-flags2".into(), "+skip_manual".into()]);
    }
    args.extend(["-i".into(), file.as_os_str().to_owned()]);
    args.extend(
        [
            "-t".to_string(),
            format!("{secs:.3}"),
            "-ac".into(),
            "1".into(),
            "-ar".into(),
            RATE.to_string(),
            "-f".into(),
            "f32le".into(),
            "pipe:1".into(),
        ]
        .map(Into::into),
    );
    let out = ff.run(args)?;
    Ok(out
        .stdout
        .chunks_exact(4)
        .map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]))
        .collect())
}

/// Decodes the original as the chart author would have heard it.
pub fn decode_reference(
    ff: &Ffmpeg,
    file: &Path,
    secs: f64,
    mp3: Mp3Reference,
) -> Result<Vec<f32>> {
    let is_mp3 = file
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("mp3"));
    if !is_mp3 || mp3 == Mp3Reference::Gapless {
        return decode(ff, file, secs, false);
    }
    let mut pcm = decode(ff, file, secs, true)?;
    if mp3_tag(&std::fs::read(file)?) == Mp3Tag::Info {
        // The Info frame is 1152 samples at the file's own rate, so it is
        // inserted at that rate's length when expressed at 48 kHz.
        let src_rate = probe_rate(ff, file).unwrap_or(44_100);
        let silence = (1152.0 * RATE as f64 / src_rate as f64).round() as usize;
        let mut padded = vec![0.0; silence];
        padded.append(&mut pcm);
        pcm = padded;
    }
    Ok(pcm)
}

fn probe_rate(ff: &Ffmpeg, file: &Path) -> Result<u32> {
    let out = crate::ffmpeg::command(&ff.ffprobe)
        .args([
            "-v",
            "error",
            "-select_streams",
            "a:0",
            "-show_entries",
            "stream=sample_rate",
            "-of",
            "csv=p=0",
        ])
        .arg(file)
        .output()?;
    Ok(String::from_utf8_lossy(&out.stdout).trim().parse()?)
}

/// Measures how much later the music in `new` plays than in `original`.
pub fn measure(
    ff: &Ffmpeg,
    original: &Path,
    new: &Path,
    duration: Option<f64>,
    mp3: Mp3Reference,
) -> Result<Shift> {
    // Compare a window from about a third of the way in, where there is
    // nearly always music, and decode just enough to cover it.
    let dur = duration.unwrap_or(90.0);
    let start = (dur * 0.3).clamp(0.0, (dur - WINDOW_S - 1.0).max(0.0));
    let secs = start + WINDOW_S + 2.0 * MAX_LAG_S + 0.5;
    let a = decode_reference(ff, original, secs, mp3)?;
    let b = decode(ff, new, secs, false)?;
    let start = (start * RATE as f64) as usize;
    shift_between(&a, &b, start)
}

/// Finds the shift of `b` relative to `a` around sample `start`.
pub fn shift_between(a: &[f32], b: &[f32], start: usize) -> Result<Shift> {
    let max_lag = (MAX_LAG_S * RATE as f64) as usize;
    let win = (WINDOW_S * RATE as f64) as usize;
    let usable = a.len().min(b.len()).saturating_sub(max_lag);
    let start = start
        .max(max_lag)
        .min(usable.saturating_sub(win.min(usable)));
    let win = win.min(usable.saturating_sub(start));
    if win < RATE as usize {
        bail!("song too short to measure sync");
    }

    // Coarse pass on box-filtered, decimated signals.
    let down = |x: &[f32]| -> Vec<f32> {
        x.chunks(DECIMATE)
            .map(|c| c.iter().sum::<f32>() / c.len() as f32)
            .collect()
    };
    let (ad, bd) = (down(a), down(b));
    let (s, w, m) = (start / DECIMATE, win / DECIMATE, max_lag / DECIMATE);
    let mut best = (0isize, f64::MIN);
    for lag in -(m as isize)..=(m as isize) {
        let c = corr(&ad, &bd, s, w, lag);
        if c > best.1 {
            best = (lag, c);
        }
    }

    // Fine pass at the full rate around the coarse peak.
    let centre = best.0 * DECIMATE as isize;
    let span = DECIMATE as isize * 2;
    let fine_win = win.min(5 * RATE as usize);
    let mut scores = Vec::new();
    for lag in (centre - span)..=(centre + span) {
        if lag.unsigned_abs() > max_lag {
            continue;
        }
        scores.push((lag, corr(a, b, start, fine_win, lag)));
    }
    let (i, &(lag, peak)) = scores
        .iter()
        .enumerate()
        .max_by(|x, y| x.1 .1.total_cmp(&y.1 .1))
        .expect("non-empty search");
    // Parabolic interpolation for a sub-sample estimate.
    let mut frac = 0.0;
    if i > 0 && i + 1 < scores.len() {
        let (l, r) = (scores[i - 1].1, scores[i + 1].1);
        let denom = l - 2.0 * peak + r;
        if denom.abs() > f64::EPSILON {
            frac = (0.5 * (l - r) / denom).clamp(-0.5, 0.5);
        }
    }
    let ea: f64 = a[start..start + fine_win]
        .iter()
        .map(|v| (*v as f64).powi(2))
        .sum();
    let lag_start = (start as isize + lag) as usize;
    let eb: f64 = b[lag_start..lag_start + fine_win]
        .iter()
        .map(|v| (*v as f64).powi(2))
        .sum();
    let confidence = if ea > 0.0 && eb > 0.0 {
        (peak / (ea * eb).sqrt()).clamp(0.0, 1.0)
    } else {
        0.0
    };
    Ok(Shift {
        lag_s: (lag as f64 + frac) / RATE as f64,
        confidence,
    })
}

/// Correlation of `a[start..start+len]` with `b` shifted by `lag`.
fn corr(a: &[f32], b: &[f32], start: usize, len: usize, lag: isize) -> f64 {
    let bs = start as isize + lag;
    if bs < 0 || bs as usize + len > b.len() || start + len > a.len() {
        return f64::MIN;
    }
    let (x, y) = (&a[start..start + len], &b[bs as usize..bs as usize + len]);
    // Accumulate in f32 lanes for speed, then sum in f64.
    let mut acc = [0f32; 8];
    let mut cx = x.chunks_exact(8);
    let mut cy = y.chunks_exact(8);
    for (p, q) in (&mut cx).zip(&mut cy) {
        for k in 0..8 {
            acc[k] += p[k] * q[k];
        }
    }
    let tail: f32 = cx
        .remainder()
        .iter()
        .zip(cy.remainder())
        .map(|(p, q)| p * q)
        .sum();
    acc.iter().map(|v| *v as f64).sum::<f64>() + tail as f64
}

#[cfg(test)]
mod tests {
    use super::*;

    fn noise(n: usize, seed: u32) -> Vec<f32> {
        let mut s = seed;
        (0..n)
            .map(|_| {
                s = s.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                (s >> 8) as f32 / (1u32 << 24) as f32 - 0.5
            })
            .collect()
    }

    #[test]
    fn finds_known_shift() {
        let a = noise(RATE as usize * 40, 7);
        for shift in [-1105isize, -37, 0, 52, 2257] {
            let b: Vec<f32> = if shift >= 0 {
                let mut v = vec![0.0; shift as usize];
                v.extend_from_slice(&a);
                v
            } else {
                a[(-shift) as usize..].to_vec()
            };
            let s = shift_between(&a, &b, RATE as usize * 10).unwrap();
            let got = s.lag_s * RATE as f64;
            assert!(
                (got - shift as f64).abs() < 0.6,
                "shift {shift} measured {got}"
            );
            assert!(s.confidence > 0.99);
        }
    }

    #[test]
    fn detects_mp3_tags() {
        let mut cbr = vec![0u8; 400];
        cbr[100] = 0xff;
        cbr[101] = 0xfb;
        cbr[140..144].copy_from_slice(b"Info");
        assert_eq!(mp3_tag(&cbr), Mp3Tag::Info);
        cbr[140..144].copy_from_slice(b"Xing");
        assert_eq!(mp3_tag(&cbr), Mp3Tag::Xing);
        cbr[140..144].copy_from_slice(b"abcd");
        assert_eq!(mp3_tag(&cbr), Mp3Tag::None);
    }
}
