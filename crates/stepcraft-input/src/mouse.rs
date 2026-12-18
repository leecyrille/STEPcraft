//! Mice and trackballs: per-device identity (USB VID/PID), raw per-device
//! motion, and the arcade-spinner model that turns a trackball's motion into
//! song-wheel rows (docs/SPEC.md "Mouse").
//!
//! The OS merges every mouse into one pointer, and SDL3 only reports which
//! mouse moved while in relative mode. So per-device motion comes from a
//! small platform reader behind [`MouseSource`]:
//!
//! * Windows: Raw Input on a message-only window in its own thread
//!   ([`RIDI_DEVICENAME`] gives the HID path with `VID_xxxx&PID_xxxx`). SDL's
//!   mouse ids on Windows are the same raw-input handles, so names SDL
//!   reports for a mouse can be matched by [`MouseInfo::backend_id`].
//! * Linux: evdev (`/dev/input/event*` with `REL_X`/`REL_Y`), VID/PID from
//!   sysfs. Needs read access to the event nodes (the `input` group); without
//!   it the list is empty and the spinner is simply unavailable.
//! * Elsewhere: none (the list is empty).
//!
//! Readers never grab the device, so a spinner still moves the OS pointer;
//! the game keeps its own pointer still while a spinner is turning.
//!
//! [`RIDI_DEVICENAME`]: https://learn.microsoft.com/windows/win32/api/winuser/nf-winuser-getrawinputdeviceinfow

use std::fmt;

/// A connected mouse or trackball.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MouseInfo {
    /// Source-local id (Windows raw-input handle, Linux event node number).
    pub backend_id: u64,
    /// Product name if known.
    pub name: String,
    /// USB vendor id (0 if unknown).
    pub vid: u16,
    /// USB product id (0 if unknown).
    pub pid: u16,
    /// OS device path.
    pub path: Option<String>,
}

impl MouseInfo {
    /// True if VID/PID are known (only those can be mapped as spinners).
    pub fn has_ids(&self) -> bool {
        self.vid != 0 || self.pid != 0
    }
}

impl fmt::Display for MouseInfo {
    /// `Logitech Trackman 046D:C408`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.has_ids() {
            write!(f, "{} {:04X}:{:04X}", self.name, self.vid, self.pid)
        } else {
            write!(f, "{}", self.name)
        }
    }
}

/// Relative motion from one mouse, in device counts.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MouseMotion {
    pub backend_id: u64,
    pub dx: f32,
    pub dy: f32,
}

/// A per-device mouse reader.
pub trait MouseSource {
    fn name(&self) -> &str;
    /// Connected mice (refreshed by [`MouseSource::poll`] on hotplug).
    fn devices(&self) -> &[MouseInfo];
    /// Motion since the last poll, in arrival order.
    fn poll(&mut self, out: &mut Vec<MouseMotion>);
}

/// A source with no devices.
#[derive(Debug, Default)]
pub struct NoMice;

impl MouseSource for NoMice {
    fn name(&self) -> &str {
        "none"
    }
    fn devices(&self) -> &[MouseInfo] {
        &[]
    }
    fn poll(&mut self, _out: &mut Vec<MouseMotion>) {}
}

/// Opens this platform's per-device mouse reader (or [`NoMice`]).
pub fn open_mouse_source() -> Box<dyn MouseSource> {
    #[cfg(windows)]
    {
        match crate::backend::rawinput::RawInputMice::start() {
            Ok(s) => return Box::new(s),
            Err(e) => log::warn!("raw input mice unavailable: {e}"),
        }
    }
    #[cfg(target_os = "linux")]
    {
        return Box::new(crate::backend::evdev::EvdevMice::start());
    }
    #[allow(unreachable_code)]
    Box::new(NoMice)
}

/// Parses `VID_046D&PID_C408` (any case, anywhere in a device path).
pub fn parse_vid_pid(path: &str) -> Option<(u16, u16)> {
    let up = path.to_ascii_uppercase();
    let hex = |key: &str| -> Option<u16> {
        let i = up.find(key)? + key.len();
        u16::from_str_radix(up.get(i..i + 4)?, 16).ok()
    };
    Some((hex("VID_")?, hex("PID_")?))
}

// ---- spinner model ---------------------------------------------------------------

/// Counts of motion per row at speed 1.0.
pub const COUNTS_PER_ROW: f32 = 100.0;
/// No motion for this long and the spinner starts coasting.
const COAST_AFTER: f64 = 0.06;
/// Coasting slows with this time constant (seconds).
const FRICTION_TAU: f32 = 0.35;
/// Below this speed (rows/s) coasting stops.
const MIN_COAST: f32 = 6.0;
/// A flick must reach this speed (rows/s) to coast at all.
const FLICK: f32 = 12.0;
/// Fastest coast (rows/s).
const MAX_SPEED: f32 = 120.0;

/// Arcade-spinner feel for the song wheel: while the trackball turns the
/// wheel follows it exactly; when a fast flick stops, the wheel keeps going
/// and slows down like a heavy spinner.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Spinner {
    /// Fractional rows not yet emitted.
    pos: f32,
    /// Smoothed rows per second.
    vel: f32,
    last_motion: Option<f64>,
    coasting: bool,
}

impl Spinner {
    /// Motion of `rows` (already scaled by speed) at time `now` (seconds).
    pub fn motion(&mut self, rows: f32, now: f64) {
        if rows == 0.0 {
            return;
        }
        // A turn against the coast stops it dead, like a hand on the wheel.
        if self.coasting && rows.signum() != self.vel.signum() {
            self.vel = 0.0;
            self.pos = 0.0;
        }
        self.coasting = false;
        let dt = self
            .last_motion
            .map_or(0.016, |t| (now - t).clamp(0.001, 0.1)) as f32;
        let inst = (rows / dt).clamp(-MAX_SPEED, MAX_SPEED);
        let a = (dt / 0.05).min(1.0);
        self.vel += (inst - self.vel) * a;
        self.last_motion = Some(now);
        self.pos += rows;
    }

    /// Advances to `now` by `dt` seconds; returns whole rows to move
    /// (positive = down the list).
    pub fn update(&mut self, now: f64, dt: f64) -> i32 {
        let idle = self.last_motion.is_none_or(|t| now - t > COAST_AFTER);
        if idle {
            if !self.coasting && self.vel.abs() >= FLICK {
                self.coasting = true;
            }
            if self.coasting {
                self.pos += self.vel * dt as f32;
                self.vel *= (-(dt as f32) / FRICTION_TAU).exp();
                if self.vel.abs() < MIN_COAST {
                    self.coasting = false;
                    self.vel = 0.0;
                }
            } else {
                self.vel = 0.0;
            }
        }
        let whole = self.pos.trunc();
        self.pos -= whole;
        whole as i32
    }

    /// Stops any coasting (e.g. on screen change).
    pub fn stop(&mut self) {
        *self = Spinner::default();
    }

    /// True while coasting after a flick.
    pub fn coasting(&self) -> bool {
        self.coasting
    }
}

/// Rows for a motion from a mapped spinner.
pub fn spin_rows(m: &MouseMotion, dev: &stepcraft_config::SpinDevice) -> f32 {
    let raw = match dev.axis {
        stepcraft_config::SpinAxis::X => m.dx,
        stepcraft_config::SpinAxis::Y => m.dy,
    };
    let sign = if dev.invert { -1.0 } else { 1.0 };
    raw * sign * dev.speed.max(0.0) / COUNTS_PER_ROW
}

// ---- scroll wheel acceleration ---------------------------------------------------------

/// Mouse-wheel acceleration: one notch is one row, and fast flicks speed up
/// so a long spin crosses a whole pack in about a second.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct WheelAccel {
    /// Notches per second, smoothed.
    rate: f32,
    last: Option<f64>,
    frac: f32,
}

impl WheelAccel {
    /// `notches` of wheel (signed, may be fractional for smooth wheels) at
    /// `now`; returns whole rows to move.
    pub fn notches(&mut self, notches: f32, now: f64) -> i32 {
        if notches == 0.0 {
            return 0;
        }
        let dt = self.last.map_or(1.0, |t| (now - t).max(0.001)) as f32;
        if dt > 0.25 {
            self.rate = 0.0;
        }
        let inst = notches.abs() / dt;
        self.rate += (inst.min(200.0) - self.rate) * (dt / 0.08).min(1.0);
        self.last = Some(now);
        // 1x up to 10 notches/s, then grows to 12x at ~60 notches/s.
        let gain = (1.0 + (self.rate - 10.0).max(0.0) * 0.22).min(12.0);
        self.frac += notches * gain;
        let whole = self.frac.trunc();
        self.frac -= whole;
        whole as i32
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use stepcraft_config::{SpinAxis, SpinDevice};

    #[test]
    fn vid_pid_from_paths() {
        assert_eq!(
            parse_vid_pid(r"\\?\HID#VID_046D&PID_C408#7&1a2b&0&0000#{378de44c}"),
            Some((0x046D, 0xC408))
        );
        assert_eq!(
            parse_vid_pid("hid#vid_03eb&pid_8041"),
            Some((0x03EB, 0x8041))
        );
        assert_eq!(parse_vid_pid(r"\\?\ACPI#PNP0F13#4&22f5829e"), None);
    }

    #[test]
    fn spinner_follows_then_coasts_then_stops() {
        let mut s = Spinner::default();
        let mut t = 0.0;
        let mut moved = 0;
        // A fast turn: 1 row per 16 ms frame (~60 rows/s) for 10 frames.
        for _ in 0..10 {
            t += 0.016;
            s.motion(1.0, t);
            moved += s.update(t, 0.016);
        }
        assert_eq!(moved, 10, "follows the hand exactly");
        // Let go: it keeps going, slows, and stops.
        let mut coast = 0;
        for _ in 0..300 {
            t += 0.016;
            coast += s.update(t, 0.016);
        }
        assert!(coast > 5, "coasts after a flick: {coast}");
        assert!(coast < 40, "and stops: {coast}");
        assert!(!s.coasting());
        assert_eq!(s.update(t + 1.0, 0.016), 0);
    }

    #[test]
    fn slow_turn_does_not_coast_and_reverse_stops() {
        let mut s = Spinner::default();
        let mut t = 0.0;
        let mut moved = 0;
        for _ in 0..30 {
            t += 0.05;
            s.motion(0.2, t); // 4 rows/s
            moved += s.update(t, 0.05);
        }
        assert_eq!(moved, 6);
        for _ in 0..20 {
            t += 0.05;
            moved += s.update(t, 0.05);
        }
        assert_eq!(moved, 6, "no coast after a slow turn");
        // Flick down, then turn back up: the coast stops at once.
        for _ in 0..5 {
            t += 0.016;
            s.motion(1.5, t);
            s.update(t, 0.016);
        }
        t += 0.1;
        s.update(t, 0.1);
        assert!(s.coasting());
        s.motion(-0.1, t + 0.01);
        assert!(!s.coasting());
    }

    #[test]
    fn spin_rows_axis_speed_invert() {
        let m = MouseMotion {
            backend_id: 1,
            dx: 50.0,
            dy: -200.0,
        };
        let mut d = SpinDevice::new(1, 2);
        assert_eq!(spin_rows(&m, &d), -2.0);
        d.axis = SpinAxis::X;
        d.speed = 2.0;
        assert_eq!(spin_rows(&m, &d), 1.0);
        d.invert = true;
        assert_eq!(spin_rows(&m, &d), -1.0);
    }

    #[test]
    fn wheel_accelerates_on_fast_flicks() {
        let mut w = WheelAccel::default();
        // Slow notches: one row each.
        let mut rows = 0;
        for i in 0..5 {
            rows += w.notches(1.0, f64::from(i) * 0.5);
        }
        assert_eq!(rows, 5);
        // A fast flick: 40 notches in 0.4 s moves far more than 40 rows.
        let mut w = WheelAccel::default();
        let mut rows = 0;
        for i in 0..40 {
            rows += w.notches(-1.0, 10.0 + f64::from(i) * 0.01);
        }
        assert!(rows < -120, "{rows}");
    }
}
