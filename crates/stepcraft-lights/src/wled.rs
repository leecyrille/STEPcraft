//! WLED's UDP realtime protocol (<https://kno.wled.ge/interfaces/udp-realtime/>).
//!
//! Byte 0 is the protocol, byte 1 the seconds WLED waits after the last
//! packet before going back to its own effects (255 = never). Then:
//! - WARLS (1): `index, r, g, b` per LED, up to 255 LEDs.
//! - DRGB (2): `r, g, b` for every LED from 0, up to 490 LEDs.
//! - DNRGB (4): a 16-bit big-endian start index, then `r, g, b` per LED,
//!   up to 489 per packet; used here for strips longer than DRGB allows.

use stepcraft_config::WledProtocol;

/// WLED's realtime UDP port.
pub const PORT: u16 = 21_324;
/// Protocol bytes.
pub const WARLS: u8 = 1;
pub const DRGB: u8 = 2;
pub const DNRGB: u8 = 4;
/// Most LEDs per packet.
pub const WARLS_MAX: usize = 255;
pub const DRGB_MAX: usize = 490;
pub const DNRGB_MAX: usize = 489;

/// The packets that set the whole strip. `timeout` is byte 1.
pub fn packets(protocol: WledProtocol, timeout: u8, leds: &[[u8; 3]]) -> Vec<Vec<u8>> {
    match protocol {
        WledProtocol::Warls => {
            let mut p = Vec::with_capacity(2 + 4 * leds.len().min(WARLS_MAX));
            p.extend([WARLS, timeout]);
            for (i, c) in leds.iter().take(WARLS_MAX).enumerate() {
                p.push(i as u8);
                p.extend(c);
            }
            vec![p]
        }
        WledProtocol::Drgb if leds.len() <= DRGB_MAX => {
            let mut p = Vec::with_capacity(2 + 3 * leds.len());
            p.extend([DRGB, timeout]);
            leds.iter().for_each(|c| p.extend(c));
            vec![p]
        }
        WledProtocol::Drgb => leds
            .chunks(DNRGB_MAX)
            .enumerate()
            .map(|(k, chunk)| {
                let start = (k * DNRGB_MAX) as u16;
                let mut p = Vec::with_capacity(4 + 3 * chunk.len());
                p.extend([DNRGB, timeout]);
                p.extend(start.to_be_bytes());
                chunk.iter().for_each(|c| p.extend(c));
                p
            })
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drgb() {
        let p = packets(WledProtocol::Drgb, 2, &[[1, 2, 3], [4, 5, 6]]);
        assert_eq!(p, vec![vec![2, 2, 1, 2, 3, 4, 5, 6]]);
    }

    #[test]
    fn warls() {
        let p = packets(WledProtocol::Warls, 255, &[[1, 2, 3], [4, 5, 6]]);
        assert_eq!(p, vec![vec![1, 255, 0, 1, 2, 3, 1, 4, 5, 6]]);
        // Index is one byte: LEDs past 255 are dropped.
        let p = packets(WledProtocol::Warls, 1, &vec![[7; 3]; 300]);
        assert_eq!(p[0].len(), 2 + 4 * 255);
        assert_eq!(&p[0][2 + 4 * 254..], &[254, 7, 7, 7]);
    }

    #[test]
    fn long_strips_use_dnrgb() {
        let leds: Vec<[u8; 3]> = (0..1000).map(|i| [(i % 256) as u8, 0, 0]).collect();
        let p = packets(WledProtocol::Drgb, 2, &leds);
        assert_eq!(p.len(), 3);
        assert_eq!(&p[0][..4], &[4, 2, 0, 0]);
        assert_eq!(p[0].len(), 4 + 3 * 489);
        assert_eq!(&p[1][..5], &[4, 2, 0x01, 0xE9, (489 % 256) as u8]);
        assert_eq!(&p[2][..4], &[4, 2, 0x03, 0xD2]);
        assert_eq!(p[2].len(), 4 + 3 * (1000 - 978));
    }
}
