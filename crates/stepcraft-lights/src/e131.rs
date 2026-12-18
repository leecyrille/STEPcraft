//! E1.31 (Streaming ACN, "sACN"): DMX512 over UDP, per ANSI E1.31-2018.
//!
//! One data packet is a root layer (ACN preamble, the sender's CID), a
//! framing layer (source name, priority, sequence, universe) and a DMP
//! layer (start code 0, then up to 512 channel values).

use std::net::Ipv4Addr;

/// The sACN UDP port.
pub const PORT: u16 = 5568;
/// Channels in a universe.
pub const UNIVERSE_SIZE: usize = 512;
/// Offset of the first channel value in a packet.
pub const DATA_OFFSET: usize = 126;

const ACN_ID: [u8; 12] = *b"ASC-E1.17\0\0\0";
const VECTOR_ROOT_E131_DATA: u32 = 0x0000_0004;
const VECTOR_E131_DATA_PACKET: u32 = 0x0000_0002;
const VECTOR_DMP_SET_PROPERTY: u8 = 0x02;

/// The multicast group for a universe: 239.255.hi.lo.
pub fn multicast_addr(universe: u16) -> Ipv4Addr {
    let [hi, lo] = universe.to_be_bytes();
    Ipv4Addr::new(239, 255, hi, lo)
}

fn flags_len(len: usize) -> [u8; 2] {
    (0x7000 | (len as u16 & 0x0FFF)).to_be_bytes()
}

/// One E1.31 data packet. `data` is channels 1.. (at most 512 used).
pub fn packet(
    cid: &[u8; 16],
    source: &str,
    universe: u16,
    priority: u8,
    sequence: u8,
    data: &[u8],
) -> Vec<u8> {
    let data = &data[..data.len().min(UNIVERSE_SIZE)];
    let len = DATA_OFFSET + data.len();
    let mut p = Vec::with_capacity(len);
    // Root layer.
    p.extend(0x0010u16.to_be_bytes()); // preamble size
    p.extend(0u16.to_be_bytes()); // postamble size
    p.extend(ACN_ID);
    p.extend(flags_len(len - 16));
    p.extend(VECTOR_ROOT_E131_DATA.to_be_bytes());
    p.extend(cid);
    // Framing layer.
    p.extend(flags_len(len - 38));
    p.extend(VECTOR_E131_DATA_PACKET.to_be_bytes());
    let mut name = [0u8; 64];
    let src = source.as_bytes();
    let n = src.len().min(63);
    name[..n].copy_from_slice(&src[..n]);
    p.extend(name);
    p.push(priority.min(200));
    p.extend(0u16.to_be_bytes()); // synchronization address: none
    p.push(sequence);
    p.push(0); // options
    p.extend(universe.to_be_bytes());
    // DMP layer.
    p.extend(flags_len(len - 115));
    p.push(VECTOR_DMP_SET_PROPERTY);
    p.push(0xA1); // address type & data type
    p.extend(0u16.to_be_bytes()); // first property address
    p.extend(1u16.to_be_bytes()); // address increment
    p.extend((1 + data.len() as u16).to_be_bytes()); // property value count
    p.push(0); // DMX start code
    p.extend(data);
    debug_assert_eq!(p.len(), len);
    p
}

/// Split RGB pixels from `start_channel` (1-based) of `universe` into
/// per-universe channel data, spilling into the following universes.
pub fn universes(universe: u16, start_channel: u16, pixels: &[[u8; 3]]) -> Vec<(u16, Vec<u8>)> {
    let mut channels = vec![0u8; start_channel.clamp(1, 512) as usize - 1];
    pixels.iter().for_each(|c| channels.extend(c));
    channels
        .chunks(UNIVERSE_SIZE)
        .enumerate()
        .map(|(k, ch)| (universe.saturating_add(k as u16), ch.to_vec()))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packet_layout_matches_the_standard() {
        let cid = [0xAB; 16];
        let data = [10u8, 20, 30];
        let p = packet(&cid, "STEPcraft", 0x0102, 150, 7, &data);
        assert_eq!(p.len(), 126 + 3);
        // Root layer.
        assert_eq!(&p[0..4], &[0x00, 0x10, 0x00, 0x00]);
        assert_eq!(&p[4..16], b"ASC-E1.17\0\0\0");
        assert_eq!(u16::from_be_bytes([p[16], p[17]]), 0x7000 | (129 - 16));
        assert_eq!(&p[18..22], &[0, 0, 0, 4]);
        assert_eq!(&p[22..38], &cid);
        // Framing layer.
        assert_eq!(u16::from_be_bytes([p[38], p[39]]), 0x7000 | (129 - 38));
        assert_eq!(&p[40..44], &[0, 0, 0, 2]);
        assert_eq!(&p[44..53], b"STEPcraft");
        assert!(p[53..108].iter().all(|&b| b == 0));
        assert_eq!(p[108], 150);
        assert_eq!(&p[109..111], &[0, 0]);
        assert_eq!(p[111], 7);
        assert_eq!(p[112], 0);
        assert_eq!(&p[113..115], &[0x01, 0x02]);
        // DMP layer.
        assert_eq!(u16::from_be_bytes([p[115], p[116]]), 0x7000 | (129 - 115));
        assert_eq!(&p[117..125], &[0x02, 0xA1, 0, 0, 0, 1, 0, 4]);
        assert_eq!(p[125], 0);
        assert_eq!(&p[126..], &data);
    }

    #[test]
    fn full_universe_is_638_bytes() {
        let p = packet(&[0; 16], "x", 1, 100, 0, &[0xFF; 600]);
        assert_eq!(p.len(), 638);
        assert_eq!(&p[16..18], &[0x72, 0x6E]);
        assert_eq!(&p[38..40], &[0x72, 0x58]);
        assert_eq!(&p[115..117], &[0x72, 0x0B]);
        assert_eq!(&p[123..125], &[0x02, 0x01]);
    }

    #[test]
    fn multicast_and_spill() {
        assert_eq!(multicast_addr(1), Ipv4Addr::new(239, 255, 0, 1));
        assert_eq!(multicast_addr(0x1234), Ipv4Addr::new(239, 255, 0x12, 0x34));
        // 200 pixels from channel 10: 9 + 600 channels -> 512 + 97.
        let u = universes(3, 10, &vec![[1, 2, 3]; 200]);
        assert_eq!(u.len(), 2);
        assert_eq!((u[0].0, u[0].1.len()), (3, 512));
        assert_eq!(&u[0].1[8..12], &[0, 1, 2, 3]);
        assert_eq!((u[1].0, u[1].1.len()), (4, 97));
    }
}
