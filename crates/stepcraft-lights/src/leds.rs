//! LED strips: which LEDs show which light, and in what colour.

use stepcraft_config::{LedRange, Rgb};

use crate::state::{light_index, LightState, LIGHT_COUNT};

/// Colours for lit LEDs that have no colour of their own in the map.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Palette {
    /// Pads 1-4 (the theme's player colours).
    pub players: [[u8; 3]; 4],
    /// Marquee lamps (the theme accent).
    pub marquee: [u8; 3],
    /// Bass lamps (accent 2).
    pub bass: [u8; 3],
}

impl Default for Palette {
    fn default() -> Self {
        let t = stepcraft_config::ThemeSettings::default();
        Palette::from_theme(&t)
    }
}

impl Palette {
    /// The palette from theme colours.
    pub fn from_theme(t: &stepcraft_config::ThemeSettings) -> Palette {
        Palette {
            players: [
                t.players.p1.bytes(),
                t.players.p2.bytes(),
                t.players.p3.bytes(),
                t.players.p4.bytes(),
            ],
            marquee: t.colors.accent.bytes(),
            bass: t.colors.accent2.bytes(),
        }
    }

    /// Colour of light `i` (in `LIGHT_NAMES` order).
    pub fn color(&self, i: usize) -> [u8; 3] {
        match i {
            0..=3 => self.marquee,
            4..=5 => self.bass,
            _ => self.players[((i - 6) / 5).min(3)],
        }
    }
}

/// One mapped range, resolved.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Segment {
    /// Light index.
    pub light: usize,
    /// First LED.
    pub start: u32,
    /// LED count.
    pub count: u32,
    /// Colour override.
    pub color: Option<[u8; 3]>,
}

/// The lights split over a strip when no map is given: marquee x4, bass
/// x2, then pad 1 and pad 2's arrows (14 segments, each `leds / 14` long;
/// leftovers stay dark).
pub const DEFAULT_LIGHTS: [&str; 14] = [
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
    "p2_left",
    "p2_down",
    "p2_up",
    "p2_right",
];

/// The segments for a strip of `leds` LEDs.
pub fn segments(map: &[LedRange], leds: u32) -> Vec<Segment> {
    if map.is_empty() {
        let n = (leds / DEFAULT_LIGHTS.len() as u32).max(1);
        return DEFAULT_LIGHTS
            .iter()
            .enumerate()
            .map(|(k, name)| Segment {
                light: light_index(name).unwrap_or(0),
                start: k as u32 * n,
                count: n,
                color: None,
            })
            .filter(|s| s.start < leds)
            .collect();
    }
    map.iter()
        .filter_map(|r| {
            Some(Segment {
                light: light_index(&r.light)?,
                start: r.start,
                count: r.count,
                color: r.color.map(Rgb::bytes),
            })
        })
        .collect()
}

/// The strip's colours for a light state: lit segments in their colour,
/// everything else black. Later segments win where ranges overlap.
pub fn render(state: &LightState, segs: &[Segment], palette: &Palette, leds: u32) -> Vec<[u8; 3]> {
    let mut out = vec![[0u8; 3]; leds as usize];
    for s in segs {
        if s.light >= LIGHT_COUNT || !state.get(s.light) {
            continue;
        }
        let rgb = s.color.unwrap_or_else(|| palette.color(s.light));
        let end = (s.start.saturating_add(s.count)).min(leds);
        for led in out.iter_mut().take(end as usize).skip(s.start as usize) {
            *led = rgb;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::{button, cabinet};

    #[test]
    fn default_split_and_colours() {
        let segs = segments(&[], 28);
        assert_eq!(segs.len(), 14);
        assert_eq!((segs[6].start, segs[6].count), (12, 2));
        let p = Palette {
            players: [[1, 0, 0], [2, 0, 0], [3, 0, 0], [4, 0, 0]],
            marquee: [9, 9, 9],
            bass: [5, 5, 5],
        };
        let mut s = LightState::OFF;
        s.cabinet[cabinet::MARQUEE_UR] = true;
        s.pads[1][button::RIGHT] = true;
        let leds = render(&s, &segs, &p, 28);
        assert_eq!(&leds[0..4], &[[0; 3], [0; 3], [9, 9, 9], [9, 9, 9]]);
        assert_eq!(&leds[26..28], &[[2, 0, 0], [2, 0, 0]]);
        assert_eq!(leds.iter().filter(|c| **c != [0; 3]).count(), 4);
    }

    #[test]
    fn explicit_map_with_colour_and_clipping() {
        let map = vec![LedRange {
            light: "p1_up".into(),
            start: 3,
            count: 10,
            color: Some(Rgb(0x00FF80)),
        }];
        let segs = segments(&map, 5);
        let mut s = LightState::OFF;
        s.pads[0][button::UP] = true;
        let leds = render(&s, &segs, &Palette::default(), 5);
        assert_eq!(
            leds,
            vec![[0; 3], [0; 3], [0; 3], [0, 255, 128], [0, 255, 128]]
        );
    }
}
