//! Linux per-device mouse motion from evdev (`/dev/input/event*`).
//!
//! Pure std: device info comes from sysfs (`/sys/class/input/eventN/device`)
//! and each mouse is read by a small blocking thread that forwards `REL_X` /
//! `REL_Y` to a channel. Nodes that can't be opened (no `input` group) are
//! skipped. The device is never grabbed, so the pointer keeps working.

use std::collections::HashMap;
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::Instant;

use crate::mouse::{MouseInfo, MouseMotion, MouseSource};

const EV_REL: u16 = 2;
const REL_X: u16 = 0;
const REL_Y: u16 = 1;
/// `struct input_event`: a `timeval` (two `long`s), then type, code, value.
const EVENT_SIZE: usize = 2 * std::mem::size_of::<usize>() + 8;
/// How often to look for new mice.
const RESCAN_SECS: u64 = 2;

/// One decoded `input_event` (type, code, value).
pub fn parse_events(buf: &[u8]) -> impl Iterator<Item = (u16, u16, i32)> + '_ {
    let off = EVENT_SIZE - 8;
    buf.chunks_exact(EVENT_SIZE).map(move |e| {
        let ty = u16::from_ne_bytes([e[off], e[off + 1]]);
        let code = u16::from_ne_bytes([e[off + 2], e[off + 3]]);
        let value = i32::from_ne_bytes([e[off + 4], e[off + 5], e[off + 6], e[off + 7]]);
        (ty, code, value)
    })
}

/// True if a sysfs `capabilities/rel` bitmask (hex words, most significant
/// first) has both REL_X and REL_Y.
pub fn has_rel_xy(caps: &str) -> bool {
    caps.split_whitespace()
        .last()
        .and_then(|w| u64::from_str_radix(w, 16).ok())
        .is_some_and(|bits| bits & 0b11 == 0b11)
}

fn read_trim(p: &Path) -> Option<String> {
    std::fs::read_to_string(p)
        .ok()
        .map(|s| s.trim().to_string())
}

/// Mice listed in sysfs: (event number, info).
fn scan() -> Vec<(u32, MouseInfo)> {
    let mut out = Vec::new();
    let Ok(dir) = std::fs::read_dir("/sys/class/input") else {
        return out;
    };
    for e in dir.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        let Some(n) = name
            .strip_prefix("event")
            .and_then(|n| n.parse::<u32>().ok())
        else {
            continue;
        };
        let dev = e.path().join("device");
        if !read_trim(&dev.join("capabilities/rel")).is_some_and(|c| has_rel_xy(&c)) {
            continue;
        }
        let hex = |f: &str| {
            read_trim(&dev.join("id").join(f)).and_then(|s| u16::from_str_radix(&s, 16).ok())
        };
        out.push((
            n,
            MouseInfo {
                backend_id: u64::from(n),
                name: read_trim(&dev.join("name")).unwrap_or_else(|| format!("Mouse {n}")),
                vid: hex("vendor").unwrap_or(0),
                pid: hex("product").unwrap_or(0),
                path: Some(format!("/dev/input/event{n}")),
            },
        ));
    }
    out.sort_by_key(|(n, _)| *n);
    out
}

/// evdev mouse reader. See the module docs.
pub struct EvdevMice {
    devices: Vec<MouseInfo>,
    /// Event numbers with a running reader thread.
    readers: HashMap<u32, ()>,
    tx: Sender<Msg>,
    rx: Receiver<Msg>,
    last_scan: Option<Instant>,
}

enum Msg {
    Motion(MouseMotion),
    Gone(u32),
}

impl EvdevMice {
    /// Scans now; reader threads start for every mouse that can be opened.
    pub fn start() -> Self {
        let (tx, rx) = mpsc::channel();
        let mut s = EvdevMice {
            devices: Vec::new(),
            readers: HashMap::new(),
            tx,
            rx,
            last_scan: None,
        };
        s.rescan();
        s
    }

    fn rescan(&mut self) {
        self.last_scan = Some(Instant::now());
        for (n, info) in scan() {
            if self.readers.contains_key(&n) {
                continue;
            }
            let path = PathBuf::from(format!("/dev/input/event{n}"));
            let file = match File::open(&path) {
                Ok(f) => f,
                Err(e) => {
                    log::debug!("mouse {}: {e}", path.display());
                    continue;
                }
            };
            log::info!("mouse: {info} ({})", path.display());
            let tx = self.tx.clone();
            let spawned = std::thread::Builder::new()
                .name(format!("evdev-mouse-{n}"))
                .spawn(move || reader(file, n, tx));
            if spawned.is_ok() {
                self.readers.insert(n, ());
                self.devices.push(info);
            }
        }
    }
}

fn reader(mut file: File, n: u32, tx: Sender<Msg>) {
    let mut buf = vec![0u8; EVENT_SIZE * 64];
    let (mut dx, mut dy) = (0i32, 0i32);
    loop {
        let len = match file.read(&mut buf) {
            Ok(0) | Err(_) => {
                let _ = tx.send(Msg::Gone(n));
                return;
            }
            Ok(l) => l,
        };
        for (ty, code, value) in parse_events(&buf[..len - len % EVENT_SIZE]) {
            match (ty, code) {
                (EV_REL, REL_X) => dx += value,
                (EV_REL, REL_Y) => dy += value,
                // EV_SYN closes a packet.
                (0, _) if dx != 0 || dy != 0 => {
                    let m = MouseMotion {
                        backend_id: u64::from(n),
                        dx: dx as f32,
                        dy: dy as f32,
                    };
                    (dx, dy) = (0, 0);
                    if tx.send(Msg::Motion(m)).is_err() {
                        return;
                    }
                }
                _ => {}
            }
        }
    }
}

impl MouseSource for EvdevMice {
    fn name(&self) -> &str {
        "evdev"
    }

    fn devices(&self) -> &[MouseInfo] {
        &self.devices
    }

    fn poll(&mut self, out: &mut Vec<MouseMotion>) {
        while let Ok(m) = self.rx.try_recv() {
            match m {
                Msg::Motion(m) => out.push(m),
                Msg::Gone(n) => {
                    self.readers.remove(&n);
                    self.devices.retain(|d| d.backend_id != u64::from(n));
                }
            }
        }
        if self
            .last_scan
            .is_none_or(|t| t.elapsed().as_secs() >= RESCAN_SECS)
        {
            self.rescan();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn event(ty: u16, code: u16, value: i32) -> Vec<u8> {
        let mut v = vec![0u8; EVENT_SIZE - 8];
        v.extend(ty.to_ne_bytes());
        v.extend(code.to_ne_bytes());
        v.extend(value.to_ne_bytes());
        v
    }

    #[test]
    fn decodes_input_events() {
        let mut buf = event(EV_REL, REL_X, -3);
        buf.extend(event(EV_REL, REL_Y, 7));
        buf.extend(event(0, 0, 0));
        let evs: Vec<_> = parse_events(&buf).collect();
        assert_eq!(evs, vec![(2, 0, -3), (2, 1, 7), (0, 0, 0)]);
    }

    #[test]
    fn rel_capabilities() {
        assert!(has_rel_xy("1803"));
        assert!(has_rel_xy("0 143"));
        assert!(!has_rel_xy("0"));
        assert!(!has_rel_xy("100"));
    }
}
