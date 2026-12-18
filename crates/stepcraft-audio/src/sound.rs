//! Decoded sounds and the background loader.
//!
//! Every [`Sound`] is stereo, `f32`, interleaved, at the output device's sample
//! rate, so the mixer never converts anything while playing.

use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::sync::Arc;
use std::thread;

use symphonia::core::codecs::audio::AudioDecoderOptions;
use symphonia::core::errors::Error as SymError;
use symphonia::core::formats::probe::Hint;
use symphonia::core::formats::{FormatOptions, SeekMode, SeekTo, TrackType};
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;
use symphonia::core::units::Time;

use crate::error::{AudioError, Result};
use crate::resample::resample_interleaved;

/// A fully decoded, stereo, interleaved `f32` sound at a fixed sample rate.
#[derive(Clone, Debug, PartialEq)]
pub struct Sound {
    samples: Vec<f32>,
    sample_rate: u32,
}

impl Sound {
    /// Wrap interleaved stereo samples. A trailing odd sample is dropped.
    pub fn from_stereo(mut samples: Vec<f32>, sample_rate: u32) -> Self {
        samples.truncate(samples.len() & !1);
        Self {
            samples,
            sample_rate,
        }
    }

    /// Build from interleaved samples with any channel count (mono is duplicated,
    /// more than two channels are folded down to stereo), resampled to `target_rate`.
    pub fn from_interleaved(samples: &[f32], channels: usize, rate: u32, target_rate: u32) -> Self {
        let stereo = to_stereo(samples, channels);
        let stereo = resample_interleaved(&stereo, 2, rate, target_rate);
        Self::from_stereo(stereo, target_rate)
    }

    /// Decode a whole file (OGG Vorbis, MP3, FLAC, WAV) at `target_rate`. Blocking.
    pub fn decode_file(path: impl AsRef<Path>, target_rate: u32) -> Result<Self> {
        Self::decode_range(path, target_rate, 0.0, None)
    }

    /// Decode `length` seconds starting at `start` seconds (song-wheel previews).
    /// `length: None` decodes to the end. Blocking.
    pub fn decode_range(
        path: impl AsRef<Path>,
        target_rate: u32,
        start: f64,
        length: Option<f64>,
    ) -> Result<Self> {
        let path = path.as_ref();
        let (data, channels, rate) = decode_raw(path, start.max(0.0), length)?;
        Ok(Self::from_interleaved(&data, channels, rate, target_rate))
    }

    /// Interleaved stereo samples.
    pub fn samples(&self) -> &[f32] {
        &self.samples
    }

    /// Sample rate in Hz.
    pub fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    /// Number of stereo frames.
    pub fn frames(&self) -> usize {
        self.samples.len() / 2
    }

    /// Length in seconds.
    pub fn duration(&self) -> f64 {
        self.frames() as f64 / self.sample_rate.max(1) as f64
    }

    /// The stereo frame at `index`, or silence outside the sound.
    #[inline]
    pub fn frame(&self, index: i64) -> (f32, f32) {
        if index < 0 {
            return (0.0, 0.0);
        }
        let i = index as usize * 2;
        match self.samples.get(i..i + 2) {
            Some(f) => (f[0], f[1]),
            None => (0.0, 0.0),
        }
    }
}

/// Fold any channel layout to interleaved stereo.
fn to_stereo(samples: &[f32], channels: usize) -> Vec<f32> {
    match channels {
        0 => Vec::new(),
        1 => samples.iter().flat_map(|&s| [s, s]).collect(),
        2 => samples.to_vec(),
        n => samples
            .chunks_exact(n)
            .flat_map(|f| {
                // Odd channels go left, even go right; centre-ish channels feed both.
                let (mut l, mut r) = (f[0], f[1]);
                for (i, s) in f.iter().enumerate().skip(2) {
                    if i % 2 == 0 {
                        l += s * 0.5;
                        r += s * 0.5;
                    } else {
                        l += s * 0.5;
                    }
                }
                [l, r]
            })
            .collect(),
    }
}

/// Decode to interleaved `f32` at the file's own rate. Returns (samples, channels, rate).
fn decode_raw(path: &Path, start: f64, length: Option<f64>) -> Result<(Vec<f32>, usize, u32)> {
    let err = |message: String| AudioError::Decode {
        path: path.to_path_buf(),
        message,
    };
    let file = File::open(path).map_err(|source| AudioError::Io {
        path: path.to_path_buf(),
        source,
    })?;
    let mss = MediaSourceStream::new(Box::new(file), Default::default());
    let mut hint = Hint::new();
    if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
        hint.with_extension(ext);
    }
    let mut format = symphonia::default::get_probe()
        .probe(
            &hint,
            mss,
            FormatOptions::default(),
            MetadataOptions::default(),
        )
        .map_err(|e| err(e.to_string()))?;
    let track = format
        .default_track(TrackType::Audio)
        .ok_or_else(|| err("no audio track".into()))?;
    let track_id = track.id;
    let time_base = track.time_base;
    let params = track
        .codec_params
        .as_ref()
        .and_then(|p| p.audio())
        .ok_or_else(|| err("no audio codec parameters".into()))?;
    let mut decoder = symphonia::default::get_codecs()
        .make_audio_decoder(params, &AudioDecoderOptions::default())
        .map_err(|e| err(e.to_string()))?;

    // Seek near the start for previews; fall back to decoding from 0 and skipping.
    if start > 0.0 {
        if let Some(time) = Time::try_from_secs_f64(start) {
            let _ = format.seek(
                SeekMode::Accurate,
                SeekTo::Time {
                    time,
                    track_id: Some(track_id),
                },
            );
            decoder.reset();
        }
    }

    let mut out: Vec<f32> = Vec::new();
    let mut scratch: Vec<f32> = Vec::new();
    let mut channels = 0usize;
    let mut rate = 0u32;
    // Number of frames still to drop before `start`, and frames still wanted.
    let mut skip: Option<u64> = None;
    let mut want: Option<u64> = None;

    loop {
        let packet = match format.next_packet() {
            Ok(Some(p)) => p,
            Ok(None) => break,
            Err(SymError::ResetRequired) => break,
            Err(SymError::IoError(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => break,
            Err(e) => return Err(err(e.to_string())),
        };
        if packet.track_id != track_id {
            continue;
        }
        let pts_secs = time_base
            .and_then(|tb| tb.calc_time(packet.pts))
            .map(|t| t.as_secs_f64());
        let buf = match decoder.decode(&packet) {
            Ok(b) => b,
            Err(SymError::DecodeError(_)) => continue, // skip a corrupt packet
            Err(e) => return Err(err(e.to_string())),
        };
        if channels == 0 {
            channels = buf.spec().channels().count().max(1);
            rate = buf.spec().rate();
            let frames_to_skip = |t: f64| ((start - t).max(0.0) * rate as f64).round() as u64;
            skip = Some(frames_to_skip(pts_secs.unwrap_or(0.0)));
            want = length.map(|l| (l.max(0.0) * rate as f64).round() as u64);
        }
        scratch.resize(buf.samples_interleaved(), 0.0);
        buf.copy_to_slice_interleaved(&mut scratch[..]);
        let mut frames = &scratch[..];
        if let Some(s) = skip.as_mut() {
            let n = (*s as usize).min(frames.len() / channels);
            frames = &frames[n * channels..];
            *s -= n as u64;
        }
        if let Some(w) = want.as_mut() {
            let n = (*w as usize).min(frames.len() / channels);
            frames = &frames[..n * channels];
            *w -= n as u64;
        }
        out.extend_from_slice(frames);
        if want == Some(0) {
            break;
        }
    }
    if channels == 0 {
        return Err(err("no audio decoded".into()));
    }
    Ok((out, channels, rate))
}

/// A sound being decoded on a background thread.
///
/// Created by [`load_async`]. Poll with [`LoadHandle::try_take`] each frame, or
/// block with [`LoadHandle::wait`].
#[derive(Debug)]
pub struct LoadHandle {
    rx: mpsc::Receiver<Result<Sound>>,
    path: PathBuf,
}

impl LoadHandle {
    /// The file being loaded.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// The finished sound if decoding is done, `None` while still working.
    /// After it returns `Some` once, later calls return `Some(Err(LoaderGone))`.
    pub fn try_take(&mut self) -> Option<Result<Arc<Sound>>> {
        match self.rx.try_recv() {
            Ok(r) => Some(r.map(Arc::new)),
            Err(mpsc::TryRecvError::Empty) => None,
            Err(mpsc::TryRecvError::Disconnected) => Some(Err(AudioError::LoaderGone)),
        }
    }

    /// Block until decoding is done.
    pub fn wait(self) -> Result<Arc<Sound>> {
        self.rx
            .recv()
            .map_err(|_| AudioError::LoaderGone)?
            .map(Arc::new)
    }
}

/// Decode a file (or a range of it, see [`Sound::decode_range`]) on a new
/// background thread, so the game never stalls while a song loads.
pub fn load_async(
    path: impl Into<PathBuf>,
    target_rate: u32,
    start: f64,
    length: Option<f64>,
) -> LoadHandle {
    let path = path.into();
    let (tx, rx) = mpsc::channel();
    let p = path.clone();
    let spawn = thread::Builder::new()
        .name("stepcraft-audio-decode".into())
        .spawn(move || {
            let _ = tx.send(Sound::decode_range(&p, target_rate, start, length));
        });
    if let Err(e) = spawn {
        log::error!("cannot spawn decoder thread: {e}");
    }
    LoadHandle { rx, path }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    /// Write a 16-bit PCM WAV file.
    pub(crate) fn write_wav(path: &Path, rate: u32, channels: u16, samples: &[i16]) {
        let data_len = (samples.len() * 2) as u32;
        let mut f = File::create(path).unwrap();
        let block = channels * 2;
        f.write_all(b"RIFF").unwrap();
        f.write_all(&(36 + data_len).to_le_bytes()).unwrap();
        f.write_all(b"WAVEfmt ").unwrap();
        f.write_all(&16u32.to_le_bytes()).unwrap();
        f.write_all(&1u16.to_le_bytes()).unwrap();
        f.write_all(&channels.to_le_bytes()).unwrap();
        f.write_all(&rate.to_le_bytes()).unwrap();
        f.write_all(&(rate * block as u32).to_le_bytes()).unwrap();
        f.write_all(&block.to_le_bytes()).unwrap();
        f.write_all(&16u16.to_le_bytes()).unwrap();
        f.write_all(b"data").unwrap();
        f.write_all(&data_len.to_le_bytes()).unwrap();
        for s in samples {
            f.write_all(&s.to_le_bytes()).unwrap();
        }
    }

    fn temp_path(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("stepcraft-audio-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir.join(name)
    }

    #[test]
    fn decodes_mono_wav_to_stereo() {
        let path = temp_path("mono.wav");
        // 0.5 s ramp at 22050 Hz mono.
        let samples: Vec<i16> = (0..11_025).map(|i| (i % 1000) as i16 * 16).collect();
        write_wav(&path, 22_050, 1, &samples);
        let sound = Sound::decode_file(&path, 22_050).unwrap();
        assert_eq!(sound.sample_rate(), 22_050);
        assert_eq!(sound.frames(), 11_025);
        let (l, r) = sound.frame(500);
        assert_eq!(l, r);
        assert!((l - 500.0 * 16.0 / 32768.0).abs() < 1e-4, "got {l}");
    }

    #[test]
    fn decodes_stereo_wav_with_resample() {
        let path = temp_path("stereo.wav");
        let mut samples = Vec::new();
        for _ in 0..44_100 {
            samples.push(8192i16);
            samples.push(-8192i16);
        }
        write_wav(&path, 44_100, 2, &samples);
        let sound = Sound::decode_file(&path, 48_000).unwrap();
        assert_eq!(sound.frames(), 48_000);
        assert!((sound.duration() - 1.0).abs() < 1e-6);
        let (l, r) = sound.frame(24_000);
        assert!(
            (l - 0.25).abs() < 0.01 && (r + 0.25).abs() < 0.01,
            "{l} {r}"
        );
    }

    #[test]
    fn decode_range_and_async_loader() {
        let path = temp_path("range.wav");
        // 1 s at 8 kHz mono, value encodes the time in tenths of a second.
        let samples: Vec<i16> = (0..8000).map(|i| (i / 800) as i16 * 1000).collect();
        write_wav(&path, 8000, 1, &samples);
        let sound = Sound::decode_range(&path, 8000, 0.5, Some(0.2)).unwrap();
        assert_eq!(sound.frames(), 1600);
        assert!((sound.frame(10).0 - 5000.0 / 32768.0).abs() < 1e-4);
        let mut h = load_async(&path, 8000, 0.0, None);
        let loaded = loop {
            if let Some(r) = h.try_take() {
                break r.unwrap();
            }
            std::thread::sleep(std::time::Duration::from_millis(1));
        };
        assert_eq!(loaded.frames(), 8000);
    }

    #[test]
    fn missing_file_is_io_error() {
        assert!(matches!(
            Sound::decode_file("/definitely/not/here.ogg", 48_000),
            Err(AudioError::Io { .. })
        ));
    }
}
