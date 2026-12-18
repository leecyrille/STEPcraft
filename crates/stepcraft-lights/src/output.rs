//! One configured output: opening it, sending frames, reconnecting.

use std::fs::{File, OpenOptions};
use std::io::{self, Write};
use std::net::{SocketAddr, ToSocketAddrs, UdpSocket};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde::Serialize;
use stepcraft_config::LightsDriver;

use crate::leds::{render, segments, Palette, Segment};
use crate::pgs::{self, Event, GameSignals};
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
/// Pacto Game Signals: `state` at most 60 times a second...
const PGS_GAP: Duration = Duration::from_micros(16_667);
/// ... allowing this much frame jitter ...
const PGS_JITTER: Duration = Duration::from_millis(4);
/// ... and at least this often (the protocol asks for every 500 ms).
const PGS_KEEPALIVE: Duration = Duration::from_millis(400);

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
    /// Pacto Game Signals: the last `state` sent and when...
    pgs_last: Option<(LightState, GameSignals, Instant)>,
    /// ... the earliest time (less jitter) the next change may go...
    pgs_next: Option<Instant>,
    /// ... and the last event `seq`.
    pgs_seq: u64,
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
            pgs_last: None,
            pgs_next: None,
            pgs_seq: 0,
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
            LightsDriver::Wled { host, port, .. } | LightsDriver::Pacto { host, port } => {
                udp(host, *port, false)
            }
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

    fn is_pacto(&self) -> bool {
        matches!(self.driver, LightsDriver::Pacto { .. })
    }

    /// Open the output if it isn't (at most every [`RETRY`]); true when open.
    fn ensure_open(&mut self, now: Instant) -> bool {
        if self.sink.is_some() {
            return true;
        }
        if self.last_try.is_some_and(|t| now.duration_since(t) < RETRY) {
            return false;
        }
        self.last_try = Some(now);
        match self.open() {
            Ok(s) => {
                log::info!("lights: opened {}", self.driver.summary());
                self.sink = Some(s);
                self.error = None;
                self.last = None;
                self.pgs_last = None;
                self.pgs_next = None;
                true
            }
            Err(e) => {
                if self.error.as_deref() != Some(e.as_str()) {
                    log::warn!("lights: {e}");
                }
                self.error = Some(e);
                false
            }
        }
    }

    /// A write failed: close, report and retry later.
    fn fail(&mut self, e: io::Error, now: Instant) {
        let msg = format!("{}: {e}", self.driver.summary());
        log::warn!("lights: {msg}");
        self.error = Some(msg);
        self.sink = None;
        self.last_try = Some(now);
    }

    /// Send `state` (and, for Pacto Game Signals, `signals`) if it changed
    /// or a keepalive is due, opening the output first when needed.
    pub fn update(
        &mut self,
        state: &LightState,
        signals: &GameSignals,
        palette: &Palette,
        now: Instant,
    ) {
        if !self.ensure_open(now) {
            return;
        }
        if self.is_pacto() {
            self.update_pacto(state, signals, now);
            return;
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
            Err(e) => self.fail(e, now),
        }
    }

    /// Pacto Game Signals `state`: on change (at most 60 a second) and as a
    /// keepalive.
    fn update_pacto(&mut self, state: &LightState, signals: &GameSignals, now: Instant) {
        let due = match &self.pgs_last {
            None => true,
            Some((s, g, t)) => {
                let changed = s != state || g != signals;
                let slot = self.pgs_next.is_none_or(|next| now + PGS_JITTER >= next);
                (changed && slot) || now.duration_since(*t) >= PGS_KEEPALIVE
            }
        };
        if !due {
            return;
        }
        let bytes = pgs::encode_state(state, signals, pgs::uptime_ms());
        match self.send_datagram(&bytes) {
            Ok(()) => {
                self.frames += 1;
                let base = self.pgs_next.map_or(now, |n| n.max(now));
                self.pgs_next = Some(base + PGS_GAP);
                self.pgs_last = Some((*state, signals.clone(), now));
            }
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => {}
            Err(e) => self.fail(e, now),
        }
    }

    /// Send a Pacto Game Signals event at once (other outputs ignore it).
    pub fn event(&mut self, ev: &Event, now: Instant) {
        if !self.is_pacto() || !self.ensure_open(now) {
            return;
        }
        self.pgs_seq += 1;
        let bytes = pgs::encode_event(ev, self.pgs_seq, pgs::uptime_ms());
        match self.send_datagram(&bytes) {
            Ok(()) => {}
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => {}
            Err(e) => self.fail(e, now),
        }
    }

    /// One datagram to a UDP output. Nobody listening (Windows reports the
    /// ICMP "port unreachable" of an earlier datagram as a reset) is not an
    /// error: the receiver may start later.
    fn send_datagram(&self, bytes: &[u8]) -> io::Result<()> {
        let Some(Sink::Udp { socket, to }) = self.sink.as_ref() else {
            return Ok(());
        };
        match socket.send_to(bytes, *to) {
            Ok(_) => Ok(()),
            Err(e)
                if matches!(
                    e.kind(),
                    io::ErrorKind::ConnectionReset | io::ErrorKind::ConnectionRefused
                ) =>
            {
                Ok(())
            }
            Err(e) => Err(e),
        }
    }

    /// Everything off, once, before the output closes. WLED is told to go
    /// back to its own effects after a second; Pacto Game Signals says
    /// `bye`.
    pub fn shut_down(&mut self, palette: &Palette) {
        if self.sink.is_some() {
            if self.is_pacto() {
                self.pgs_seq += 1;
                let bytes = pgs::encode_event(&Event::Bye, self.pgs_seq, pgs::uptime_ms());
                let _ = self.send_datagram(&bytes);
            } else {
                let _ = self.send(&LightState::OFF, palette, 1);
            }
        }
        self.sink = None;
        self.pgs_last = None;
        self.pgs_next = None;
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
        o.update(&s, &GameSignals::default(), &p, t);
        o.update(&s, &GameSignals::default(), &p, t + Duration::from_secs(5)); // unchanged: nothing
        s.pads[0][button::UP] = true;
        o.update(&s, &GameSignals::default(), &p, t + Duration::from_secs(6));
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
        o.update(&s, &GameSignals::default(), &p, Instant::now());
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
        o.update(
            &LightState::ALL,
            &GameSignals::default(),
            &Palette::default(),
            Instant::now(),
        );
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
        o.update(
            &LightState::ALL,
            &GameSignals::default(),
            &Palette::default(),
            t,
        );
        let st = o.status();
        assert!(!st.connected);
        assert!(st.error.unwrap().contains("tty-stepcraft"));
        let first = o.last_try;
        o.update(
            &LightState::ALL,
            &GameSignals::default(),
            &Palette::default(),
            t + Duration::from_millis(500),
        );
        assert_eq!(o.last_try, first);
    }

    fn pacto_pair() -> (UdpSocket, Output) {
        let rx = UdpSocket::bind("127.0.0.1:0").unwrap();
        rx.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
        let o = Output::new(
            LightsDriver::Pacto {
                host: "127.0.0.1".into(),
                port: rx.local_addr().unwrap().port(),
            },
            Path::new("."),
        );
        (rx, o)
    }

    fn recv_json(rx: &UdpSocket) -> serde_json::Value {
        let mut buf = [0u8; 2048];
        let n = rx.recv(&mut buf).unwrap();
        assert!(n < pgs::MAX_DATAGRAM);
        serde_json::from_slice(&buf[..n]).unwrap()
    }

    /// Datagrams waiting, without blocking.
    fn drain(rx: &UdpSocket) -> usize {
        rx.set_nonblocking(true).unwrap();
        let mut buf = [0u8; 2048];
        let mut n = 0;
        while rx.recv(&mut buf).is_ok() {
            n += 1;
        }
        rx.set_nonblocking(false).unwrap();
        n
    }

    #[test]
    fn pacto_state_events_and_bye_over_loopback() {
        let (rx, mut o) = pacto_pair();
        let p = Palette::default();
        let mut s = LightState::OFF;
        s.pads[0][button::DOWN] = true;
        let g = GameSignals {
            screen: Some(pgs::GameScreen::Menu),
            ..GameSignals::default()
        };
        o.update(&s, &g, &p, Instant::now());
        let v = recv_json(&rx);
        assert_eq!(v["type"], "state");
        assert_eq!(v["pgs"], 1);
        assert_eq!(v["src"], "stepcraft");
        assert_eq!(v["screen"], "menu");
        assert_eq!(v["pads"], serde_json::json!([2, 0, 0, 0]));
        assert!(o.status().connected);
        o.event(&Event::Beat { downbeat: true }, Instant::now());
        o.event(&Event::Beat { downbeat: false }, Instant::now());
        let a = recv_json(&rx);
        let b = recv_json(&rx);
        assert_eq!(
            (a["type"].clone(), a["ev"].clone()),
            ("event".into(), "beat".into())
        );
        assert_eq!(a["downbeat"], true);
        assert_eq!(b["seq"].as_u64().unwrap(), a["seq"].as_u64().unwrap() + 1);
        o.shut_down(&p);
        let bye = recv_json(&rx);
        assert_eq!(bye["ev"], "bye");
        assert!(bye["seq"].as_u64().unwrap() > b["seq"].as_u64().unwrap());
        assert!(!o.status().connected);
    }

    #[test]
    fn pacto_rate_limit_and_keepalive() {
        let (rx, mut o) = pacto_pair();
        let p = Palette::default();
        let t = Instant::now();
        let mut g = GameSignals::default();
        o.update(&LightState::OFF, &g, &p, t);
        assert_eq!(recv_json(&rx)["type"], "state");
        // A change every millisecond for 100 ms: at most 60 a second.
        for ms in 1..=100u64 {
            g.music.level = Some(ms as f32 / 100.0);
            o.update(&LightState::OFF, &g, &p, t + Duration::from_millis(ms));
        }
        std::thread::sleep(Duration::from_millis(50));
        let sent = drain(&rx);
        assert!((5..=7).contains(&sent), "{sent} in 100 ms");
        // The last change goes in the next slot...
        let last = t + Duration::from_millis(100);
        o.update(&LightState::OFF, &g, &p, last + Duration::from_millis(30));
        assert_eq!(recv_json(&rx)["music"]["level"], 1.0);
        // ... then nothing changes: quiet until the keepalive.
        let quiet_from = o.pgs_last.as_ref().unwrap().2;
        o.update(
            &LightState::OFF,
            &g,
            &p,
            quiet_from + Duration::from_millis(300),
        );
        std::thread::sleep(Duration::from_millis(50));
        assert_eq!(drain(&rx), 0);
        o.update(
            &LightState::OFF,
            &g,
            &p,
            quiet_from + Duration::from_millis(450),
        );
        let v = recv_json(&rx);
        assert_eq!(v["type"], "state");
        assert_eq!(v["music"]["level"], 1.0);
    }

    #[test]
    fn pacto_ignores_nobody_listening_and_other_outputs_ignore_events() {
        // Bind and drop a socket so the port is (very likely) closed.
        let port = {
            let s = UdpSocket::bind("127.0.0.1:0").unwrap();
            s.local_addr().unwrap().port()
        };
        let mut o = Output::new(
            LightsDriver::Pacto {
                host: "127.0.0.1".into(),
                port,
            },
            Path::new("."),
        );
        let p = Palette::default();
        let t = Instant::now();
        for i in 0..5u64 {
            o.update(
                &LightState::ALL,
                &GameSignals::default(),
                &p,
                t + Duration::from_secs(i),
            );
            o.event(&Event::Beat { downbeat: false }, t + Duration::from_secs(i));
        }
        assert!(o.status().connected, "{:?}", o.status());
        assert!(o.status().error.is_none());

        let dir = tempfile::tempdir().unwrap();
        let mut f = Output::new(
            LightsDriver::SextetFile {
                path: "lights.out".into(),
            },
            dir.path(),
        );
        f.event(&Event::Bye, t);
        assert_eq!(f.status().frames, 0);
        assert!(!dir.path().join("lights.out").exists());
    }
}
