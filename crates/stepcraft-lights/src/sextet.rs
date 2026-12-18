//! StepMania's SextetStream lights format.
//!
//! Ported from StepMania 5 (`src/arch/Lights/SextetUtils.h`, Copyright (c)
//! 2014 Peter S. May, MIT licence): each line packs six booleans per
//! printable ASCII byte, one byte for the cabinet and six for each of the
//! two game controllers, then a line feed. Readers (LitBoard, the
//! Arduino sketches, `SextetStreamToConsole`) decode the low six bits of
//! each byte. The copyright and permission notice is in `NOTICE`.

use crate::state::{button, cabinet, LightState};

/// Bytes in one line: 1 cabinet + 2 controllers x 6 + LF.
pub const LINE_LEN: usize = 1 + 2 * 6 + 1;

/// The low six bits as a printable byte (0x30-0x6F) with the same low six
/// bits (StepMania's `printableSextet`).
pub fn printable(data: u8) -> u8 {
    ((data.wrapping_add(0x10)) & 0x3F) + 0x30
}

/// Six booleans, first in bit 0.
pub fn pack(b: [bool; 6]) -> u8 {
    b.iter()
        .enumerate()
        .fold(0, |acc, (i, &on)| acc | ((on as u8) << i))
}

/// One SextetStream line for a light state. Only pads 1 and 2 fit: the
/// format has two controllers (StepMania's `NUM_GameController`).
pub fn encode(s: &LightState) -> [u8; LINE_LEN] {
    let mut out = [0u8; LINE_LEN];
    let c = &s.cabinet;
    out[0] = printable(pack([
        c[cabinet::MARQUEE_UL],
        c[cabinet::MARQUEE_UR],
        c[cabinet::MARQUEE_LL],
        c[cabinet::MARQUEE_LR],
        c[cabinet::BASS_L],
        c[cabinet::BASS_R],
    ]));
    for gc in 0..2 {
        let p = &s.pads[gc];
        let b = &mut out[1 + gc * 6..1 + gc * 6 + 6];
        // MenuLeft, MenuRight, MenuUp, MenuDown, Start, Select.
        b[0] = printable(pack([false, false, false, false, p[button::START], false]));
        // Back, Coin, Operator, EffectUp, EffectDown, (unused).
        b[1] = printable(0);
        // Dance's sensors are CUSTOM_01..: Left, Right, Up, Down (dance.cpp).
        b[2] = printable(pack([
            p[button::LEFT],
            p[button::RIGHT],
            p[button::UP],
            p[button::DOWN],
            false,
            false,
        ]));
        // CUSTOM_07..19: unused by dance.
        b[3] = printable(0);
        b[4] = printable(0);
        b[5] = printable(0);
    }
    out[LINE_LEN - 1] = b'\n';
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn printable_keeps_the_low_six_bits() {
        assert_eq!(printable(0), b'@');
        assert_eq!(printable(0x0F), b'O');
        assert_eq!(printable(0x10), b'P');
        assert_eq!(printable(0x20), b'`');
        assert_eq!(printable(0x30), b'0');
        assert_eq!(printable(0x3F), b'?');
        for d in 0..64u8 {
            let p = printable(d);
            assert_eq!(p & 0x3F, d);
            assert!((0x30..=0x6F).contains(&p));
        }
    }

    #[test]
    fn known_states() {
        assert_eq!(&encode(&LightState::OFF), b"@@@@@@@@@@@@@\n");
        // Every cabinet light: 0x3F -> '?'. Pads: Start -> 0x10 'P';
        // L/R/U/D -> 0x0F 'O'.
        assert_eq!(&encode(&LightState::ALL), b"?P@O@@@P@O@@@\n");

        let mut s = LightState::OFF;
        s.cabinet[cabinet::MARQUEE_UL] = true; // bit 0
        s.cabinet[cabinet::BASS_R] = true; // bit 5: 0x21 -> 0x61 'a'
        s.pads[0][button::LEFT] = true; // bit 0 -> 'A'
        s.pads[1][button::DOWN] = true; // bit 3 -> 'H'
        s.pads[1][button::START] = true;
        assert_eq!(&encode(&s), b"a@@A@@@P@H@@@\n");

        // Pads 3 and 4 have nowhere to go.
        let mut s = LightState::OFF;
        s.pads[2] = [true; 5];
        s.pads[3] = [true; 5];
        assert_eq!(encode(&s), encode(&LightState::OFF));
    }
}
