//! Capturing the computer's audio for the standalone visualizer: what the
//! speakers play (WASAPI loopback of an output device on Windows) and
//! inputs such as microphones or line in. Each source fills its own PCM
//! ring; [`Capture::tap`] sums them for projectM.
//!
//! All cpal objects live on one thread (streams aren't `Send` everywhere);
//! dropping the [`Capture`] stops them.

use std::sync::mpsc;
use std::sync::Arc;
use std::thread::{self, JoinHandle};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SampleFormat, SizedSample, StreamConfig};

use crate::pcm::{PcmRing, PcmTap};

/// What a source captures.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SourceKind {
    /// Everything an output device plays (loopback).
    Output,
    /// A microphone, line in or other input.
    Input,
}

/// A device that can be captured.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CaptureSource {
    pub kind: SourceKind,
    /// Stable id (host-specific).
    pub id: String,
    pub name: String,
    /// The system default of its kind.
    pub is_default: bool,
}

/// Whether this platform can capture what an output device plays.
/// Windows does it with WASAPI loopback; on Linux PulseAudio / PipeWire
/// list a "Monitor of ..." input for each output instead.
pub const OUTPUT_LOOPBACK: bool = cfg!(windows);

/// Outputs (when loopback works here) then inputs, defaults first.
pub fn list_sources() -> Vec<CaptureSource> {
    let host = cpal::default_host();
    let id_of = |d: &cpal::Device| d.id().map(|i| i.to_string()).unwrap_or_default();
    let name_of = |d: &cpal::Device| {
        d.description()
            .map(|desc| desc.name().to_string())
            .unwrap_or_else(|_| d.to_string())
    };
    let mut out = Vec::new();
    let mut add = |kind, devices: Vec<cpal::Device>, default: Option<String>| {
        let mut list: Vec<CaptureSource> = devices
            .iter()
            .map(|d| {
                let id = id_of(d);
                CaptureSource {
                    kind,
                    is_default: default.as_deref() == Some(id.as_str()),
                    name: name_of(d),
                    id,
                }
            })
            .collect();
        list.sort_by_key(|s| !s.is_default);
        out.extend(list);
    };
    if OUTPUT_LOOPBACK {
        let default = host.default_output_device().map(|d| id_of(&d));
        let devices = host
            .output_devices()
            .map(|d| d.collect())
            .unwrap_or_default();
        add(SourceKind::Output, devices, default);
    }
    let default = host.default_input_device().map(|d| id_of(&d));
    let devices = host
        .input_devices()
        .map(|d| d.collect())
        .unwrap_or_default();
    add(SourceKind::Input, devices, default);
    out
}

/// Running capture streams.
pub struct Capture {
    rings: Vec<Arc<PcmRing>>,
    /// Per requested source: its name and whether it opened.
    pub opened: Vec<(String, Result<(), String>)>,
    stop: Option<mpsc::Sender<()>>,
    thread: Option<JoinHandle<()>>,
}

impl Capture {
    /// Starts capturing `sources` (by kind and id). Sources that fail are
    /// reported in [`Capture::opened`]; the rest run.
    pub fn start(sources: &[(SourceKind, String)]) -> Capture {
        let sources = sources.to_vec();
        let (stop_tx, stop_rx) = mpsc::channel::<()>();
        let (ready_tx, ready_rx) = mpsc::channel();
        let thread = thread::Builder::new()
            .name("audio-capture".into())
            .spawn(move || {
                let host = cpal::default_host();
                let mut streams = Vec::new();
                let mut rings = Vec::new();
                let mut opened = Vec::new();
                for (kind, id) in &sources {
                    let ring = Arc::new(PcmRing::new());
                    match open(&host, *kind, id, ring.clone()) {
                        Ok((name, stream)) => {
                            log::info!("capture: {name} ({kind:?})");
                            streams.push(stream);
                            rings.push(ring);
                            opened.push((name, Ok(())));
                        }
                        Err(e) => {
                            log::warn!("capture: {id} ({kind:?}): {e}");
                            opened.push((id.clone(), Err(e)));
                        }
                    }
                }
                let _ = ready_tx.send((rings, opened));
                let _ = stop_rx.recv();
                drop(streams);
            });
        let (rings, opened) = match thread.as_ref() {
            Ok(_) => ready_rx.recv().unwrap_or_default(),
            Err(e) => (Vec::new(), vec![("capture".into(), Err(e.to_string()))]),
        };
        Capture {
            rings,
            opened,
            stop: Some(stop_tx),
            thread: thread.ok(),
        }
    }

    /// The captured sound, summed over the sources.
    pub fn tap(&self) -> PcmTap {
        PcmTap::from_rings(self.rings.clone())
    }

    /// How many sources are running.
    pub fn running(&self) -> usize {
        self.rings.len()
    }
}

impl Drop for Capture {
    fn drop(&mut self) {
        drop(self.stop.take());
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

fn open(
    host: &cpal::Host,
    kind: SourceKind,
    id: &str,
    ring: Arc<PcmRing>,
) -> Result<(String, cpal::Stream), String> {
    let devices: Vec<cpal::Device> = match kind {
        SourceKind::Output => host.output_devices().map(|d| d.collect()),
        SourceKind::Input => host.input_devices().map(|d| d.collect()),
    }
    .map_err(|e| e.to_string())?;
    let device = devices
        .into_iter()
        .find(|d| d.id().map(|i| i.to_string()).unwrap_or_default() == id)
        .ok_or_else(|| "not connected".to_string())?;
    let name = device
        .description()
        .map(|d| d.name().to_string())
        .unwrap_or_else(|_| device.to_string());
    // Loopback records an output in its own (output) format.
    let supported = match kind {
        SourceKind::Output => device.default_output_config(),
        SourceKind::Input => device.default_input_config(),
    }
    .map_err(|e| e.to_string())?;
    let config = supported.config();
    let stream = match supported.sample_format() {
        SampleFormat::I16 => typed::<i16>(&device, config, ring),
        SampleFormat::U16 => typed::<u16>(&device, config, ring),
        SampleFormat::I32 => typed::<i32>(&device, config, ring),
        SampleFormat::F64 => typed::<f64>(&device, config, ring),
        _ => typed::<f32>(&device, config, ring),
    }
    .map_err(|e| e.to_string())?;
    stream.play().map_err(|e| e.to_string())?;
    Ok((name, stream))
}

fn typed<T>(
    device: &cpal::Device,
    config: StreamConfig,
    ring: Arc<PcmRing>,
) -> Result<cpal::Stream, cpal::Error>
where
    T: SizedSample,
    f32: FromSample<T>,
{
    let channels = usize::from(config.channels).max(1);
    let mut stereo: Vec<f32> = Vec::with_capacity(8192);
    device.build_input_stream(
        config,
        move |data: &[T], _: &cpal::InputCallbackInfo| {
            stereo.clear();
            for frame in data.chunks(channels) {
                let l = <f32 as FromSample<T>>::from_sample_(frame[0]);
                let r = frame
                    .get(1)
                    .map_or(l, |s| <f32 as FromSample<T>>::from_sample_(*s));
                stereo.push(l);
                stereo.push(r);
            }
            ring.push(&stereo);
        },
        |e| log::warn!("capture: {e}"),
        None,
    )
}
