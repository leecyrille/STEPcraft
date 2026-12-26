//! Input backends: platform code that produces [`RawEvent`]s.
//!
//! Each backend owns a [`DeviceRegistry`] and only emits events from devices
//! the registry accepts (so XInput duplicates never leak through). When a
//! device disconnects, the backend emits releases for its held controls.

use stepcraft_config::bindings::{Control, DeviceKey};

use crate::event::RawEvent;
use crate::registry::DeviceRegistry;
use crate::time::Timestamp;

#[cfg(target_os = "linux")]
pub mod evdev;
pub mod mock;
#[cfg(feature = "sdl")]
mod poller;
#[cfg(feature = "rawhid")]
pub mod rawhid;
#[cfg(windows)]
pub mod rawinput;
#[cfg(feature = "sdl")]
pub mod sdl;

/// Windows marks the HID face of an XInput controller with `IG_` in its
/// device path; SDL's own XInput driver uses paths starting `XInput#`.
pub fn looks_like_xinput(path: &str) -> bool {
    let p = path.to_ascii_uppercase();
    p.contains("&IG_") || p.starts_with("XINPUT#")
}

/// A source of raw input events.
pub trait InputBackend {
    /// Short backend name for logs ("sdl", "mock", ...).
    fn name(&self) -> &str;
    /// Appends every event received since the last poll, in time order.
    fn poll(&mut self, out: &mut Vec<RawEvent>);
    /// Connected devices.
    fn devices(&self) -> &DeviceRegistry;
}

/// Tracks which controls are down, so a backend can release them when a
/// device disappears and drop duplicate state reports.
#[derive(Debug, Default, Clone)]
pub struct HeldControls {
    /// Held controls in press order (small: a handful at a time).
    held: Vec<(DeviceKey, Control)>,
}

impl HeldControls {
    /// Records a state change. Returns false if it changes nothing (a
    /// duplicate press or a release of a control that wasn't down).
    pub fn update(&mut self, device: &DeviceKey, control: &Control, pressed: bool) -> bool {
        let pos = self
            .held
            .iter()
            .position(|(d, c)| d == device && c == control);
        match (pressed, pos) {
            (true, None) => {
                self.held.push((device.clone(), control.clone()));
                true
            }
            (false, Some(i)) => {
                self.held.remove(i);
                true
            }
            _ => false,
        }
    }

    /// Emits releases for every held control of `device`.
    pub fn release_device(
        &mut self,
        device: &DeviceKey,
        timestamp: Timestamp,
        out: &mut Vec<RawEvent>,
    ) {
        self.held.retain(|(d, c)| {
            if d == device {
                out.push(RawEvent::release(d.clone(), c.clone(), timestamp));
                false
            } else {
                true
            }
        });
    }

    pub fn is_down(&self, device: &DeviceKey, control: &Control) -> bool {
        self.held.iter().any(|(d, c)| d == device && c == control)
    }
}
