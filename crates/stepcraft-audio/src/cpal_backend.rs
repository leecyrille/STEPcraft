//! Desktop output through cpal (WASAPI on Windows, ALSA on Linux, CoreAudio on macOS).
//!
//! All cpal objects live on one dedicated thread (some platforms' streams are
//! not `Send`); the backend talks to it through channels.

use std::sync::mpsc;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{BufferSize, FromSample, SampleFormat, SizedSample, StreamConfig, SupportedBufferSize};

use crate::backend::{AudioBackend, RenderFn};
use crate::error::{AudioError, Result};
use crate::mixer::CallbackTiming;

/// Output device settings.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AudioConfig {
    /// Device to use, matched against the name or id from [`list_output_devices`]
    /// (exact first, then case-insensitive substring). `None` = system default.
    pub device: Option<String>,
    /// Requested buffer size in frames (smaller = lower latency). `None` = driver default.
    /// Clamped to what the device supports; falls back to the default if refused.
    pub buffer_frames: Option<u32>,
    /// Preferred sample rate. `None` = the device's default (usually 48000).
    pub sample_rate: Option<u32>,
}

/// An output device as listed by [`list_output_devices`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OutputDevice {
    /// Human-readable name.
    pub name: String,
    /// Stable id (host-specific string), usable in [`AudioConfig::device`].
    pub id: String,
    /// The system default output.
    pub is_default: bool,
}

/// List the output devices of the default host.
pub fn list_output_devices() -> Result<Vec<OutputDevice>> {
    let host = cpal::default_host();
    let default_id = host
        .default_output_device()
        .and_then(|d| d.id().ok())
        .map(|i| i.to_string());
    let devices = host
        .output_devices()
        .map_err(|e| AudioError::Device(e.to_string()))?;
    Ok(devices
        .map(|d| {
            let id = d.id().map(|i| i.to_string()).unwrap_or_default();
            OutputDevice {
                name: device_name(&d),
                is_default: default_id.as_deref() == Some(id.as_str()),
                id,
            }
        })
        .collect())
}

fn device_name(d: &cpal::Device) -> String {
    d.description()
        .map(|desc| desc.name().to_string())
        .unwrap_or_else(|_| d.to_string())
}

fn find_device(host: &cpal::Host, wanted: Option<&str>) -> Result<cpal::Device> {
    let Some(wanted) = wanted else {
        return host
            .default_output_device()
            .ok_or_else(|| AudioError::DeviceNotFound("default".into()));
    };
    let devices: Vec<cpal::Device> = host
        .output_devices()
        .map_err(|e| AudioError::Device(e.to_string()))?
        .collect();
    let id_of = |d: &cpal::Device| d.id().map(|i| i.to_string()).unwrap_or_default();
    let lower = wanted.to_lowercase();
    devices
        .iter()
        .position(|d| device_name(d) == wanted || id_of(d) == wanted)
        .or_else(|| {
            devices
                .iter()
                .position(|d| device_name(d).to_lowercase().contains(&lower))
        })
        .map(|i| devices[i].clone())
        .ok_or_else(|| AudioError::DeviceNotFound(wanted.to_string()))
}

/// Requests sent to the cpal thread.
enum Request {
    Start(RenderFn, mpsc::Sender<Result<()>>),
}

/// cpal output backend.
pub struct CpalBackend {
    name: String,
    sample_rate: u32,
    requests: Option<mpsc::Sender<Request>>,
    thread: Option<JoinHandle<()>>,
}

struct Opened {
    device: cpal::Device,
    config: StreamConfig,
    fallback: StreamConfig,
    format: SampleFormat,
}

fn open_device(cfg: &AudioConfig) -> Result<(Opened, String)> {
    let host = cpal::default_host();
    let device = find_device(&host, cfg.device.as_deref())?;
    let name = device_name(&device);
    let dev_err = |e: cpal::Error| AudioError::Device(e.to_string());
    let mut supported = device.default_output_config().map_err(dev_err)?;
    if let Some(rate) = cfg.sample_rate {
        if let Ok(configs) = device.supported_output_configs() {
            for c in configs {
                if c.channels() >= 2 && c.sample_format() == supported.sample_format() {
                    if let Some(s) = c.try_with_sample_rate(rate) {
                        supported = s;
                        break;
                    }
                }
            }
        }
    }
    let format = supported.sample_format();
    let fallback = supported.config();
    let mut config = fallback;
    if let Some(frames) = cfg.buffer_frames {
        let frames = match supported.buffer_size() {
            SupportedBufferSize::Range { min, max } => frames.clamp(*min, *max),
            SupportedBufferSize::Unknown => frames,
        };
        config.buffer_size = BufferSize::Fixed(frames);
    }
    Ok((
        Opened {
            device,
            config,
            fallback,
            format,
        },
        name,
    ))
}

impl CpalBackend {
    /// Open the configured device (does not start playback yet).
    pub fn open(cfg: &AudioConfig) -> Result<Self> {
        let (info_tx, info_rx) = mpsc::channel::<Result<(String, u32)>>();
        let (req_tx, req_rx) = mpsc::channel::<Request>();
        let cfg = cfg.clone();
        let thread = thread::Builder::new()
            .name("stepcraft-audio-cpal".into())
            .spawn(move || {
                let opened = match open_device(&cfg) {
                    Ok((o, name)) => {
                        let _ = info_tx.send(Ok((name, o.config.sample_rate)));
                        o
                    }
                    Err(e) => {
                        let _ = info_tx.send(Err(e));
                        return;
                    }
                };
                // Keep the stream alive on this thread until the backend is dropped.
                let mut _stream = None;
                while let Ok(req) = req_rx.recv() {
                    match req {
                        Request::Start(render, reply) => {
                            let r = build_stream(&opened, render);
                            let _ = reply.send(
                                r.as_ref()
                                    .map(|_| ())
                                    .map_err(|e| AudioError::Device(e.to_string())),
                            );
                            _stream = r.ok();
                        }
                    }
                }
            })
            .map_err(|e| AudioError::Device(e.to_string()))?;
        let (name, sample_rate) = info_rx
            .recv()
            .map_err(|_| AudioError::Device("audio thread died".into()))??;
        log::info!("audio output: {name} at {sample_rate} Hz");
        Ok(Self {
            name,
            sample_rate,
            requests: Some(req_tx),
            thread: Some(thread),
        })
    }
}

impl AudioBackend for CpalBackend {
    fn name(&self) -> &str {
        &self.name
    }

    fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    fn start(&mut self, render: RenderFn) -> Result<()> {
        let (tx, rx) = mpsc::channel();
        self.requests
            .as_ref()
            .ok_or_else(|| AudioError::Device("backend stopped".into()))?
            .send(Request::Start(render, tx))
            .map_err(|_| AudioError::Device("audio thread died".into()))?;
        rx.recv()
            .map_err(|_| AudioError::Device("audio thread died".into()))?
    }

    fn stop(&mut self) {
        // Dropping the sender ends the thread's loop, which drops the stream.
        self.requests = None;
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

impl Drop for CpalBackend {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Shared slot so the render function survives a failed first build attempt.
type RenderSlot = std::sync::Arc<std::sync::Mutex<RenderFn>>;

fn build_stream(o: &Opened, render: RenderFn) -> std::result::Result<cpal::Stream, cpal::Error> {
    let slot: RenderSlot = std::sync::Arc::new(std::sync::Mutex::new(render));
    let attempt = |config: &StreamConfig| -> std::result::Result<cpal::Stream, cpal::Error> {
        let stream = match o.format {
            SampleFormat::I16 => typed::<i16>(&o.device, config, slot.clone()),
            SampleFormat::U16 => typed::<u16>(&o.device, config, slot.clone()),
            SampleFormat::I32 => typed::<i32>(&o.device, config, slot.clone()),
            SampleFormat::F64 => typed::<f64>(&o.device, config, slot.clone()),
            _ => typed::<f32>(&o.device, config, slot.clone()),
        }?;
        stream.play()?;
        Ok(stream)
    };
    match attempt(&o.config) {
        Ok(s) => Ok(s),
        Err(e) if o.config != o.fallback => {
            log::warn!("audio: requested buffer size refused ({e}); using the driver default");
            attempt(&o.fallback)
        }
        Err(e) => Err(e),
    }
}

fn typed<T>(
    device: &cpal::Device,
    config: &StreamConfig,
    slot: RenderSlot,
) -> std::result::Result<cpal::Stream, cpal::Error>
where
    T: SizedSample + FromSample<f32>,
{
    let channels = config.channels as usize;
    let rate = config.sample_rate as f64;
    let nominal_latency = match config.buffer_size {
        BufferSize::Fixed(n) => n as f64 / rate,
        BufferSize::Default => 0.010,
    };
    // Preallocated stereo scratch; grows only if the driver hands us a bigger buffer.
    let mut scratch: Vec<f32> = vec![0.0; 8192 * 2];
    device.build_output_stream(
        *config,
        move |data: &mut [T], info: &cpal::OutputCallbackInfo| {
            let callback_at = Instant::now();
            let ts = info.timestamp();
            let latency = ts
                .playback
                .checked_duration_since(ts.callback)
                .filter(|d| *d < Duration::from_secs(1))
                .map(|d| d.as_secs_f64())
                .unwrap_or(nominal_latency);
            let frames = data.len() / channels.max(1);
            if scratch.len() < frames * 2 {
                scratch.resize(frames * 2, 0.0);
            }
            let buf = &mut scratch[..frames * 2];
            match slot.try_lock() {
                Ok(mut render) => render(
                    buf,
                    CallbackTiming {
                        callback_at,
                        output_latency: latency,
                    },
                ),
                Err(_) => buf.iter_mut().for_each(|s| *s = 0.0),
            }
            for (out, st) in data
                .chunks_exact_mut(channels.max(1))
                .zip(buf.chunks_exact(2))
            {
                match out.len() {
                    1 => out[0] = T::from_sample((st[0] + st[1]) * 0.5),
                    _ => {
                        out[0] = T::from_sample(st[0]);
                        out[1] = T::from_sample(st[1]);
                        for s in &mut out[2..] {
                            *s = T::from_sample(0.0f32);
                        }
                    }
                }
            }
        },
        |e| log::warn!("audio stream: {e}"),
        None,
    )
}
