//! One configured output: opening it, sending frames, reconnecting.

use std::fs::{File, OpenOptions};
use std::io::{self, Write};
use std::net::{SocketAddr, ToSocketAddrs, UdpSocket};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde::Serialize;
use stepcraft_config::LightsDriver;

use crate::leds::{render, segments, Palette, Segment};
use crate::state::LightState;
use crate::{e131, sextet, wled};

/// Seconds between attempts to reopen a failed output.
const RETRY: Duration = Duration::from_secs(2);
/// Network outputs resend at least this often so receivers don't time out.
const KEEPALIVE: Duration = Duration::from_secs(1);
/// WLED goes back to its own effects this long after the last packet.
const WLED_TIMEOUT_S: u8 = 2;
/// The E1.31 source name.
const SOURCE_NAME: &str = "STEPcraft";

/// What an output is doing, for Settings and MCP.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct OutputStatus {
    /// `SextetStream · serial COM3 @ 115200`...
    pub summary: String,
    /// Open and sending.
    pub connected: bool,
    /// The last open or write error.
    pub error: Option<String>,
    /// Frames sent since it was configured.
    pub frames: u64,
}

enum Sink {
    Stream(Box<dyn Write + Send>),
    Udp { socket: UdpSocket, to: SocketAddr },
}

pub(crate) struct Output {
    pub driver: LightsDriver,
    base: PathBuf,
    segs: Vec<Segment>,
    sink: Option<Sink>,
    error: Option<String>,
    last_try: Option<Instant>,
    last: Option<(LightState, Palette, Instant)>,
    frames: u64,
    seq: u8,
    cid: [u8; 16],
}

/// A per-run E1.31 component identifier (a random version 4 UUID).
fn new_cid() -> [u8; 16] {
    use std::collections::hash_map::RandomState;
    use std::hash::{BuildHasher, Hasher};
    let mut cid = [0u8; 16];
    for half in cid.chunks_mut(8) {
        let mut h = RandomState::new().build_hasher();
        h.write_u128(Instant::now().elapsed().as_nanos());
        half.copy_from_slice(&h.finish().to_le_bytes());
    }
    cid[6] = (cid[6] & 0x0F) | 0x40;
    cid[8] = (cid[8] & 0x3F) | 0x80;
    cid
}

/// The SextetStream file StepMania writes by default.
pub fn default_sextet_path() -> &'static str {
    if cfg!(windows) {
        r"\\.\pipe\StepMania-Lights-SextetStream"
    } else {
        "StepMania-Lights-SextetStream.out"
    }
}

fn open_stream_file(path: &Path) -> io::Result<File> {
    let mut o = OpenOptions::new();
    let pipe = path.to_string_lossy().starts_with(r"\\.\pipe\");
    if pipe {
        // Plain write access: on a Windows pipe the append right means
        // "create pipe instance", not "write".
        o.write(true);
    } else {
        o.append(true).create(true);
    }
    #[cfg(unix)]
    {
        // A FIFO with no reader: fail now (ENXIO) rather than block.
        use std::os::unix::fs::OpenOptionsExt;
        o.custom_flags(libc::O_NONBLOCK);
    }
    o.open(path)
}

impl Output {
    pub fn new(driver: LightsDriver, base: &Path) -> Output {
        let segs = match &driver {
            LightsDriver::Wled { map, leds, .. } | LightsDriver::E131 { map, leds, .. } => {
                segments(map, *leds)
            }
            _ => Vec::new(),
        };
        Output {
            driver,
            base: base.to_path_buf(),
            segs,
            sink: None,
            error: None,
            last_try: None,
            last: None,
            frames: 0,
            seq: 0,
            cid: new_cid(),
        }
    }

    pub fn status(&self) -> OutputStatus {
        OutputStatus {
            summary: self.driver.summary(),
            connected: self.sink.is_some(),
            error: self.error.clone(),
            frames: self.frames,
        }
    }

    fn open(&self) -> Result<Sink, String> {
        match &self.driver {
            LightsDriver::SextetFile { path } => {
                let p = if path.trim().is_empty() {
                    PathBuf::from(default_sextet_path())
                } else {
                    PathBuf::from(path)
                };
                let p = if p.is_relative() && !p.to_string_lossy().starts_with(r"\\") {
                    self.base.join(p)
                } else {
                    p
                };
                open_stream_file(&p)
                    .map(|f| Sink::Stream(Box::new(f)))
                    .map_err(|e| format!("{}: {e}", p.display()))
            }
            LightsDriver::SextetSerial { port, baud } => serialport::new(port, *baud)
                .timeout(Duration::from_millis(50))
                .open()
                .map(|s| Sink::Stream(Box::new(s)))
                .map_err(|e| format!("{port}: {e}")),
            LightsDriver::Wled { host, port, .. } => udp(host, *port, false),
            LightsDriver::E131 { host, universe, .. } => match host {
                Some(h) => udp(h, e131::PORT, false),
                None => udp(
                    &e131::multicast_addr(*universe).to_string(),
                    e131::PORT,
                    true,
                ),
            },
        }
    }

    /// Send `state` if it changed (or a keepalive is due), opening the
    /// output first when needed.
    pub fn update(&mut self, state: &LightState, palette: &Palette, now: Instant) {
        if self.sink.is_none() {
            if self.last_try.is_some_and(|t| now.duration_since(t) < RETRY) {
                return;
            }
            self.last_try = Some(now);
            match self.open() {
                Ok(s) => {
                    log::info!("lights: opened {}", self.driver.summary());
                    self.sink = Some(s);
                    self.error = None;
                    self.last = None;
                }
                Err(e) => {
                    if self.error.as_deref() != Some(e.as_str()) {
                        log::warn!("lights: {e}");
                    }
                    self.error = Some(e);
                    return;
                }
            }
        }
        let network = matches!(self.sink, Some(Sink::Udp { .. }));
        let due = match &self.last {
            None => true,
            Some((s, p, t)) => {
                s != state || p != palette || (network && now.duration_since(*t) >= KEEPALIVE)
            }
        };
        if !due {
            return;
        }
        match self.send(state, palette, WLED_TIMEOUT_S) {
            Ok(()) => {
                self.frames += 1;
                self.last = Some((*state, *palette, now));
            }
            Err(e)
                if matches!(
                    e.kind(),
                    io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                ) =>
            {
                // A slow pipe reader or serial device: drop this frame and
                // keep the change pending.
            }
            Err(e) => {
                let msg = format!("{}: {e}", self.driver.summary());
                log::warn!("lights: {msg}");
                self.error = Some(msg);
                self.sink = None;
                self.last_try = Some(now);
            }
        }
    }

    /// Everything off, once, before the output closes. WLED is told to go
    /// back to its own effects after a second.
    pub fn shut_down(&mut self, palette: &Palette) {
        if self.sink.is_some() {
            let _ = self.send(&LightState::OFF, palette, 1);
        }
        self.sink = None;
    }

    fn send(&mut self, state: &LightState, palette: &Palette, timeout: u8) -> io::Result<()> {
        let Some(sink) = self.sink.as_mut() else {
            return Ok(());
        };
        match sink {
            Sink::Stream(w) => {
                w.write_all(&sextet::encode(state))?;
                w.flush()
            }
            Sink::Udp { socket, to } => match &self.driver {
                LightsDriver::Wled { protocol, leds, .. } => {
                    let pixels = render(state, &self.segs, palette, *leds);
                    for p in wled::packets(*protocol, timeout, &pixels) {
                        socket.send_to(&p, *to)?;
                    }
                    Ok(())
                }
                LightsDriver::E131 {
                    host,
                    universe,
                    start_channel,
                    leds,
                    priority,
                    ..
                } => {
                    let pixels = render(state, &self.segs, palette, *leds);
                    for (u, data) in e131::universes(*universe, *start_channel, &pixels) {
                        let p = e131::packet(&self.cid, SOURCE_NAME, u, *priority, self.seq, &data);
                        // Multicast: each universe has its own group.
                        let dest = if host.is_none() {
                            SocketAddr::new(e131::multicast_addr(u).into(), e131::PORT)
                        } else {
                            *to
                        };
                        socket.send_to(&p, dest)?;
                    }
                    self.seq = self.seq.wrapping_add(1);
                    Ok(())
                }
                _ => Ok(()),
            },
        }
    }
}

fn udp(host: &str, port: u16, multicast: bool) -> Result<Sink, String> {
    let to = (host.trim(), port)
        .to_socket_addrs()
        .map_err(|e| format!("{host}: {e}"))?
        .find(SocketAddr::is_ipv4)
        .ok_or_else(|| format!("{host}: no IPv4 address"))?;
    let socket = UdpSocket::bind(("0.0.0.0", 0)).map_err(|e| format!("UDP socket: {e}"))?;
    if multicast {
        let _ = socket.set_multicast_ttl_v4(4);
    } else {
        let _ = socket.set_broadcast(true);
    }
    socket
        .set_nonblocking(true)
        .map_err(|e| format!("UDP socket: {e}"))?;
    Ok(Sink::Udp { socket, to })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::button;
    use stepcraft_config::WledProtocol;

    #[test]
    fn sextet_file_gets_a_line_per_change() {
        let dir = tempfile::tempdir().unwrap();
        let mut o = Output::new(
            LightsDriver::SextetFile {
                path: "lights.out".into(),
            },
            dir.path(),
        );
        let p = Palette::default();
        let t = Instant::now();
        let mut s = LightState::OFF;
        o.update(&s, &p, t);
        o.update(&s, &p, t + Duration::from_secs(5)); // unchanged: nothing
        s.pads[0][button::UP] = true;
        o.update(&s, &p, t + Duration::from_secs(6));
        o.shut_down(&p);
        let text = std::fs::read_to_string(dir.path().join("lights.out")).unwrap();
        assert_eq!(text, "@@@@@@@@@@@@@\n@@@D@@@@@@@@@\n@@@@@@@@@@@@@\n");
        assert_eq!(o.status().frames, 2);
    }

    #[test]
    fn wled_over_loopback() {
        let rx = UdpSocket::bind("127.0.0.1:0").unwrap();
        rx.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
        let mut o = Output::new(
            LightsDriver::Wled {
                host: "127.0.0.1".into(),
                port: rx.local_addr().unwrap().port(),
                protocol: WledProtocol::Drgb,
                leds: 14,
                map: Vec::new(),
            },
            Path::new("."),
        );
        let p = Palette::default();
        let mut s = LightState::OFF;
        s.pads[0][button::LEFT] = true;
        o.update(&s, &p, Instant::now());
        let mut buf = [0u8; 100];
        let n = rx.recv(&mut buf).unwrap();
        assert_eq!(n, 2 + 14 * 3);
        assert_eq!(&buf[..2], &[2, 2]);
        assert_eq!(&buf[2 + 6 * 3..2 + 7 * 3], &p.players[0]);
        assert!(o.status().connected);
    }

    #[test]
    fn e131_unicast_over_loopback() {
        let rx = UdpSocket::bind("127.0.0.1:0").unwrap();
        rx.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
        let port = rx.local_addr().unwrap().port();
        let mut o = Output::new(
            LightsDriver::E131 {
                host: Some("127.0.0.1".into()),
                universe: 7,
                start_channel: 1,
                leds: 2,
                priority: 100,
                map: Vec::new(),
            },
            Path::new("."),
        );
        // Point it at the test socket instead of port 5568.
        o.sink = Some(Sink::Udp {
            socket: UdpSocket::bind("127.0.0.1:0").unwrap(),
            to: SocketAddr::from(([127, 0, 0, 1], port)),
        });
        o.update(&LightState::ALL, &Palette::default(), Instant::now());
        let mut buf = [0u8; 700];
        let n = rx.recv(&mut buf).unwrap();
        assert_eq!(n, 126 + 6);
        assert_eq!(&buf[4..16], b"ASC-E1.17\0\0\0");
        assert_eq!(&buf[113..115], &[0, 7]);
    }

    #[test]
    fn a_missing_serial_port_reports_an_error_and_waits() {
        let mut o = Output::new(
            LightsDriver::SextetSerial {
                port: "/nonexistent/tty-stepcraft".into(),
                baud: 115_200,
            },
            Path::new("."),
        );
        let t = Instant::now();
        o.update(&LightState::ALL, &Palette::default(), t);
        let st = o.status();
        assert!(!st.connected);
        assert!(st.error.unwrap().contains("tty-stepcraft"));
        let first = o.last_try;
        o.update(
            &LightState::ALL,
            &Palette::default(),
            t + Duration::from_millis(500),
        );
        assert_eq!(o.last_try, first);
    }
}
