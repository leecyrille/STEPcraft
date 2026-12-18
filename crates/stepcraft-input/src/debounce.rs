//! Release-only debounce.
//!
//! Presses pass through immediately, so debouncing adds zero latency to
//! hits. A release is held for the debounce window; if the same control is
//! pressed again inside the window, both the release and the re-press vanish
//! (the control simply stayed down). This removes the ~1 ms contact chatter of
//! pads like the L-TEK without delaying anything that matters for judging.
//! Matured releases keep their original timestamp, so hold/roll judging still
//! sees the true release time.

use std::time::Duration;

use stepcraft_config::bindings::{Control, DeviceKey};

use crate::event::RawEvent;
use crate::time::Timestamp;

/// Default release debounce window.
pub const DEFAULT_DEBOUNCE: Duration = Duration::from_millis(20);

/// Release-only debouncer. See the module docs.
#[derive(Debug, Clone)]
pub struct Debouncer {
    window: Duration,
    /// Releases waiting to mature, in arrival order.
    pending: Vec<RawEvent>,
}

impl Default for Debouncer {
    fn default() -> Self {
        Self::new(DEFAULT_DEBOUNCE)
    }
}

impl Debouncer {
    /// A debouncer with the given window. A zero window passes everything through.
    pub fn new(window: Duration) -> Self {
        Debouncer {
            window,
            pending: Vec::new(),
        }
    }

    pub fn window(&self) -> Duration {
        self.window
    }

    /// Changes the window; pending releases are re-timed against it on the next poll.
    pub fn set_window(&mut self, window: Duration) {
        self.window = window;
    }

    /// Feeds one raw event. Releases that matured by `ev.timestamp` are
    /// flushed first, so output stays in time order.
    pub fn push(&mut self, ev: RawEvent, out: &mut Vec<RawEvent>) {
        self.poll(ev.timestamp, out);
        if self.window.is_zero() {
            out.push(ev);
            return;
        }
        let same = |p: &RawEvent| p.device == ev.device && p.control == ev.control;
        if ev.pressed {
            if let Some(i) = self.pending.iter().position(same) {
                // Chatter: the control bounced back down inside the window.
                self.pending.remove(i);
                log::trace!(
                    "debounce: dropped bounce on {:?} {:?}",
                    ev.device,
                    ev.control
                );
            } else {
                out.push(ev);
            }
        } else if !self.pending.iter().any(same) {
            self.pending.push(ev);
        }
    }

    /// Emits every pending release whose window has passed at `now`.
    pub fn poll(&mut self, now: Timestamp, out: &mut Vec<RawEvent>) {
        let window = self.window;
        self.pending.retain(|p| {
            if p.timestamp + window <= now {
                out.push(p.clone());
                false
            } else {
                true
            }
        });
    }

    /// Emits every pending release now (e.g. on focus loss or shutdown).
    pub fn flush(&mut self, out: &mut Vec<RawEvent>) {
        out.append(&mut self.pending);
    }

    /// Drops pending releases of one device and returns them (they still
    /// need to reach the resolver; the device is gone).
    pub fn take_device(&mut self, device: &DeviceKey, out: &mut Vec<RawEvent>) {
        let (gone, keep): (Vec<_>, Vec<_>) =
            self.pending.drain(..).partition(|p| &p.device == device);
        self.pending = keep;
        out.extend(gone);
    }

    /// When the next pending release matures, if any. Lets a caller sleep precisely.
    pub fn next_deadline(&self) -> Option<Timestamp> {
        self.pending.iter().map(|p| p.timestamp + self.window).min()
    }

    /// Whether a release of this control is waiting in the window.
    pub fn is_pending(&self, device: &DeviceKey, control: &Control) -> bool {
        self.pending
            .iter()
            .any(|p| &p.device == device && &p.control == control)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ev(pressed: bool, ms: u64, button: u16) -> RawEvent {
        RawEvent {
            device: DeviceKey::Hid {
                vid: 0x03EB,
                pid: 0x8041,
                instance: None,
            },
            control: Control::Button(button),
            pressed,
            timestamp: Timestamp::from_millis(ms),
        }
    }

    #[test]
    fn press_passes_immediately() {
        let mut d = Debouncer::default();
        let mut out = vec![];
        d.push(ev(true, 100, 4), &mut out);
        assert_eq!(out, vec![ev(true, 100, 4)]);
    }

    #[test]
    fn one_ms_chatter_vanishes() {
        let mut d = Debouncer::default();
        let mut out = vec![];
        d.push(ev(true, 100, 12), &mut out);
        d.push(ev(false, 150, 12), &mut out);
        d.push(ev(true, 151, 12), &mut out);
        d.push(ev(false, 152, 12), &mut out);
        d.push(ev(true, 153, 12), &mut out);
        d.poll(Timestamp::from_millis(1000), &mut out);
        assert_eq!(
            out,
            vec![ev(true, 100, 12)],
            "still held: nothing but the first press"
        );
        // Real release later.
        d.push(ev(false, 1200, 12), &mut out);
        assert_eq!(out.len(), 1);
        d.poll(Timestamp::from_millis(1219), &mut out);
        assert_eq!(out.len(), 1, "not matured yet");
        assert_eq!(d.next_deadline(), Some(Timestamp::from_millis(1220)));
        d.poll(Timestamp::from_millis(1220), &mut out);
        assert_eq!(
            out,
            vec![ev(true, 100, 12), ev(false, 1200, 12)],
            "keeps true release time"
        );
        assert_eq!(d.next_deadline(), None);
    }

    #[test]
    fn release_then_press_after_window_is_two_presses() {
        let mut d = Debouncer::default();
        let mut out = vec![];
        d.push(ev(true, 0, 1), &mut out);
        d.push(ev(false, 10, 1), &mut out);
        // Pushing a later event flushes the matured release first.
        d.push(ev(true, 40, 1), &mut out);
        assert_eq!(out, vec![ev(true, 0, 1), ev(false, 10, 1), ev(true, 40, 1)]);
    }

    #[test]
    fn controls_are_independent() {
        let mut d = Debouncer::default();
        let mut out = vec![];
        d.push(ev(true, 0, 1), &mut out);
        d.push(ev(true, 0, 2), &mut out);
        d.push(ev(false, 5, 1), &mut out);
        d.push(ev(true, 6, 2), &mut out); // repeated press on another control passes
        assert!(d.is_pending(&ev(true, 0, 1).device, &Control::Button(1)));
        d.push(ev(true, 7, 1), &mut out); // bounce on 1 cancelled
        assert_eq!(out, vec![ev(true, 0, 1), ev(true, 0, 2), ev(true, 6, 2)]);
    }

    #[test]
    fn zero_window_and_flush() {
        let mut d = Debouncer::new(Duration::ZERO);
        let mut out = vec![];
        d.push(ev(false, 5, 1), &mut out);
        assert_eq!(out, vec![ev(false, 5, 1)]);

        let mut d = Debouncer::default();
        let mut out = vec![];
        d.push(ev(false, 5, 1), &mut out);
        d.push(ev(false, 6, 1), &mut out); // duplicate release ignored
        let mut tmp = vec![];
        d.take_device(&DeviceKey::Keyboard, &mut tmp);
        assert!(tmp.is_empty());
        d.flush(&mut out);
        assert_eq!(out, vec![ev(false, 5, 1)]);
    }
}
