//! Canned light patterns: the test pattern and the menus' attract chase.

use crate::state::{button, cabinet, LightState, LIGHT_COUNT};

/// Steps per second of the test pattern.
pub const TEST_RATE: f32 = 6.0;
/// One pass of the test pattern, seconds: every light alone in
/// `LIGHT_NAMES` order, then everything on, then everything off.
pub const TEST_PERIOD: f32 = (LIGHT_COUNT + 4) as f32 / TEST_RATE;

/// The test pattern `t` seconds in.
pub fn test_pattern(t: f32) -> LightState {
    let step = (t.max(0.0) * TEST_RATE) as usize % (LIGHT_COUNT + 4);
    let mut s = LightState::OFF;
    match step {
        i if i < LIGHT_COUNT => s.set(i, true),
        i if i < LIGHT_COUNT + 2 => s = LightState::ALL,
        _ => {}
    }
    s
}

/// The menus' attract chase at `beat` (beats since the menu music
/// started): the marquee goes round (UL, UR, LR, LL) once a beat each,
/// the bass thumps on each downbeat and the Start buttons of `waiting`
/// pads blink on the beat.
pub fn attract(beat: f64, waiting: [bool; 4]) -> LightState {
    let mut s = LightState::OFF;
    let ring = [
        cabinet::MARQUEE_UL,
        cabinet::MARQUEE_UR,
        cabinet::MARQUEE_LR,
        cabinet::MARQUEE_LL,
    ];
    let b = beat.max(0.0);
    s.cabinet[ring[b as usize % 4]] = true;
    let on_beat = b.fract() < 0.25;
    s.cabinet[cabinet::BASS_L] = on_beat;
    s.cabinet[cabinet::BASS_R] = on_beat;
    for (p, w) in waiting.iter().enumerate() {
        s.pads[p][button::START] = *w && b.fract() < 0.5;
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_pattern_walks_every_light() {
        for i in 0..LIGHT_COUNT {
            let s = test_pattern((i as f32 + 0.5) / TEST_RATE);
            assert_eq!(s.lit().len(), 1);
            assert!(s.get(i));
        }
        assert_eq!(
            test_pattern((LIGHT_COUNT as f32 + 0.5) / TEST_RATE),
            LightState::ALL
        );
        assert_eq!(
            test_pattern((LIGHT_COUNT as f32 + 3.5) / TEST_RATE),
            LightState::OFF
        );
        assert_eq!(test_pattern(TEST_PERIOD + 0.01), test_pattern(0.01));
    }

    #[test]
    fn attract_goes_round() {
        let s = attract(1.1, [true, false, false, false]);
        assert_eq!(s.lit(), vec!["marquee_ur", "bass_l", "bass_r", "p1_start"]);
        let s = attract(2.6, [true, false, false, false]);
        assert_eq!(s.lit(), vec!["marquee_lr"]);
    }
}
