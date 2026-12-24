//! Colours taken from the visualizer for the interface: the neon glow
//! around the song wheel's selected row (docs/SPEC.md "Backgrounds and
//! visualizer").
//!
//! The render thread looks at a coarse grid of each frame's pixels
//! ([`Sampler`]) and finds the strongest hue in its lower-left and
//! upper-right halves, where the glow's two colours sit. A plain average
//! would come out grey-brown on a busy preset. The result is always bright
//! enough to read as neon, and where a frame has no colour to take (black,
//! grey or white) it gives way to the theme's own colours.

use stepcraft_render::{linear_to_srgb, srgb_to_linear, Color, LogoTint};

/// Pixels looked at per frame.
const GRID: [usize; 2] = [48, 27];
/// Hue steps round the colour wheel.
const BINS: usize = 24;
/// Pixels with less colour than this (max - min channel) don't count.
const MIN_CHROMA: f32 = 0.06;
/// Mean chroma at which a hue starts to count, and counts fully.
const FAINT: f32 = 0.002;
const CLEAR: f32 = 0.015;
/// A new hue has to beat the current one by this much to take over.
const TAKE_OVER: f32 = 1.25;
/// Seconds the hues are averaged over, and the glow takes to follow.
const GATHER_S: f32 = 0.25;
const FOLLOW_S: f32 = 0.35;
/// The glow's brightest channel is at least this.
const MIN_VALUE: f32 = 0.85;
/// Its saturation is at least this (before the luma floor).
const MIN_SATURATION: f32 = 0.6;
/// Its perceived brightness is at least this: pure blue gets some white.
pub const MIN_LUMA: f32 = 0.3;

/// Perceived brightness, 0..1.
pub fn luma(c: Color) -> f32 {
    0.2126 * c.r + 0.7152 * c.g + 0.0722 * c.b
}

/// `c`'s hue as a neon colour, never darker than the floors above.
fn neon(c: Color) -> Color {
    let max = c.r.max(c.g).max(c.b);
    let min = c.r.min(c.g).min(c.b);
    if max - min <= 0.0 {
        return Color::WHITE;
    }
    let sat = ((max - min) / max).max(MIN_SATURATION);
    let value = max.clamp(MIN_VALUE, 1.0);
    let ch = |x: f32| value * (1.0 - sat * (max - x) / (max - min));
    let out = Color::rgb(ch(c.r), ch(c.g), ch(c.b));
    let l = luma(out);
    if l < MIN_LUMA {
        out.lerp(Color::WHITE, (MIN_LUMA - l) / (1.0 - l))
    } else {
        out
    }
}

/// How far to move towards a target in `dt` with time constant `tau`.
fn ease(dt: f32, tau: f32) -> f32 {
    1.0 - (-dt / tau).exp()
}

/// One of the glow's colours.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Side {
    color: Color,
    /// 0: nothing to take (the theme's colour), 1: `color`.
    strength: f32,
}

/// The visualizer's colours: lower left, upper right.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Tint([Side; 2]);

impl Default for Tint {
    fn default() -> Self {
        Tint(
            [Side {
                color: Color::WHITE,
                strength: 0.0,
            }; 2],
        )
    }
}

impl Tint {
    /// The colours as the wheel draws the visualizer: turned to the
    /// highlighted logo's (a colourless picture gets some that way too).
    pub fn recolored(&self, logo: &LogoTint) -> Tint {
        // The middle of each side's half, from the top left.
        const AT: [[f32; 2]; 2] = [[0.25, 0.75], [0.75, 0.25]];
        let k = logo.strength.clamp(0.0, 1.0);
        Tint(std::array::from_fn(|i| {
            let side = self.0[i];
            // As strong as the sampler found it: faint colours count less.
            let c = Color::WHITE.lerp(side.color, side.strength);
            let c = logo.apply([c.r, c.g, c.b].map(srgb_to_linear), 0.8, AT[i]);
            let [r, g, b] = c.map(linear_to_srgb);
            Side {
                color: neon(Color::rgb(r, g, b)),
                strength: side.strength + (1.0 - side.strength) * k,
            }
        }))
    }

    /// The theme's `[left, middle, right]` colours with the visualizer's
    /// mixed in, `mix` (0..1) of the way.
    pub fn over(&self, theme: [Color; 3], mix: f32) -> [Color; 3] {
        let [a, b] = self.0;
        let middle = Side {
            color: a.color.lerp(b.color, 0.5),
            strength: (a.strength + b.strength) * 0.5,
        };
        let sides = [a, middle, b];
        std::array::from_fn(|i| {
            theme[i].lerp(sides[i].color, (sides[i].strength * mix).clamp(0.0, 1.0))
        })
    }
}

/// Summed colour of one hue step: red, green, blue, chroma.
type Bin = [f32; 4];

fn hue_bin(r: f32, g: f32, b: f32, max: f32, chroma: f32) -> usize {
    let h = if max == r {
        ((g - b) / chroma).rem_euclid(6.0)
    } else if max == g {
        (b - r) / chroma + 2.0
    } else {
        (r - g) / chroma + 4.0
    };
    (h / 6.0 * BINS as f32) as usize % BINS
}

/// Follows the visualizer's colours from frame to frame.
#[derive(Default)]
pub struct Sampler {
    hues: [[Bin; BINS]; 2],
    /// The hue step each side shows.
    picked: [Option<usize>; 2],
    tint: Tint,
}

impl Sampler {
    /// Takes in a frame (RGBA8, bottom row first) shown `dt` seconds after
    /// the last one.
    pub fn frame(&mut self, size: [u32; 2], px: &[u8], dt: f32) -> Tint {
        let [w, h] = size.map(|v| v as usize);
        if w == 0 || h == 0 || px.len() < w * h * 4 {
            return self.tint;
        }
        let mut now = [[[0.0f32; 4]; BINS]; 2];
        let mut seen = [0.0f32; 2];
        for gy in 0..GRID[1] {
            let y = (2 * gy + 1) * h / (2 * GRID[1]);
            for gx in 0..GRID[0] {
                let x = (2 * gx + 1) * w / (2 * GRID[0]);
                let side = usize::from(gx * GRID[1] + gy * GRID[0] >= GRID[0] * GRID[1]);
                seen[side] += 1.0;
                let at = (y * w + x) * 4;
                let [r, g, b] = [px[at], px[at + 1], px[at + 2]].map(|v| f32::from(v) / 255.0);
                let max = r.max(g).max(b);
                let chroma = max - r.min(g).min(b);
                if chroma < MIN_CHROMA {
                    continue;
                }
                let bin = &mut now[side][hue_bin(r, g, b, max, chroma)];
                for (sum, v) in bin.iter_mut().zip([r, g, b, 1.0]) {
                    *sum += v * chroma;
                }
            }
        }
        let gather = ease(dt, GATHER_S);
        let follow = ease(dt, FOLLOW_S);
        for side in 0..2 {
            for (bin, new) in self.hues[side].iter_mut().zip(&now[side]) {
                for (v, n) in bin.iter_mut().zip(new) {
                    *v += (n / seen[side].max(1.0) - *v) * gather;
                }
            }
            self.follow(side, follow);
        }
        self.tint
    }

    fn follow(&mut self, side: usize, follow: f32) {
        let hues = &self.hues[side];
        // A hue with its neighbours, so one on a step's edge counts whole.
        let around = |i: usize| -> Bin {
            let near = [(i + BINS - 1) % BINS, i, (i + 1) % BINS];
            std::array::from_fn(|c| near.iter().map(|&n| hues[n][c]).sum())
        };
        let best = (0..BINS)
            .max_by(|&a, &b| around(a)[3].total_cmp(&around(b)[3]))
            .unwrap_or(0);
        let pick = match self.picked[side] {
            Some(p) if around(best)[3] < around(p)[3] * TAKE_OVER => p,
            _ => best,
        };
        self.picked[side] = Some(pick);
        let [r, g, b, weight] = around(pick);
        let t = ((weight - FAINT) / (CLEAR - FAINT)).clamp(0.0, 1.0);
        let out = &mut self.tint.0[side];
        if weight > FAINT {
            let want = neon(Color::rgb(r / weight, g / weight, b / weight));
            // Nothing showed before: no need to come from the old colour.
            let k = if out.strength < 0.01 { 1.0 } else { follow };
            out.color = out.color.lerp(want, k);
        }
        out.strength += (t * t * (3.0 - 2.0 * t) - out.strength) * follow;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use stepcraft_render::{Shades, LOGO_SLOTS};

    const PINK: Color = Color::hex(0xEC008C);
    const VIOLET: Color = Color::hex(0x9A5CFF);
    const CYAN: Color = Color::hex(0x35E0FF);
    const THEME: [Color; 3] = [PINK, VIOLET, CYAN];
    const SIZE: [u32; 2] = [96, 54];

    fn picture(f: impl Fn(u32, u32) -> [u8; 3]) -> Vec<u8> {
        let mut px = Vec::new();
        for y in 0..SIZE[1] {
            for x in 0..SIZE[0] {
                let [r, g, b] = f(x, y);
                px.extend([r, g, b, 255]);
            }
        }
        px
    }

    /// The glow after `seconds` of the same picture.
    fn settle(s: &mut Sampler, px: &[u8], seconds: f32) -> [Color; 3] {
        let mut t = Tint::default();
        for _ in 0..(seconds * 60.0) as usize {
            t = s.frame(SIZE, px, 1.0 / 60.0);
        }
        t.over(THEME, 1.0)
    }

    fn near(a: Color, b: Color) -> bool {
        (a.r - b.r).abs() < 0.02 && (a.g - b.g).abs() < 0.02 && (a.b - b.b).abs() < 0.02
    }

    #[test]
    fn each_side_takes_its_half() {
        // Bottom row first: low x and low y is the lower left.
        let px = picture(|x, y| {
            if x * SIZE[1] + y * SIZE[0] < SIZE[0] * SIZE[1] {
                [200, 40, 0]
            } else {
                [0, 180, 40]
            }
        });
        let [left, _, right] = settle(&mut Sampler::default(), &px, 5.0);
        assert!(left.r > 0.8 && left.g < 0.5, "{left:?}");
        assert!(right.g > 0.8 && right.r < 0.4, "{right:?}");
    }

    #[test]
    fn never_dark() {
        // Every hue, from barely lit to full, still glows.
        for v in [20u8, 60, 255] {
            for c in [
                [v, 0, 0],
                [0, v, 0],
                [0, 0, v],
                [v, 0, v],
                [v / 2, 0, v],
                [v, v / 2, 0],
            ] {
                for g in settle(&mut Sampler::default(), &picture(|_, _| c), 5.0) {
                    assert!(luma(g) > MIN_LUMA - 0.01, "{c:?} gives {g:?}");
                }
            }
        }
    }

    #[test]
    fn colourless_frames_leave_the_theme() {
        for v in [0u8, 90, 255] {
            let got = settle(&mut Sampler::default(), &picture(|_, _| [v; 3]), 2.0);
            assert_eq!(got, THEME, "grey {v}");
        }
        // Also after a colourful preset faded to black.
        let mut s = Sampler::default();
        settle(&mut s, &picture(|_, _| [0, 200, 0]), 3.0);
        let got = settle(&mut s, &picture(|_, _| [0; 3]), 6.0);
        assert!(got.iter().zip(THEME).all(|(a, b)| near(*a, b)), "{got:?}");
    }

    #[test]
    fn follows_without_jumping_and_stays_bright_on_the_way() {
        let mut s = Sampler::default();
        settle(&mut s, &picture(|_, _| [255, 60, 0]), 3.0);
        let blue = picture(|_, _| [0, 60, 255]);
        let mut last = s.tint.over(THEME, 1.0)[0];
        for _ in 0..300 {
            let c = s.frame(SIZE, &blue, 1.0 / 60.0).over(THEME, 1.0)[0];
            let step = (c.r - last.r).abs().max((c.b - last.b).abs());
            assert!(step < 0.08, "jumped by {step}");
            assert!(luma(c) > luma(PINK) - 0.01);
            last = c;
        }
        assert!(last.b > 0.8 && last.r < 0.5, "{last:?}");
    }

    #[test]
    fn two_even_hues_dont_flicker() {
        let mut s = Sampler::default();
        let pic = |odd: u8| {
            picture(move |x, _| {
                if x % 2 == 0 {
                    [200 + odd, 0, 0]
                } else {
                    [0, 0, 220 - odd]
                }
            })
        };
        settle(&mut s, &pic(0), 3.0);
        let held = s.picked;
        for i in 0..120 {
            s.frame(SIZE, &pic(if i / 20 % 2 == 0 { 30 } else { 0 }), 1.0 / 60.0);
            assert_eq!(s.picked, held);
        }
    }

    #[test]
    fn follows_the_logo_the_visualizer_is_turned_to() {
        let green = Shades::new([0.0, 1.0, 0.1], [0.1, 1.0, 0.2]).unwrap();
        let logo = |strength| LogoTint {
            slots: [green; LOGO_SLOTS],
            strength,
            phase: 0.0,
        };
        // A red picture and a grey one both glow in the logo's green.
        for px in [picture(|_, _| [200, 0, 0]), picture(|_, _| [120; 3])] {
            let mut s = Sampler::default();
            settle(&mut s, &px, 3.0);
            for c in s.tint.recolored(&logo(1.0)).over(THEME, 1.0) {
                assert!(c.g > 0.8 && c.r < 0.5 && c.b < 0.6, "{c:?}");
                assert!(luma(c) > MIN_LUMA - 0.01);
            }
        }
        // Drifted off: as before.
        let mut s = Sampler::default();
        let plain = settle(&mut s, &picture(|_, _| [200, 0, 0]), 3.0);
        let off = s.tint.recolored(&logo(0.0)).over(THEME, 1.0);
        assert!(plain.iter().zip(off).all(|(a, b)| near(*a, b)), "{off:?}");
    }

    #[test]
    fn mix_zero_is_the_theme() {
        let mut s = Sampler::default();
        settle(&mut s, &picture(|_, _| [0, 200, 0]), 3.0);
        assert_eq!(s.tint.over(THEME, 0.0), THEME);
    }
}
