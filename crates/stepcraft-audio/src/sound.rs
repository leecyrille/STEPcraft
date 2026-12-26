//! Decoded sounds and the background loader.
//!
//! Every [`Sound`] is stereo, `f32`, interleaved, at the output device's sample
//! rate, so the mixer never converts anything while playing.

use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::sync::Arc;
use std::thread;

use symphonia::core::codecs::audio::{AudioCodecParameters, AudioDecoder, AudioDecoderOptions};
use symphonia::core::errors::Error as SymError;
use symphonia::core::formats::probe::Hint;
use symphonia::core::formats::{FormatOptions, SeekMode, SeekTo, TrackType};
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;
use symphonia::core::packet::Packet;
use symphonia::core::units::{Time, Timestamp};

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

    /// Decode a whole file (OGG Vorbis/Opus, MP3, FLAC, WAV, AIFF, M4A/AAC/ALAC,
    /// WebM/MKV, CAF, MP1/MP2) at `target_rate`. Blocking.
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

    /// Exactly `length` seconds from `start`, with silence where the file has
    /// nothing (before 0, past its end). Decodes from the top of the file,
    /// so unlike [`decode_range`](Self::decode_range) it can't be an encoder
    /// delay off: for music played along with steps. Blocking.
    pub fn decode_clip(
        path: impl AsRef<Path>,
        target_rate: u32,
        start: f64,
        length: f64,
    ) -> Result<Self> {
        let length = length.max(0.0);
        let end = (start + length).max(0.0);
        let (data, channels, rate) = decode_raw(path.as_ref(), 0.0, Some(end))?;
        let ch = channels.max(1);
        let from = (start * f64::from(rate)).round() as i64;
        let frames = (length * f64::from(rate)).round() as usize;
        let mut clip = vec![0.0f32; frames * ch];
        for (i, out) in clip.chunks_exact_mut(ch).enumerate() {
            let at = usize::try_from(from + i as i64).ok();
            if let Some(f) = at.and_then(|k| data.get(k * ch..(k + 1) * ch)) {
                out.copy_from_slice(f);
            }
        }
        Ok(Self::from_interleaved(&clip, ch, rate, target_rate))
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
pub(crate) fn decode_raw(
    path: &Path,
    start: f64,
    length: Option<f64>,
) -> Result<(Vec<f32>, usize, u32)> {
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
    let mut decoder = PacketDecoder::new(params).map_err(err)?;
    // Opus timestamps count the encoder pre-skip, which is not part of the song.
    let pts_offset = if decoder.is_opus() {
        i64::from(track.delay.unwrap_or(0))
    } else {
        0
    };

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
    // Frames at the end of `out` the container marks as padding. That only
    // counts at the end of the stream: FFmpeg's Ogg files have pages a few
    // hundred samples "short" in the middle of a song, and cutting there
    // makes the music run ahead of the steps, a little more each time.
    let mut padding = 0usize;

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
            .and_then(|tb| tb.calc_time(Timestamp::new(packet.pts.get() - pts_offset)))
            .map(|t| t.as_secs_f64());
        let (ch, rt) = match decoder.decode(&packet, &mut scratch) {
            Ok(spec) => spec,
            Err(SymError::DecodeError(_)) => continue, // skip a corrupt packet
            Err(e) => return Err(err(e.to_string())),
        };
        if channels == 0 {
            channels = ch.max(1);
            rate = rt;
            // A negative first timestamp (Opus pre-skip) means those frames are dropped.
            let frames_to_skip = |t: f64| ((start - t).max(0.0) * rate as f64).round() as u64;
            skip = Some(if start <= 0.0 && pts_offset > 0 {
                // From the top, exactly the Opus pre-skip goes. The first
                // page's timestamp can be off by it in FFmpeg's files.
                pts_offset as u64
            } else {
                frames_to_skip(pts_secs.unwrap_or(0.0))
            });
            want = length.map(|l| (l.max(0.0) * rate as f64).round() as u64);
        }
        // Container-signalled end padding (Ogg end trim, e.g. Opus/Vorbis tails).
        let decoded = scratch.len() / channels;
        let trim_end = (packet.trim_end.get() as usize).min(decoded);
        padding = if trim_end == decoded {
            padding + decoded
        } else {
            trim_end
        };
        let mut frames = &scratch[..];
        if let Some(s) = skip.as_mut() {
            let n = (*s as usize).min(frames.len() / channels);
            frames = &frames[n * channels..];
            *s -= n as u64;
        }
        if let Some(w) = want.as_mut() {
            let n = (*w as usize).min(frames.len() / channels);
            padding = padding.saturating_sub(frames.len() / channels - n);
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
    if want != Some(0) {
        out.truncate(out.len().saturating_sub(padding * channels));
    }
    Ok((out, channels, rate))
}

/// Either one of symphonia's decoders, or libopus for Opus streams (which
/// symphonia demuxes from Ogg, WebM and Matroska but cannot decode).
enum PacketDecoder {
    Symphonia(Box<dyn AudioDecoder>),
    #[cfg(feature = "opus")]
    Opus(OpusDecoder),
}

impl PacketDecoder {
    fn new(params: &AudioCodecParameters) -> std::result::Result<Self, String> {
        #[cfg(feature = "opus")]
        if params.codec == symphonia::core::codecs::audio::well_known::CODEC_ID_OPUS {
            return OpusDecoder::new(params).map(Self::Opus);
        }
        symphonia::default::get_codecs()
            .make_audio_decoder(params, &AudioDecoderOptions::default())
            .map(Self::Symphonia)
            .map_err(|e| e.to_string())
    }

    fn is_opus(&self) -> bool {
        #[cfg(feature = "opus")]
        if let Self::Opus(_) = self {
            return true;
        }
        false
    }

    fn reset(&mut self) {
        match self {
            Self::Symphonia(d) => d.reset(),
            #[cfg(feature = "opus")]
            Self::Opus(d) => d.reset(),
        }
    }

    /// Decode one packet into `out` (interleaved). Returns (channels, rate).
    fn decode(
        &mut self,
        packet: &Packet,
        out: &mut Vec<f32>,
    ) -> std::result::Result<(usize, u32), SymError> {
        match self {
            Self::Symphonia(d) => {
                let buf = d.decode(packet)?;
                out.resize(buf.samples_interleaved(), 0.0);
                buf.copy_to_slice_interleaved(&mut out[..]);
                Ok((buf.spec().channels().count(), buf.spec().rate()))
            }
            #[cfg(feature = "opus")]
            Self::Opus(d) => d.decode(&packet.data, out),
        }
    }
}

/// libopus decoding of mono and stereo Opus streams at 48 kHz.
#[cfg(feature = "opus")]
struct OpusDecoder {
    inner: opus::Decoder,
    channels: usize,
}

#[cfg(feature = "opus")]
impl OpusDecoder {
    /// The longest Opus packet is 120 ms.
    const MAX_FRAMES: usize = 5760;

    fn new(params: &AudioCodecParameters) -> std::result::Result<Self, String> {
        let channels = params
            .channels
            .as_ref()
            .map(|c| c.count())
            // OpusHead byte 9 is the channel count.
            .or_else(|| {
                params
                    .extra_data
                    .as_ref()
                    .and_then(|d| d.get(9))
                    .map(|&c| c as usize)
            })
            .unwrap_or(2);
        let layout = match channels {
            1 => opus::Channels::Mono,
            2 => opus::Channels::Stereo,
            n => {
                return Err(format!(
                    "Opus with {n} channels is not supported (mono or stereo only)"
                ))
            }
        };
        let inner = opus::Decoder::new(48_000, layout).map_err(|e| format!("opus: {e}"))?;
        Ok(Self { inner, channels })
    }

    fn reset(&mut self) {
        let _ = self.inner.reset_state();
    }

    fn decode(
        &mut self,
        data: &[u8],
        out: &mut Vec<f32>,
    ) -> std::result::Result<(usize, u32), SymError> {
        out.resize(Self::MAX_FRAMES * self.channels, 0.0);
        match self.inner.decode_float(data, out, false) {
            Ok(frames) => {
                out.truncate(frames * self.channels);
                Ok((self.channels, 48_000))
            }
            Err(_) => Err(SymError::DecodeError("opus: corrupt packet")),
        }
    }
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

/// Runs `work` on a new decoder thread.
fn spawn_load(
    path: PathBuf,
    work: impl FnOnce(&Path) -> Result<Sound> + Send + 'static,
) -> LoadHandle {
    let (tx, rx) = mpsc::channel();
    let p = path.clone();
    let spawn = thread::Builder::new()
        .name("stepcraft-audio-decode".into())
        .spawn(move || {
            let _ = tx.send(work(&p));
        });
    if let Err(e) = spawn {
        log::error!("cannot spawn decoder thread: {e}");
    }
    LoadHandle { rx, path }
}

/// [`Sound::decode_clip`] on a background thread.
pub fn load_clip(
    path: impl Into<PathBuf>,
    target_rate: u32,
    start: f64,
    length: f64,
) -> LoadHandle {
    spawn_load(path.into(), move |p| {
        Sound::decode_clip(p, target_rate, start, length)
    })
}

/// [`Sound::time_stretched`] on a background thread.
pub fn stretch_async(sound: Arc<Sound>, music_rate: f64) -> LoadHandle {
    spawn_load(
        PathBuf::new(),
        move |_| Ok(sound.time_stretched(music_rate)),
    )
}

/// Decode a file (or a range of it, see [`Sound::decode_range`]) on a new
/// background thread, so the game never stalls while a song loads.
pub fn load_async(
    path: impl Into<PathBuf>,
    target_rate: u32,
    start: f64,
    length: Option<f64>,
) -> LoadHandle {
    load_async_at_rate(path, target_rate, start, length, 1.0)
}

/// [`load_async`], then time-stretched to play `music_rate` times as fast
/// with the pitch kept ([`Sound::time_stretched`]), still on the decoder
/// thread.
pub fn load_async_at_rate(
    path: impl Into<PathBuf>,
    target_rate: u32,
    start: f64,
    length: Option<f64>,
    music_rate: f64,
) -> LoadHandle {
    spawn_load(path.into(), move |p| {
        let sound = Sound::decode_range(p, target_rate, start, length)?;
        if (music_rate - 1.0).abs() <= 1e-6 {
            return Ok(sound);
        }
        let t = std::time::Instant::now();
        let stretched = sound.time_stretched(music_rate);
        log::info!(
            "music rate {music_rate:.2}: stretched {:.1} s of audio in {} ms",
            sound.duration(),
            t.elapsed().as_millis()
        );
        Ok(stretched)
    })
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
    fn a_clip_is_exact_and_padded_with_silence() {
        let path = std::env::temp_dir().join(format!("stepcraft-clip-{}.wav", std::process::id()));
        // Two seconds at 1 kHz: each frame's value is its number.
        let ramp: Vec<i16> = (0..2000).collect();
        write_wav(&path, 1000, 1, &ramp);
        let clip = |start, length| Sound::decode_clip(&path, 1000, start, length).unwrap();
        let at = |s: &Sound, i| (s.frame(i).0 * 32768.0).round() as i32;
        let mid = clip(0.5, 1.0);
        assert_eq!(
            (mid.frames(), at(&mid, 0), at(&mid, 999)),
            (1000, 500, 1499)
        );
        let early = clip(-0.25, 1.0);
        assert_eq!((early.frames(), at(&early, 249)), (1000, 0));
        assert_eq!(at(&early, 251), 1);
        let late = clip(1.5, 1.0);
        assert_eq!(
            (late.frames(), at(&late, 499), at(&late, 500)),
            (1000, 1999, 0)
        );
        let _ = std::fs::remove_file(&path);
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

    /// Ogg page CRC (polynomial 0x04c11db7, no reflection, zero init).
    #[cfg(feature = "opus")]
    fn ogg_crc(data: &[u8]) -> u32 {
        let mut crc = 0u32;
        for &b in data {
            crc ^= (b as u32) << 24;
            for _ in 0..8 {
                crc = if crc & 0x8000_0000 != 0 {
                    (crc << 1) ^ 0x04c1_1db7
                } else {
                    crc << 1
                };
            }
        }
        crc
    }

    /// One packet per Ogg page; `flags` 2 = first page, 4 = last page.
    #[cfg(feature = "opus")]
    fn ogg_page(out: &mut Vec<u8>, seq: u32, flags: u8, granule: i64, packet: &[u8]) {
        let start = out.len();
        out.extend_from_slice(b"OggS\0");
        out.push(flags);
        out.extend_from_slice(&granule.to_le_bytes());
        out.extend_from_slice(&0x5354_4550u32.to_le_bytes()); // serial
        out.extend_from_slice(&seq.to_le_bytes());
        out.extend_from_slice(&[0; 4]); // CRC, filled below
        let mut lacing = vec![255u8; packet.len() / 255];
        lacing.push((packet.len() % 255) as u8);
        out.push(lacing.len() as u8);
        out.extend_from_slice(&lacing);
        out.extend_from_slice(packet);
        let crc = ogg_crc(&out[start..]);
        out[start + 22..start + 26].copy_from_slice(&crc.to_le_bytes());
    }

    /// Encode `secs` of a stereo 440 Hz tone (left) and silence (right) to
    /// Ogg Opus with libopus, with `(page, samples)` in `off` stamped that much late.
    /// Returns the pre-skip.
    #[cfg(feature = "opus")]
    fn write_ogg_opus(path: &Path, secs: f64, off: &[(usize, i64)]) -> u16 {
        const FRAME: usize = 960; // 20 ms at 48 kHz
        let mut enc =
            opus::Encoder::new(48_000, opus::Channels::Stereo, opus::Application::Audio).unwrap();
        let pre_skip = enc.get_lookahead().unwrap() as u16;
        let valid = (secs * 48_000.0) as usize;
        let total = valid + pre_skip as usize;
        let packets = total.div_ceil(FRAME);
        let pcm: Vec<f32> = (0..packets * FRAME)
            .flat_map(|i| {
                let t = i as f32 / 48_000.0;
                [(t * 440.0 * std::f32::consts::TAU).sin() * 0.5, 0.0]
            })
            .collect();

        let mut head = b"OpusHead".to_vec();
        head.push(1);
        head.push(2);
        head.extend_from_slice(&pre_skip.to_le_bytes());
        head.extend_from_slice(&48_000u32.to_le_bytes());
        head.extend_from_slice(&[0, 0, 0]); // gain, mapping family 0
        let mut tags = b"OpusTags".to_vec();
        tags.extend_from_slice(&9u32.to_le_bytes());
        tags.extend_from_slice(b"stepcraft");
        tags.extend_from_slice(&0u32.to_le_bytes());

        let mut ogg = Vec::new();
        ogg_page(&mut ogg, 0, 2, 0, &head);
        ogg_page(&mut ogg, 1, 0, 0, &tags);
        for p in 0..packets {
            let data = enc
                .encode_vec_float(&pcm[p * FRAME * 2..(p + 1) * FRAME * 2], 4000)
                .unwrap();
            let last = p + 1 == packets;
            let late: i64 = off.iter().filter(|o| o.0 == p).map(|o| o.1).sum();
            let granule = if last { total } else { (p + 1) * FRAME } as i64 + late;
            ogg_page(
                &mut ogg,
                2 + p as u32,
                if last { 4 } else { 0 },
                granule,
                &data,
            );
        }
        std::fs::write(path, ogg).unwrap();
        pre_skip
    }

    #[cfg(feature = "opus")]
    #[test]
    fn decodes_ogg_opus() {
        let path = temp_path("tone.opus");
        let pre_skip = write_ogg_opus(&path, 1.0, &[]);
        assert!(pre_skip > 0);
        let sound = Sound::decode_file(&path, 48_000).unwrap();
        // Pre-skip dropped from the front, padding trimmed from the end.
        assert!(
            (sound.frames() as i64 - 48_000).abs() <= 2,
            "{} frames",
            sound.frames()
        );
        // Left is a 0.5 amplitude tone (RMS ~0.354), right is (near) silent.
        let mid = &sound.samples()[20_000 * 2..30_000 * 2];
        let rms = |ch: usize| {
            (mid.iter().skip(ch).step_by(2).map(|s| s * s).sum::<f32>() / 10_000.0).sqrt()
        };
        assert!((rms(0) - 0.354).abs() < 0.05, "left rms {}", rms(0));
        assert!(rms(1) < 0.05, "right rms {}", rms(1));
        // Previews seek into Opus too.
        let preview = Sound::decode_range(&path, 48_000, 0.5, Some(0.25)).unwrap();
        assert!((preview.frames() as i64 - 12_000).abs() <= 2);
    }

    /// Pages stamped a little off (FFmpeg writes them) don't cost any music
    /// or shift it; the end is still trimmed.
    #[cfg(feature = "opus")]
    #[test]
    fn pages_stamped_off_keep_every_sample() {
        let (plain, short) = (temp_path("plain.opus"), temp_path("short.opus"));
        write_ogg_opus(&plain, 2.0, &[]);
        write_ogg_opus(
            &short,
            2.0,
            &[(0, 488), (20, -400), (40, -400), (41, -400), (60, 300)],
        );
        let a = Sound::decode_file(&plain, 48_000).unwrap();
        let b = Sound::decode_file(&short, 48_000).unwrap();
        assert_eq!(a.frames(), b.frames());
        assert!(a.samples() == b.samples());
    }

    /// Other containers and codecs, encoded with ffmpeg when it is installed.
    /// Lengths allow for encoder padding: AAC in MP4 keeps its ~1024-frame
    /// priming because symphonia ignores the MP4 edit list (see SPEC).
    #[test]
    fn decodes_formats_made_by_ffmpeg() {
        let ffmpeg_ok = std::process::Command::new("ffmpeg")
            .arg("-version")
            .output()
            .is_ok_and(|o| o.status.success());
        if !ffmpeg_ok {
            eprintln!("ffmpeg not found: skipping the AAC/ALAC/WebM/MKV/AIFF/CAF/MP2 checks");
            return;
        }
        let src = temp_path("ff-src.wav");
        let samples: Vec<i16> = (0..44_100 * 2)
            .map(|i| {
                (((i / 2) as f32 / 44_100.0 * 440.0 * std::f32::consts::TAU).sin() * 12_000.0)
                    as i16
            })
            .collect();
        write_wav(&src, 44_100, 2, &samples);
        let mut cases = vec![
            ("m4a", vec!["-c:a", "aac"]),
            ("alac.m4a", vec!["-c:a", "alac"]),
            ("aiff", vec![]),
            ("caf", vec!["-c:a", "pcm_s16le"]),
            ("mp2", vec!["-c:a", "mp2"]),
            ("adpcm.wav", vec!["-c:a", "adpcm_ms"]),
            ("mka", vec!["-c:a", "flac"]),
        ];
        if cfg!(feature = "opus") {
            cases.push(("webm", vec!["-c:a", "libopus"]));
            cases.push(("opus.mkv", vec!["-c:a", "libopus"]));
        }
        for (ext, codec) in cases {
            let out = temp_path(&format!("ff.{ext}"));
            let made = std::process::Command::new("ffmpeg")
                .args(["-y", "-loglevel", "error", "-i"])
                .arg(&src)
                .args(&codec)
                .arg(&out)
                .status()
                .is_ok_and(|s| s.success());
            if !made {
                eprintln!("ffmpeg cannot write {ext}: skipped");
                continue;
            }
            let sound = Sound::decode_file(&out, 44_100).unwrap_or_else(|e| panic!("{ext}: {e}"));
            assert!(
                (sound.duration() - 1.0).abs() < 0.06,
                "{ext}: {} s",
                sound.duration()
            );
            let peak = sound.samples().iter().fold(0f32, |m, s| m.max(s.abs()));
            assert!(peak > 0.2, "{ext}: peak {peak}");
        }
    }
}
