//! stepcraft-input: device registry, binding resolution and debounce, with
//! SDL3 and Windows raw HID backends. See "Input" and "Play modes" in
//! docs/SPEC.md.
//!
//! Data flow:
//!
//! ```text
//! backend (SDL3 / raw HID / mock)   DeviceRegistry: stable DeviceKeys, XInput dedupe
//!     │ RawEvent { device, control, pressed, timestamp }
//!     ▼
//! Debouncer      release-only, default 20 ms: presses pass with zero added latency
//!     ▼
//! Resolver       BindingTable + PlayMode + layer → ActionEvent { player, side, action, .. }
//! ```
//!
//! [`InputPipeline`] bundles the debouncer and resolver. Hold and double-tap
//! detection live in `stepcraft-gameplay`.
//!
//! The core is pure and platform-free; platform code is confined to
//! [`backend`] modules behind cargo features.

pub mod backend;
pub mod debounce;
pub mod event;
pub mod hint;
pub mod known;
pub mod mouse;
pub mod names;
pub mod registry;
pub mod resolver;
pub mod time;

pub use backend::mock::MockBackend;
pub use backend::{HeldControls, InputBackend};
pub use debounce::{Debouncer, DEFAULT_DEBOUNCE};
pub use event::{column, ActionEvent, RawEvent, Stamp};
pub use hint::footer_hint;
pub use known::{known_device, KnownDevice, KNOWN_DEVICES};
pub use mouse::{
    open_mouse_source, spin_rows, MouseInfo, MouseMotion, MouseSource, Spinner, WheelAccel,
};
pub use names::{control_name, key_display_name, pad_button_name};
pub use registry::{
    is_pacto_encoder, BackendId, DescriptorKind, DeviceDescriptor, DeviceInfo, DeviceRegistry,
    Role, MAX_PLAYERS,
};
pub use resolver::{Resolver, Target, ALL_ACTIONS};
pub use time::{MonotonicClock, Timestamp};

use stepcraft_config::bindings::{BindingTable, PlayMode};

/// Debouncer + resolver: raw events in, action events out.
#[derive(Debug, Clone)]
pub struct InputPipeline {
    pub debouncer: Debouncer,
    pub resolver: Resolver,
    scratch: Vec<RawEvent>,
}

impl InputPipeline {
    /// A pipeline with the default 20 ms release debounce, in the game layer.
    pub fn new(table: BindingTable, mode: PlayMode) -> Self {
        InputPipeline {
            debouncer: Debouncer::default(),
            resolver: Resolver::new(table, mode),
            scratch: Vec::new(),
        }
    }

    /// Feeds raw events (in time order) and resolves whatever passes the debouncer.
    pub fn push(&mut self, raw: &[RawEvent], out: &mut Vec<ActionEvent>) {
        for ev in raw {
            self.debouncer.push(ev.clone(), &mut self.scratch);
        }
        self.drain(out);
    }

    /// Flushes releases whose debounce window ended by `now`. Call every frame
    /// (or at [`Debouncer::next_deadline`]).
    pub fn poll(&mut self, now: Timestamp, out: &mut Vec<ActionEvent>) {
        self.debouncer.poll(now, &mut self.scratch);
        self.drain(out);
    }

    /// Polls a backend, then flushes matured releases at `now`.
    pub fn update(
        &mut self,
        backend: &mut dyn InputBackend,
        now: Timestamp,
        out: &mut Vec<ActionEvent>,
    ) {
        let mut raw = Vec::new();
        backend.poll(&mut raw);
        self.push(&raw, out);
        self.poll(now, out);
    }

    /// Releases everything immediately (focus loss, screen change).
    pub fn release_all(&mut self, now: Timestamp, out: &mut Vec<ActionEvent>) {
        self.debouncer.flush(&mut self.scratch);
        self.drain(out);
        self.resolver.release_all(now, out);
    }

    fn drain(&mut self, out: &mut Vec<ActionEvent>) {
        for ev in self.scratch.drain(..) {
            self.resolver.resolve(&ev, out);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use stepcraft_config::bindings::{Action, Control, PadButton};

    /// The user's real setup: an L-TEK with chattering Start/Down plus an
    /// XInput arcade stick, both live at once in SOLO.
    #[test]
    fn ltek_and_xinput_together_without_fighting() {
        let mut backend = MockBackend::new();
        backend.connect(DeviceDescriptor {
            backend_id: 10,
            name: "L-TEK".into(),
            vid: 0x03EB,
            pid: 0x8041,
            serial: Some("LT1".into()),
            path: None,
            kind: DescriptorKind::Hid { is_xinput: false },
        });
        backend.connect(DeviceDescriptor {
            backend_id: 20,
            name: "8BitDo Arcade Stick".into(),
            vid: 0x2DC8,
            pid: 0x901A,
            serial: None,
            path: None,
            kind: DescriptorKind::XInput { slot: Some(0) },
        });
        let mut p = InputPipeline::new(
            stepcraft_config::bindings::BindingTable::defaults(),
            PlayMode::Solo,
        );
        let ms = Timestamp::from_millis;
        let mut out = vec![];

        // Pad Down with 1 ms chatter while the stick holds Down too.
        backend.press(10, Control::Button(4), ms(100));
        backend.press(20, Control::Pad(PadButton::South), ms(101));
        backend.release(10, Control::Button(4), ms(150));
        backend.press(10, Control::Button(4), ms(151));
        p.update(&mut backend, ms(160), &mut out);
        assert_eq!(
            out,
            vec![ActionEvent {
                player: 1,
                side: 0,
                action: Action::Down,
                pressed: true,
                timestamp: ms(100)
            }]
        );
        out.clear();

        // Stick lets go; pad still down → no release.
        backend.release(20, Control::Pad(PadButton::South), ms(200));
        p.update(&mut backend, ms(300), &mut out);
        assert!(out.is_empty());

        // Pad lets go → one release with the true time, after the window.
        backend.release(10, Control::Button(4), ms(400));
        p.update(&mut backend, ms(410), &mut out);
        assert!(out.is_empty());
        p.poll(ms(420), &mut out);
        assert_eq!(
            out,
            vec![ActionEvent {
                player: 1,
                side: 0,
                action: Action::Down,
                pressed: false,
                timestamp: ms(400)
            }]
        );
        out.clear();

        // Start held on the pad, focus lost.
        backend.press(10, Control::Button(12), ms(500));
        p.update(&mut backend, ms(500), &mut out);
        out.clear();
        p.release_all(ms(600), &mut out);
        assert_eq!(
            out,
            vec![ActionEvent {
                player: 1,
                side: 0,
                action: Action::Start,
                pressed: false,
                timestamp: ms(600)
            }]
        );
    }
}
