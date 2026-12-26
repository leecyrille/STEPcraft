//! stepcraft-audio: decoding, output, mixing and the song clock. See docs/SPEC.md.
//!
//! * [`Sound`] / [`load_async`]: symphonia decode (OGG, MP3, FLAC, WAV) of a whole
//!   song on a background thread, resampled to the device rate.
//! * [`AudioEngine`]: output through an [`AudioBackend`] (cpal by default,
//!   [`NullBackend`] for tests), with the song transport, one-shot effects, a
//!   metronome and song-wheel previews.
//! * [`PreviewLoad`]: a preview heard within a tenth of a second (a quick
//!   clip first, then the whole window spliced in).
//! * [`AudioEngine::song_time`]: the audio-device song clock every note is drawn from.
//! * [`AudioEngine::levels`]: band levels of what is playing, for music-reactive lights.

mod analyzer;
mod backend;
pub mod capture;
mod clock;
mod cpal_backend;
mod engine;
mod error;
mod mixer;
mod pcm;
mod preview;
pub mod resample;
mod sound;
mod stretch;
mod synth;

pub use analyzer::{Levels, MusicMeter, BANDS};
pub use backend::{AudioBackend, NullBackend, RenderFn};
pub use clock::{RawPosition, SongClock, CORRECTION_TAU, SNAP_THRESHOLD};
pub use cpal_backend::{list_output_devices, AudioConfig, CpalBackend, OutputDevice};
pub use engine::AudioEngine;
pub use error::{AudioError, Result};
pub use mixer::{CallbackTiming, PreviewConfig, StreamSource, Volumes, MAX_SFX_VOICES};
pub use pcm::PcmTap;
pub use pcm::PCM_RING;
pub use preview::{PreviewLoad, PreviewStatus, QUICK_CLIP};
pub use sound::{load_async, load_async_at_rate, load_clip, stretch_async, LoadHandle, Sound};
pub use synth::{clap, click_sample, tick, Metronome, CLICK_SECONDS};
