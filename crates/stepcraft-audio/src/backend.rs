//! Output backends: the [`AudioBackend`] trait and the device-less [`NullBackend`].

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use crate::error::{AudioError, Result};
use crate::mixer::CallbackTiming;

/// The render function a backend calls from its audio thread.
///
/// It fills an interleaved **stereo** `f32` buffer (the backend converts to the
/// device's channel count and sample format) and receives the callback's timing.
pub type RenderFn = Box<dyn FnMut(&mut [f32], CallbackTiming) + Send + 'static>;

/// An audio output. cpal (WASAPI/ALSA/CoreAudio) is the desktop backend; an
/// Android AAudio/Oboe backend can be added behind the same trait later.
pub trait AudioBackend: Send {
    /// Human-readable device name.
    fn name(&self) -> &str;
    /// Output sample rate in Hz. Fixed for the backend's lifetime.
    fn sample_rate(&self) -> u32;
    /// Begin calling `render` from the audio thread. Called once.
    fn start(&mut self, render: RenderFn) -> Result<()>;
    /// Stop calling `render`. Called on drop of the engine; must be idempotent.
    fn stop(&mut self);
}

/// A backend with no device: a thread "plays" silence in real time and drives
/// the mixer, so the song clock advances exactly with [`Instant`]. Used by tests
/// and headless runs.
pub struct NullBackend {
    sample_rate: u32,
    period: Duration,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl NullBackend {
    /// A null output at `sample_rate`, rendering every 5 ms.
    pub fn new(sample_rate: u32) -> Self {
        Self::with_period(sample_rate, Duration::from_millis(5))
    }

    /// A null output with a custom callback period.
    pub fn with_period(sample_rate: u32, period: Duration) -> Self {
        Self {
            sample_rate,
            period,
            stop: Arc::new(AtomicBool::new(false)),
            thread: None,
        }
    }
}

impl AudioBackend for NullBackend {
    fn name(&self) -> &str {
        "null"
    }

    fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    fn start(&mut self, mut render: RenderFn) -> Result<()> {
        let rate = self.sample_rate as u64;
        let period = self.period;
        let stop = self.stop.clone();
        let chunk = ((period.as_secs_f64() * rate as f64).ceil() as usize).max(1);
        let handle = thread::Builder::new()
            .name("stepcraft-audio-null".into())
            .spawn(move || {
                let mut buf = vec![0.0f32; chunk * 2];
                let start = Instant::now();
                let mut rendered: u64 = 0;
                while !stop.load(Ordering::Relaxed) {
                    let elapsed = start.elapsed();
                    let due = (elapsed.as_secs_f64() * rate as f64) as u64;
                    while rendered <= due {
                        // The block "plays" at its ideal instant, so timing is exact.
                        let at = start + Duration::from_secs_f64(rendered as f64 / rate as f64);
                        render(
                            &mut buf,
                            CallbackTiming {
                                callback_at: at,
                                output_latency: 0.0,
                            },
                        );
                        rendered += chunk as u64;
                    }
                    thread::sleep(period / 2);
                }
            })
            .map_err(|e| AudioError::Device(e.to_string()))?;
        self.thread = Some(handle);
        Ok(())
    }

    fn stop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

impl Drop for NullBackend {
    fn drop(&mut self) {
        self.stop();
    }
}
