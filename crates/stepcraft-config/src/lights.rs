//! `[machine.<platform>.lights]`: cabinet and pad lights output
//! (`settings.lights.*`). Per machine: the ports and addresses belong to
//! the cabinet, not to a player's bundle.
//!
//! ```toml
//! [machine.windows.lights]
//! enabled = true
//!
//! [[machine.windows.lights.drivers]]
//! kind = "sextet_serial"      # an Arduino / LitBoard sketch on COM3
//! port = "COM3"
//! baud = 115200
//!
//! [[machine.windows.lights.drivers]]
//! kind = "wled"               # a WLED strip over UDP
//! host = "192.168.1.50"
//! leds = 60
//! map = [ { light = "p1_left", start = 0, count = 15 } ]
//!
//! [[machine.windows.lights.drivers]]
//! kind = "pacto"              # Pacto Game Signals to the Pacto Tech Utility
//! ```

use schemars::JsonSchema;
use serde::{de, Deserialize, Deserializer, Serialize};

use crate::theme::Rgb;

/// Every light, by name: the cabinet's four marquee lamps and two bass
/// lamps, then each pad's (1-4) four arrows and Start.
pub const LIGHT_NAMES: [&str; 26] = [
    "marquee_ul",
    "marquee_ur",
    "marquee_ll",
    "marquee_lr",
    "bass_l",
    "bass_r",
    "p1_left",
    "p1_down",
    "p1_up",
    "p1_right",
    "p1_start",
    "p2_left",
    "p2_down",
    "p2_up",
    "p2_right",
    "p2_start",
    "p3_left",
    "p3_down",
    "p3_up",
    "p3_right",
    "p3_start",
    "p4_left",
    "p4_down",
    "p4_up",
    "p4_right",
    "p4_start",
];

/// `settings.lights`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct LightsSettings {
    /// Send lights at all.
    pub enabled: bool,
    /// Light arrows this long before their notes reach the receptors
    /// (StepMania's LightsAheadSeconds), ms.
    pub ahead_ms: u32,
    /// Where the lights go.
    pub drivers: Vec<LightsDriver>,
}

impl Default for LightsSettings {
    fn default() -> Self {
        LightsSettings {
            enabled: false,
            ahead_ms: 50,
            drivers: Vec::new(),
        }
    }
}

/// One lights output.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum LightsDriver {
    /// StepMania's SextetStream lines written to a file or named pipe
    /// (Windows: `\\.\pipe\StepMania-Lights-SextetStream`).
    SextetFile {
        /// File or pipe path.
        path: String,
    },
    /// SextetStream lines to a serial port (Arduino / LitBoard sketches).
    SextetSerial {
        /// `COM3`, `/dev/ttyACM0`...
        port: String,
        /// Baud rate.
        #[serde(default = "default_baud")]
        baud: u32,
    },
    /// A WLED device over UDP realtime (DRGB or WARLS).
    Wled {
        /// IP address or host name.
        host: String,
        /// UDP port (WLED's realtime port is 21324).
        #[serde(default = "default_wled_port")]
        port: u16,
        /// `drgb` (whole strip, up to 490 LEDs) or `warls` (index + colour, up to 255).
        #[serde(default)]
        protocol: WledProtocol,
        /// LEDs on the strip.
        leds: u32,
        /// Which LEDs show which light (empty = split the strip evenly).
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        map: Vec<LedRange>,
    },
    /// E1.31 / sACN (DMX over UDP): RGB triplets from `start_channel`.
    E131 {
        /// Unicast receiver; none = multicast to 239.255.<universe>.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        host: Option<String>,
        /// DMX universe (1-63999).
        #[serde(default = "one_u16")]
        universe: u16,
        /// First DMX channel (1-512).
        #[serde(default = "one_u16")]
        start_channel: u16,
        /// RGB pixels (3 channels each).
        leds: u32,
        /// sACN priority (0-200).
        #[serde(default = "default_priority")]
        priority: u8,
        /// Which pixels show which light (empty = split evenly).
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        map: Vec<LedRange>,
    },
    /// Pacto Game Signals v1 (docs/PACTO_GAME_SIGNALS.md): what is happening
    /// in the game as JSON over UDP, for the Pacto Tech Utility to light the
    /// cabinet its own way. No LED colours or ports here.
    Pacto {
        /// Receiver address (the utility listens on 127.117.73.87).
        #[serde(default = "default_pacto_host")]
        host: String,
        /// Receiver UDP port.
        #[serde(default = "default_pacto_port")]
        port: u16,
    },
}

/// Where the Pacto Tech Utility listens for Pacto Game Signals.
pub const PACTO_HOST: &str = "127.117.73.87";
/// The Pacto Game Signals UDP port.
pub const PACTO_PORT: u16 = 47_392;

/// WLED realtime UDP protocol.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum WledProtocol {
    /// Protocol 2: every LED's RGB in order.
    #[default]
    Drgb,
    /// Protocol 1: index + RGB per LED.
    Warls,
}

/// LEDs `start .. start + count` show `light`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LedRange {
    /// A name from [`LIGHT_NAMES`].
    #[serde(deserialize_with = "light_name")]
    pub light: String,
    /// First LED (0-based).
    pub start: u32,
    /// Number of LEDs.
    pub count: u32,
    /// Colour when lit (default: the player colour for pad lights, the
    /// theme accent for the marquee, accent 2 for the bass).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<Rgb>,
}

fn light_name<'de, D: Deserializer<'de>>(d: D) -> Result<String, D::Error> {
    let s = String::deserialize(d)?.trim().to_ascii_lowercase();
    if LIGHT_NAMES.contains(&s.as_str()) {
        Ok(s)
    } else {
        Err(de::Error::custom(format!(
            "unknown light {s:?}: use one of {}",
            LIGHT_NAMES.join(", ")
        )))
    }
}

fn default_baud() -> u32 {
    115_200
}
fn default_wled_port() -> u16 {
    21_324
}
fn one_u16() -> u16 {
    1
}
fn default_priority() -> u8 {
    100
}
fn default_pacto_host() -> String {
    PACTO_HOST.into()
}
fn default_pacto_port() -> u16 {
    PACTO_PORT
}

impl LightsDriver {
    /// One line for menus: `SextetStream · COM3`.
    pub fn summary(&self) -> String {
        match self {
            LightsDriver::SextetFile { path } => format!("SextetStream \u{b7} file {path}"),
            LightsDriver::SextetSerial { port, baud } => {
                format!("SextetStream \u{b7} serial {port} @ {baud}")
            }
            LightsDriver::Wled {
                host,
                port,
                protocol,
                leds,
                ..
            } => format!(
                "WLED {} \u{b7} {host}:{port} \u{b7} {leds} LEDs",
                match protocol {
                    WledProtocol::Drgb => "DRGB",
                    WledProtocol::Warls => "WARLS",
                }
            ),
            LightsDriver::E131 {
                host,
                universe,
                leds,
                ..
            } => format!(
                "E1.31 \u{b7} {} \u{b7} universe {universe} \u{b7} {leds} pixels",
                host.as_deref().unwrap_or("multicast")
            ),
            LightsDriver::Pacto { host, port } => {
                format!("Pacto Game Signals \u{b7} {host}:{port}")
            }
        }
    }

    /// Parse a short spec typed in Settings: `sextet:COM3`,
    /// `sextet:/dev/ttyACM0@57600`, `sextet-file:PATH`, `wled:HOST[:PORT]/LEDS`,
    /// `e131:HOST|multicast/UNIVERSE/LEDS`, `pacto` or `pacto:HOST[:PORT]`.
    pub fn parse_spec(spec: &str) -> Result<LightsDriver, String> {
        let num = |s: &str, what: &str| -> Result<u32, String> {
            s.trim()
                .parse()
                .map_err(|_| format!("{what} must be a number, got {s:?}"))
        };
        let spec = spec.trim();
        // `pacto` alone: the utility's own address and port.
        let pacto = spec
            .split_once(':')
            .map_or(spec, |(k, _)| k)
            .trim()
            .eq_ignore_ascii_case("pacto");
        if pacto {
            let rest = spec.split_once(':').map_or("", |(_, r)| r).trim();
            let (host, port) = match rest.rsplit_once(':') {
                _ if rest.is_empty() => (PACTO_HOST, PACTO_PORT),
                Some((h, p)) => (h.trim(), num(p, "port")?.min(65_535) as u16),
                None => (rest, PACTO_PORT),
            };
            return Ok(LightsDriver::Pacto {
                host: host.into(),
                port,
            });
        }
        let (kind, rest) = spec
            .split_once(':')
            .ok_or("start with sextet:, sextet-file:, wled:, e131: or pacto")?;
        let rest = rest.trim();
        if rest.is_empty() {
            return Err("missing the port, path or address".into());
        }
        match kind.trim().to_ascii_lowercase().as_str() {
            "sextet" | "sextet-serial" | "serial" => {
                let (port, baud) = match rest.rsplit_once('@') {
                    Some((p, b)) => (p, num(b, "baud")?),
                    None => (rest, default_baud()),
                };
                Ok(LightsDriver::SextetSerial {
                    port: port.trim().into(),
                    baud,
                })
            }
            "sextet-file" | "file" | "pipe" => Ok(LightsDriver::SextetFile { path: rest.into() }),
            "wled" => {
                let (addr, leds) = rest
                    .split_once('/')
                    .ok_or("wled:HOST/LEDS, e.g. wled:192.168.1.50/60")?;
                let (host, port) = match addr.rsplit_once(':') {
                    Some((h, p)) => (h, num(p, "port")?.min(65_535) as u16),
                    None => (addr, default_wled_port()),
                };
                Ok(LightsDriver::Wled {
                    host: host.trim().into(),
                    port,
                    protocol: WledProtocol::Drgb,
                    leds: num(leds, "LEDs")?,
                    map: Vec::new(),
                })
            }
            "e131" | "sacn" => {
                let parts: Vec<&str> = rest.split('/').collect();
                let [host, universe, leds] = parts.as_slice() else {
                    return Err("e131:HOST/UNIVERSE/PIXELS, or e131:multicast/1/60".into());
                };
                let host = host.trim();
                Ok(LightsDriver::E131 {
                    host: (!host.eq_ignore_ascii_case("multicast")).then(|| host.to_string()),
                    universe: num(universe, "universe")?.clamp(1, 63_999) as u16,
                    start_channel: 1,
                    leds: num(leds, "pixels")?,
                    priority: default_priority(),
                    map: Vec::new(),
                })
            }
            k => Err(format!(
                "unknown output {k:?}: use sextet, sextet-file, wled, e131 or pacto"
            )),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drivers_round_trip_and_check_light_names() {
        let s: LightsSettings = toml::from_str(
            "enabled = true\n[[drivers]]\nkind = \"sextet_serial\"\nport = \"COM3\"\n[[drivers]]\nkind = \"wled\"\nhost = \"10.0.0.2\"\nleds = 30\nmap = [{ light = \"P1_Left\", start = 0, count = 5, color = \"#ff0000\" }]\n[[drivers]]\nkind = \"e131\"\nleds = 10\n",
        )
        .unwrap();
        assert!(s.enabled);
        assert_eq!(
            s.drivers[0],
            LightsDriver::SextetSerial {
                port: "COM3".into(),
                baud: 115_200
            }
        );
        let LightsDriver::Wled { map, port, .. } = &s.drivers[1] else {
            panic!()
        };
        assert_eq!(*port, 21_324);
        assert_eq!(map[0].light, "p1_left");
        assert!(matches!(
            s.drivers[2],
            LightsDriver::E131 {
                host: None,
                universe: 1,
                ..
            }
        ));
        let back: LightsSettings = toml::from_str(&toml::to_string(&s).unwrap()).unwrap();
        assert_eq!(back, s);
        let p: LightsSettings = toml::from_str("[[drivers]]\nkind = \"pacto\"\n").unwrap();
        assert_eq!(
            p.drivers[0],
            LightsDriver::Pacto {
                host: PACTO_HOST.into(),
                port: PACTO_PORT
            }
        );
        assert!(toml::from_str::<LightsSettings>(
            "[[drivers]]\nkind = \"wled\"\nhost = \"x\"\nleds = 3\nmap = [{ light = \"p9_up\", start = 0, count = 1 }]\n"
        )
        .is_err());
    }

    #[test]
    fn specs() {
        assert_eq!(
            LightsDriver::parse_spec("sextet:COM4@57600").unwrap(),
            LightsDriver::SextetSerial {
                port: "COM4".into(),
                baud: 57_600
            }
        );
        assert!(matches!(
            LightsDriver::parse_spec("wled:192.168.1.5:1234/60").unwrap(),
            LightsDriver::Wled {
                port: 1234,
                leds: 60,
                ..
            }
        ));
        assert!(matches!(
            LightsDriver::parse_spec("e131:multicast/2/50").unwrap(),
            LightsDriver::E131 {
                host: None,
                universe: 2,
                leds: 50,
                ..
            }
        ));
        assert_eq!(
            LightsDriver::parse_spec("pacto").unwrap(),
            LightsDriver::Pacto {
                host: "127.117.73.87".into(),
                port: 47_392
            }
        );
        assert_eq!(
            LightsDriver::parse_spec("PACTO:127.0.0.1:5000").unwrap(),
            LightsDriver::Pacto {
                host: "127.0.0.1".into(),
                port: 5000
            }
        );
        assert!(matches!(
            LightsDriver::parse_spec("pacto:10.0.0.9").unwrap(),
            LightsDriver::Pacto { port: 47_392, .. }
        ));
        assert!(LightsDriver::parse_spec("dmx:1").is_err());
        assert!(LightsDriver::parse_spec("wled:host").is_err());
    }
}
