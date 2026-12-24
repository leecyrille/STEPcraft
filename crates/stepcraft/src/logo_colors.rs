//! The colours of a song's logo, for the visualizer behind the song wheel
//! (docs/SPEC.md "Backgrounds and visualizer").
//!
//! [`LogoColors::of`] groups a banner's pixels by hue: a run of neighbouring
//! hues is one group, kept as a gradient from its darker to its lighter
//! shades, so the logo's separate colours stay separate instead of averaging
//! to brown. [`LogoFade`] is the timing: jump to each newly highlighted
//! logo, hold, then drift back to the visualizer's own colours.

use std::f64::consts::TAU;

use stepcraft_render::{srgb_to_linear, Image, LogoTint, Shades, LOGO_SLOTS};

/// Most colours taken from one logo.
const MAX_GROUPS: usize = 4;
/// Pixels looked at per logo, about.
const SAMPLES: usize = 2000;
/// Hue steps round the circle.
const BINS: usize = 48;
/// OKLab chroma below this is grey, black or white.
const MIN_CHROMA: f32 = 0.045;
/// OKLab lightness below this is too dark to see a colour in.
const MIN_LIGHT: f32 = 0.2;
/// A group reaches at most this many hue steps to each side of its peak.
const REACH: usize = 4;
/// Groups with a smaller share of the logo's colour are left out.
const MIN_SHARE: f32 = 0.03;
/// Logos with less of their area in colour count as black and white.
const MIN_COLOURED: f32 = 0.015;

/// One colour of a logo.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Group {
    shades: Shades,
    /// How much of the logo's colour it is.
    share: f32,
}

/// A logo's colours, largest first.
#[derive(Debug, Clone, PartialEq)]
pub struct LogoColors(Vec<Group>);

struct Sample {
    rgb: [f32; 3],
    light: f32,
    chroma: f32,
    bin: usize,
}

/// Linear RGB to OKLab.
fn oklab([r, g, b]: [f32; 3]) -> [f32; 3] {
    let l = (0.412_221_47 * r + 0.536_332_55 * g + 0.051_445_995 * b).cbrt();
    let m = (0.211_903_5 * r + 0.680_699_5 * g + 0.107_396_96 * b).cbrt();
    let s = (0.088_302_46 * r + 0.281_718_85 * g + 0.629_978_7 * b).cbrt();
    [
        0.210_454_26 * l + 0.793_617_8 * m - 0.004_072_047 * s,
        1.977_998_5 * l - 2.428_592_2 * m + 0.450_593_7 * s,
        0.025_904_037 * l + 0.782_771_77 * m - 0.808_675_77 * s,
    ]
}

/// The mean colour of `px`, by chroma (so white edges don't wash it out).
fn mean(px: &[&Sample]) -> [f32; 3] {
    let total: f32 = px.iter().map(|s| s.chroma).sum();
    let mut c = [0.0; 3];
    for s in px {
        for (sum, v) in c.iter_mut().zip(s.rgb) {
            *sum += v * s.chroma / total.max(1e-6);
        }
    }
    c
}

impl LogoColors {
    /// The colours of a premultiplied RGBA image; `None` when there is
    /// nothing to take (all black or transparent).
    pub fn of(img: &Image) -> Option<Self> {
        let (w, h) = (img.width as usize, img.height as usize);
        let step = ((w * h) as f64 / SAMPLES as f64).sqrt().ceil().max(1.0) as usize;
        let mut coloured = Vec::new();
        let (mut seen, mut pale) = (0usize, 0usize);
        for y in (step / 2..h).step_by(step) {
            for x in (step / 2..w).step_by(step) {
                let at = (y * w + x) * 4;
                let Some(&[r, g, b, a]) = img.data.get(at..at + 4) else {
                    continue;
                };
                if a < 128 {
                    continue;
                }
                seen += 1;
                let rgb = [r, g, b].map(|v| srgb_to_linear((f32::from(v) / f32::from(a)).min(1.0)));
                let [light, la, lb] = oklab(rgb);
                let chroma = la.hypot(lb);
                if chroma >= MIN_CHROMA && light >= MIN_LIGHT {
                    let turn =
                        lb.atan2(la).rem_euclid(std::f32::consts::TAU) / std::f32::consts::TAU;
                    coloured.push(Sample {
                        rgb,
                        light,
                        chroma,
                        bin: (turn * BINS as f32) as usize % BINS,
                    });
                } else if light > 0.5 {
                    pale += 1;
                }
            }
        }
        if (coloured.len() as f32) < MIN_COLOURED * seen as f32 || coloured.is_empty() {
            // Black and white: silver, if there is anything light in it.
            let silver = Shades::new([0.6, 0.72, 1.0], [1.0; 3])?;
            return (pale > 0).then(|| {
                LogoColors(vec![Group {
                    shades: silver,
                    share: 1.0,
                }])
            });
        }
        Some(LogoColors(Self::groups(&coloured)))
    }

    fn groups(px: &[Sample]) -> Vec<Group> {
        let mut raw = [0.0f32; BINS];
        for s in px {
            raw[s.bin] += s.chroma;
        }
        let total: f32 = raw.iter().sum();
        let hues: [f32; BINS] = std::array::from_fn(|i| {
            [1.0, 2.0, 1.0]
                .iter()
                .enumerate()
                .map(|(k, w)| raw[(i + BINS + k - 1) % BINS] * w / 4.0)
                .sum()
        });
        let mut taken = [false; BINS];
        let mut out: Vec<Group> = Vec::new();
        while let Some(peak) = (0..BINS)
            .filter(|&i| !taken[i] && hues[i] > 0.0)
            .max_by(|&a, &b| hues[a].total_cmp(&hues[b]))
        {
            let mut mine = [false; BINS];
            mine[peak] = true;
            for dir in [1, BINS - 1] {
                let mut last = hues[peak];
                for k in 1..=REACH {
                    let i = (peak + dir * k) % BINS;
                    // Up to the next group, or the valley before another hue.
                    if taken[i] || hues[i] > last * 1.15 {
                        break;
                    }
                    mine[i] = true;
                    last = hues[i];
                }
            }
            // The slope of a group already found isn't a colour of its own.
            let beside = [1, BINS - 1]
                .iter()
                .any(|d| taken[(peak + d) % BINS] && hues[(peak + d) % BINS] >= hues[peak]);
            for (t, m) in taken.iter_mut().zip(mine) {
                *t |= m;
            }
            let share = (0..BINS).filter(|&i| mine[i]).map(|i| raw[i]).sum::<f32>() / total;
            if beside || share < MIN_SHARE {
                continue;
            }
            let mut of: Vec<&Sample> = px.iter().filter(|s| mine[s.bin]).collect();
            of.sort_by(|a, b| a.light.total_cmp(&b.light));
            let end = (of.len() * 3 / 10).max(1);
            if let Some(shades) = Shades::new(mean(&of[..end]), mean(&of[of.len() - end..])) {
                out.push(Group { shades, share });
            }
        }
        out.sort_by(|a, b| b.share.total_cmp(&a.share));
        out.truncate(MAX_GROUPS);
        out
    }

    /// Plain colours (linear light), each as large as the others.
    pub fn plain(colours: &[[f32; 3]]) -> Self {
        LogoColors(
            colours
                .iter()
                .filter_map(|&c| Shades::new(c, c))
                .map(|shades| Group { shades, share: 1.0 })
                .collect(),
        )
    }

    /// The main colour of each of several logos (a pack's collage).
    pub fn main_of<'a>(logos: impl Iterator<Item = &'a LogoColors>) -> Self {
        LogoColors(
            logos
                .filter_map(|l| l.0.first().copied())
                .map(|g| Group { share: 1.0, ..g })
                .take(MAX_GROUPS)
                .collect(),
        )
    }

    /// The colours round [`LogoTint`]'s circle: each gets at least one slot,
    /// the larger ones more (by the root of their size, so a small accent
    /// still shows beside a big background). `None` without any colour.
    fn slots(&self) -> Option<[Shades; LOGO_SLOTS]> {
        let groups = &self.0[..self.0.len().min(LOGO_SLOTS)];
        groups.first()?;
        let mut count = vec![1usize; groups.len()];
        while count.iter().sum::<usize>() < LOGO_SLOTS {
            let next = (0..groups.len()).max_by(|&a, &b| {
                let need = |i: usize| groups[i].share.sqrt() / count[i] as f32;
                // The first (largest) wins a tie.
                need(a).total_cmp(&need(b)).then(b.cmp(&a))
            })?;
            count[next] += 1;
        }
        let mut all = groups
            .iter()
            .zip(count)
            .flat_map(|(g, n)| std::iter::repeat_n(g.shades, n));
        let first = all.next()?;
        Some(std::array::from_fn(|i| {
            if i == 0 {
                first
            } else {
                all.next().unwrap_or(first)
            }
        }))
    }
}

/// A new logo's colours are in after this long: a jump, but soft enough that
/// racing through the list flows from logo to logo instead of flashing.
const JUMP_S: f64 = 0.14;
/// Then they stay this long,
const HOLD_S: f64 = 12.0;
/// and drift back to the visualizer's own over this long.
const DRIFT_S: f64 = 25.0;
/// How far the picture turns to the logo's colours (some of its own stay).
const STRENGTH: f32 = 0.92;
/// One turn of the colours round the screen takes this long.
const TURN_S: f64 = 60.0;

/// Follows the highlighted logo's colours over time.
#[derive(Default)]
pub struct LogoFade {
    /// Colours and strength when the highlight last moved, and the new ones.
    from: Option<([Shades; LOGO_SLOTS], f32)>,
    to: Option<[Shades; LOGO_SLOTS]>,
    since: f64,
}

impl LogoFade {
    /// The highlight landed on a logo (`None`: one without colours).
    pub fn show(&mut self, logo: Option<&LogoColors>, now: f64) {
        self.from = self.at(now);
        self.to = logo.and_then(LogoColors::slots);
        self.since = now;
    }

    fn at(&self, now: f64) -> Option<([Shades; LOGO_SLOTS], f32)> {
        let t = (now - self.since).max(0.0);
        let k = (t / JUMP_S).min(1.0) as f32;
        let d = (((t - HOLD_S) / DRIFT_S).clamp(0.0, 1.0)) as f32;
        let full = STRENGTH * (1.0 - d * d * (3.0 - 2.0 * d));
        let (slots, strength) = match (&self.from, &self.to) {
            // Nothing to come from: the new colours only fade in.
            (Some((a, s)), Some(b)) if *s > 0.05 => {
                (LogoTint::blend_slots(a, b, k), s + (full - s) * k)
            }
            (_, Some(b)) => (*b, full * k),
            (Some((a, s)), None) => (*a, s * (1.0 - k)),
            (None, None) => return None,
        };
        (strength > 0.0).then_some((slots, strength))
    }

    /// What to draw the visualizer with now.
    pub fn tint(&self, now: f64) -> Option<LogoTint> {
        self.at(now).map(|(slots, strength)| LogoTint {
            slots,
            strength,
            phase: (now / TURN_S).fract() as f32 * TAU as f32,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn image(w: u32, h: u32, f: impl Fn(u32, u32) -> [u8; 4]) -> Image {
        let mut data = Vec::new();
        for y in 0..h {
            for x in 0..w {
                data.extend(f(x, y));
            }
        }
        Image {
            width: w,
            height: h,
            data,
        }
    }

    fn top(c: [f32; 3]) -> usize {
        (0..3).max_by(|&a, &b| c[a].total_cmp(&c[b])).unwrap()
    }

    #[test]
    fn separate_colours_stay_separate() {
        // Orange, blue and a small green mark on black with white text.
        let img = image(320, 100, |x, y| match (x, y) {
            (0..=119, _) => [250, 120, 10, 255],
            (120..=239, _) => [20, 60, 230, 255],
            (240..=269, 0..=59) => [20, 220, 60, 255],
            (270..=289, _) => [255, 255, 255, 255],
            _ => [0, 0, 0, 255],
        });
        let c = LogoColors::of(&img).unwrap();
        assert_eq!(c.0.len(), 3, "{c:?}");
        let mut tops: Vec<usize> = c.0.iter().map(|g| top(g.shades.light)).collect();
        tops.sort_unstable();
        assert_eq!(tops, [0, 1, 2]);
        // Each has a slot, the green one just one.
        let slots = c.slots().unwrap();
        assert_eq!(slots.iter().filter(|s| top(s.light) == 1).count(), 1);
    }

    #[test]
    fn a_gradient_is_one_colour_with_two_ends() {
        // Navy to sky blue.
        let img = image(300, 60, |x, _| {
            let t = x as f32 / 299.0;
            let ch = |a: f32, b: f32| (a + (b - a) * t) as u8;
            [ch(0.0, 90.0), ch(20.0, 170.0), ch(110.0, 255.0), 255]
        });
        let c = LogoColors::of(&img).unwrap();
        assert_eq!(c.0.len(), 1, "{c:?}");
        let s = c.0[0].shades;
        assert!(s.light[1] > s.dark[1] + 0.1, "{s:?}");
    }

    #[test]
    fn rainbows_give_several_colours() {
        let img = image(360, 20, |x, _| {
            let h = x as f32 / 60.0;
            let ch = |n: f32| {
                let k = (n + h).rem_euclid(6.0);
                ((1.0 - k.min(4.0 - k).clamp(0.0, 1.0)) * 255.0) as u8
            };
            [ch(5.0), ch(3.0), ch(1.0), 255]
        });
        assert_eq!(LogoColors::of(&img).unwrap().0.len(), MAX_GROUPS);
    }

    #[test]
    fn black_and_white_is_silver_and_black_is_nothing() {
        let bw = image(
            100,
            40,
            |x, _| if x < 30 { [240; 4] } else { [0, 0, 0, 255] },
        );
        let c = LogoColors::of(&bw).unwrap();
        assert_eq!(c.0.len(), 1);
        assert_eq!(c.0[0].shades.light, [1.0; 3]);
        assert_eq!(LogoColors::of(&image(50, 50, |_, _| [0, 0, 0, 255])), None);
        assert_eq!(LogoColors::of(&image(50, 50, |_, _| [0; 4])), None);
        assert_eq!(LogoColors::of(&image(0, 0, |_, _| [0; 4])), None);
    }

    #[test]
    fn jumps_holds_then_drifts_off() {
        let red = LogoColors::plain(&[[1.0, 0.0, 0.0]]);
        let blue = LogoColors::plain(&[[0.0, 0.0, 1.0]]);
        let mut f = LogoFade::default();
        assert_eq!(f.tint(5.0), None);
        f.show(Some(&red), 10.0);
        assert!((f.tint(10.0 + JUMP_S).unwrap().strength - STRENGTH).abs() < 1e-3);
        assert!((f.tint(10.0 + HOLD_S).unwrap().strength - STRENGTH).abs() < 1e-3);
        let half = f.tint(10.0 + HOLD_S + DRIFT_S / 2.0).unwrap().strength;
        assert!((half - STRENGTH / 2.0).abs() < 1e-2);
        assert_eq!(f.tint(10.0 + HOLD_S + DRIFT_S), None);
        // From the drift the next logo jumps back in.
        f.show(Some(&blue), 30.0);
        let t = f.tint(30.0 + JUMP_S).unwrap();
        assert_eq!(t.slots[0].light, [0.0, 0.0, 1.0]);
        assert!((t.strength - STRENGTH).abs() < 1e-3);
        // One without colours lets go.
        f.show(None, 40.0);
        assert!(f.tint(40.0).is_some());
        assert_eq!(f.tint(40.0 + JUMP_S), None);
    }

    #[test]
    fn racing_through_the_list_never_jumps_in_one_frame() {
        let logos =
            [[1.0, 0.0, 0.0], [0.0, 0.0, 1.0], [0.0, 1.0, 0.0]].map(|c| LogoColors::plain(&[c]));
        let mut f = LogoFade::default();
        f.show(Some(&logos[0]), 0.0);
        let mut last = f.tint(0.2).unwrap().slots[0].light;
        for i in 0..240 {
            let now = 0.2 + f64::from(i) / 60.0;
            if i % 4 == 0 {
                f.show(Some(&logos[(i as usize / 4) % 3]), now);
            }
            let c = f.tint(now).unwrap().slots[0].light;
            for k in 0..3 {
                assert!((c[k] - last[k]).abs() < 0.2, "{last:?} to {c:?}");
            }
            last = c;
        }
    }
}
