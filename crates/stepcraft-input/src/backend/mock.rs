//! A scriptable backend for tests and headless runs.

use stepcraft_config::bindings::Control;

use super::{HeldControls, InputBackend};
use crate::event::RawEvent;
use crate::registry::{BackendId, DeviceDescriptor, DeviceRegistry};
use crate::time::Timestamp;

/// Backend driven by method calls. Behaves like a real backend: events from
/// unknown or suppressed devices are dropped, duplicate state reports are
/// filtered, and disconnecting releases held controls.
#[derive(Debug, Default)]
pub struct MockBackend {
    registry: DeviceRegistry,
    held: HeldControls,
    queue: Vec<RawEvent>,
}

impl MockBackend {
    pub fn new() -> Self {
        Self::default()
    }

    /// Plugs a device in. Returns its key, or `None` if suppressed.
    pub fn connect(
        &mut self,
        desc: DeviceDescriptor,
    ) -> Option<stepcraft_config::bindings::DeviceKey> {
        let key = self.registry.connect(desc);
        self.release_rekeyed(Timestamp::ZERO);
        key
    }

    /// Sets per-device player overrides (`settings.input.devices`).
    pub fn set_rules(&mut self, rules: &[stepcraft_config::DeviceRule], timestamp: Timestamp) {
        self.registry.set_rules(rules);
        self.release_rekeyed(timestamp);
    }

    fn release_rekeyed(&mut self, timestamp: Timestamp) {
        for key in self.registry.take_rekeyed() {
            self.held.release_device(&key, timestamp, &mut self.queue);
        }
    }

    /// Unplugs a device, releasing whatever it held.
    pub fn disconnect(&mut self, backend_id: BackendId, timestamp: Timestamp) {
        if let Some(key) = self.registry.key_for(backend_id).cloned() {
            self.held.release_device(&key, timestamp, &mut self.queue);
        }
        self.registry.disconnect(backend_id);
        self.release_rekeyed(timestamp);
    }

    /// Reports a control changing state on a device.
    pub fn set(
        &mut self,
        backend_id: BackendId,
        control: Control,
        pressed: bool,
        timestamp: Timestamp,
    ) {
        let Some(key) = self.registry.key_for(backend_id).cloned() else {
            return;
        };
        if self.held.update(&key, &control, pressed) {
            self.queue.push(RawEvent {
                device: key,
                control,
                pressed,
                timestamp,
            });
        }
    }

    pub fn press(&mut self, backend_id: BackendId, control: Control, timestamp: Timestamp) {
        self.set(backend_id, control, true, timestamp);
    }

    pub fn release(&mut self, backend_id: BackendId, control: Control, timestamp: Timestamp) {
        self.set(backend_id, control, false, timestamp);
    }
}

impl InputBackend for MockBackend {
    fn name(&self) -> &str {
        "mock"
    }

    fn poll(&mut self, out: &mut Vec<RawEvent>) {
        out.append(&mut self.queue);
    }

    fn devices(&self) -> &DeviceRegistry {
        &self.registry
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::registry::DescriptorKind;
    use stepcraft_config::bindings::{DeviceKey, PadButton};

    fn desc(id: BackendId, vid: u16, pid: u16, kind: DescriptorKind) -> DeviceDescriptor {
        DeviceDescriptor {
            backend_id: id,
            name: "x".into(),
            vid,
            pid,
            serial: None,
            path: None,
            kind,
        }
    }

    #[test]
    fn suppressed_devices_emit_nothing_and_unplug_releases() {
        let mut m = MockBackend::new();
        let pad = m
            .connect(desc(
                1,
                0x045E,
                0x028E,
                DescriptorKind::XInput { slot: Some(0) },
            ))
            .unwrap();
        assert!(m
            .connect(desc(
                2,
                0x045E,
                0x028E,
                DescriptorKind::Hid { is_xinput: false }
            ))
            .is_none());
        let t = Timestamp::from_millis(1);
        m.press(1, Control::Pad(PadButton::South), t);
        m.press(1, Control::Pad(PadButton::South), t); // duplicate
        m.press(2, Control::Button(1), t); // DirectInput face of the same pad
        m.press(99, Control::Button(1), t); // unknown device
        m.disconnect(1, Timestamp::from_millis(2));
        let mut out = vec![];
        m.poll(&mut out);
        assert_eq!(
            out,
            vec![
                RawEvent::press(pad.clone(), Control::Pad(PadButton::South), t),
                RawEvent::release(
                    pad,
                    Control::Pad(PadButton::South),
                    Timestamp::from_millis(2)
                ),
            ]
        );
        assert_eq!(m.name(), "mock");
        assert_eq!(
            m.devices().devices().count(),
            1,
            "HID face reappears once XInput is gone"
        );
        assert!(matches!(
            m.devices().devices().next().unwrap().key,
            DeviceKey::Hid { .. }
        ));
    }
}
