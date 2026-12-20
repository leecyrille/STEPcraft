//! Arrow effects: where each arrow and receptor is drawn under the Accel,
//! Effect, Mini, Appearance, Scroll and Perspective modifiers. Ported from
//! StepMania 5's `ArrowEffects.cpp` (and the notefield camera in
//! `Player.cpp`), with its default theme metrics, which carry this notice:
//!
//! ```text
//! (c) 2001-2004 Chris Danford
//! All rights reserved.
//!
//! Permission is hereby granted, free of charge, to any person obtaining a
//! copy of this software and associated documentation files (the
//! "Software"), to deal in the Software without restriction, including
//! without limitation the rights to use, copy, modify, merge, publish,
//! distribute, and/or sell copies of the Software, and to permit persons to
//! whom the Software is furnished to do so, provided that the above
//! copyright notice(s) and this permission notice appear in all copies of
//! the Software and that both the above copyright notice(s) and this
//! permission notice appear in supporting documentation.
//!
//! THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS
//! OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF
//! MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT OF
//! THIRD PARTY RIGHTS. IN NO EVENT SHALL THE COPYRIGHT HOLDER OR HOLDERS
//! INCLUDED IN THIS NOTICE BE LIABLE FOR ANY CLAIM, OR ANY SPECIAL INDIRECT
//! OR CONSEQUENTIAL DAMAGES, OR ANY DAMAGES WHATSOEVER RESULTING FROM LOSS
//! OF USE, DATA OR PROFITS, WHETHER IN AN ACTION OF CONTRACT, NEGLIGENCE OR
//! OTHER TORTIOUS ACTION, ARISING OUT OF OR IN CONNECTION WITH THE USE OR
//! PERFORMANCE OF THIS SOFTWARE.
//! ```
//!
//! # Units
//!
//! Everything here is in StepMania's units: one arrow is 64 px and the
//! screen is [`ArrowEffects::screen_h`] px tall (480 in StepMania; the game
//! sets the real height of its canvas in arrows x 64, so effects tied to
//! the screen, like Hidden's fade line or Boost's ramp, span the same share
//! of the screen at every resolution). The game multiplies by its own
//! arrow size / 64 to get canvas pixels.
//!
//! A note's *y offset* is how far it is from its receptor along the
//! scroll, after the speed mod (positive = still to come). StepMania
//! applies Boost, Brake, Wave and Boomerang to the distance at 1X and then
//! multiplies by the speed; here they apply to the distance on screen, so
//! they look the same at every speed (in StepMania, high speeds push most
//! of the effect off screen).

use std::f32::consts::{PI, TAU};

use stepcraft_config::mods::{Accel, Appearance, Effect, Modifiers, Perspective, Scroll};

/// One arrow, in StepMania px.
pub const ARROW: f32 = 64.0;
/// StepMania's screen height.
pub const SM_SCREEN_H: f32 = 480.0;

// Default theme metrics ([ArrowEffects] in StepMania 5's _fallback metrics).
const BLINK_FREQ: f32 = 0.3333;
const BOOST_CLAMP: f32 = 400.0;
const BRAKE_CLAMP: f32 = 400.0;
const WAVE_MAGNITUDE: f32 = 20.0;
const WAVE_HEIGHT: f32 = 38.0;
const EXPAND_FREQ: f32 = 3.0;
const TIPSY_TIMER_FREQ: f32 = 1.2;
const TIPSY_COLUMN_FREQ: f32 = 1.8;
const TIPSY_MAGNITUDE: f32 = 0.4;
const TORNADO_OFFSET_FREQ: f32 = 6.0;
const DRUNK_COLUMN_FREQ: f32 = 0.2;
const DRUNK_OFFSET_FREQ: f32 = 10.0;
const DRUNK_MAGNITUDE: f32 = 0.5;
const BEAT_OFFSET_HEIGHT: f32 = 15.0;
const BEAT_PI_HEIGHT: f32 = 2.0;
const TINY_BASE: f32 = 0.5;
const CENTER_LINE_Y: f32 = 160.0;
const FADE_DIST_Y: f32 = 40.0;
/// Distance between the standard and reverse receptor rows in StepMania's
/// default theme (ReceptorArrowsYReverse - ReceptorArrowsYStandard).
pub const SM_REVERSE_OFFSET: f32 = 270.0;

/// StepMania's `SCALE`: map `x` from `[l1, h1]` to `[l2, h2]` (unclamped).
fn scale(x: f32, l1: f32, h1: f32, l2: f32, h2: f32) -> f32 {
    (x - l1) / (h1 - l1) * (h2 - l2) + l2
}

/// StepMania's `Quantize`: round to the nearest multiple of `step`.
fn quantize(x: f32, step: f32) -> f32 {
    (x / step + 0.5).floor() * step
}

/// Where one arrow or receptor is, relative to the notefield's origin (the
/// field's centre column line, halfway between the standard and reverse
/// receptor rows), in StepMania px before the camera.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Placement {
    /// Right of the field centre.
    pub x: f32,
    /// Below the field origin.
    pub y: f32,
    /// Toward the viewer.
    pub z: f32,
    /// Spin, degrees clockwise.
    pub rotation: f32,
    /// 0 or 1 (StepMania draws arrows either visible or not)...
    pub alpha: f32,
    /// ...with a white glow while fading between the two (0..1.3).
    pub glow: f32,
    /// Size (Tiny), 1 = one arrow.
    pub zoom: f32,
}

/// Per-player effect state, updated once a frame.
#[derive(Debug, Clone)]
pub struct ArrowEffects {
    accel: Accel,
    drunk: f32,
    dizzy: f32,
    confusion: f32,
    tiny: f32,
    flip: f32,
    invert: f32,
    tornado: f32,
    tipsy: f32,
    bumpy: f32,
    beat: f32,
    /// Mini as StepMania's fraction (1 = 100 %).
    mini: f32,
    hidden: f32,
    sudden: f32,
    stealth: f32,
    blink: f32,
    random_vanish: f32,
    /// 0..1 per column.
    reverse: Vec<f32>,
    centered: f32,
    tilt: f32,
    skew: f32,
    col_x: Vec<f32>,
    tornado_min: Vec<f32>,
    tornado_max: Vec<f32>,
    invert_dist: Vec<f32>,
    tipsy_now: Vec<f32>,
    beat_factor: f32,
    expand_seconds: f32,
    time: f32,
    song_beat: f32,
    /// Screen height in StepMania px (see the module docs).
    pub screen_h: f32,
    /// Distance between the standard and reverse receptor rows, StepMania px
    /// at zoom 1.
    pub reverse_offset: f32,
}

impl ArrowEffects {
    /// Effects for `mods` on a field of `columns` columns spaced one arrow
    /// apart. Plain play (`Modifiers::default()`) puts every arrow straight
    /// in its column.
    pub fn new(mods: &Modifiers, columns: usize) -> Self {
        let on = |e: Effect| if mods.has(e) { 1.0 } else { 0.0 };
        let ap = |a: Appearance| {
            if mods.appearance.contains(&a) {
                1.0
            } else {
                0.0
            }
        };
        let n = columns.max(1);
        let col_x: Vec<f32> = (0..n)
            .map(|i| (i as f32 - (n as f32 - 1.0) * 0.5) * ARROW)
            .collect();
        let reverse = (0..n)
            .map(|c| {
                let r = match mods.scroll {
                    Scroll::Standard | Scroll::Centered => false,
                    Scroll::Reverse => true,
                    Scroll::Split => c >= n / 2,
                    Scroll::Alternate => c % 2 == 1,
                    Scroll::Cross => {
                        let first = n / 4;
                        c >= first && c <= n - 1 - first
                    }
                };
                if r {
                    1.0
                } else {
                    0.0
                }
            })
            .collect();
        let (tilt, skew) = match mods.perspective {
            Perspective::Overhead => (0.0, 0.0),
            Perspective::Hallway => (-1.0, 0.0),
            Perspective::Distant => (1.0, 0.0),
            Perspective::Incoming => (-1.0, 1.0),
            Perspective::Space => (1.0, 1.0),
        };
        // Tornado limits: the columns within 3 (2 on wide fields).
        let width = if n > 4 { 2 } else { 3 };
        let mut tornado_min = vec![0.0; n];
        let mut tornado_max = vec![0.0; n];
        for c in 0..n {
            let a = c.saturating_sub(width);
            let b = (c + width).min(n - 1);
            tornado_min[c] = col_x[a..=b].iter().copied().fold(f32::MAX, f32::min);
            tornado_max[c] = col_x[a..=b].iter().copied().fold(f32::MIN, f32::max);
        }
        // Invert: mirror within each half (4 columns per side in doubles).
        let per_side = if n == 8 { 4 } else { n };
        let invert_dist = (0..n)
            .map(|c| {
                let side = c / per_side;
                let on_side = c % per_side;
                let left_mid = (per_side as i32 - 1) / 2;
                let right_mid = (per_side as i32 + 1) / 2;
                let o = on_side as i32;
                let (first, last) = if o <= left_mid {
                    (0, left_mid)
                } else if o >= right_mid {
                    (right_mid, per_side as i32 - 1)
                } else {
                    (o / 2, o / 2)
                };
                let new_on_side = if first == last {
                    0
                } else {
                    scale(
                        o as f32,
                        first as f32,
                        last as f32,
                        last as f32,
                        first as f32,
                    )
                    .round() as usize
                };
                let new = side * per_side + new_on_side;
                col_x[new.min(n - 1)] - col_x[c]
            })
            .collect();
        ArrowEffects {
            accel: mods.accel,
            drunk: on(Effect::Drunk),
            dizzy: on(Effect::Dizzy),
            confusion: on(Effect::Confusion),
            tiny: on(Effect::Tiny),
            flip: on(Effect::Flip),
            invert: on(Effect::Invert),
            tornado: on(Effect::Tornado),
            tipsy: on(Effect::Tipsy),
            bumpy: on(Effect::Bumpy),
            beat: on(Effect::Beat),
            mini: mods.mini as f32 / 100.0,
            hidden: ap(Appearance::Hidden),
            sudden: ap(Appearance::Sudden),
            stealth: ap(Appearance::Stealth),
            blink: ap(Appearance::Blink),
            random_vanish: ap(Appearance::RandomVanish),
            reverse,
            centered: if mods.scroll == Scroll::Centered {
                1.0
            } else {
                0.0
            },
            tilt,
            skew,
            col_x,
            tornado_min,
            tornado_max,
            invert_dist,
            tipsy_now: vec![0.0; n],
            beat_factor: 0.0,
            expand_seconds: 0.0,
            time: 0.0,
            song_beat: 0.0,
            screen_h: SM_SCREEN_H,
            reverse_offset: SM_REVERSE_OFFSET,
        }
    }

    /// Set the effects clock: `time` in seconds (the song time, so a
    /// recording and a live run look the same) and the visible song beat.
    pub fn set_clock(&mut self, time: f32, song_beat: f32) {
        self.time = time;
        self.song_beat = song_beat;
        self.expand_seconds = time.rem_euclid(TAU);
        if self.tipsy != 0.0 {
            let t = self.time * TIPSY_TIMER_FREQ;
            for (c, v) in self.tipsy_now.iter_mut().enumerate() {
                *v = (t + c as f32 * TIPSY_COLUMN_FREQ).cos() * ARROW * TIPSY_MAGNITUDE;
            }
        }
        self.beat_factor = beat_factor(song_beat);
    }

    /// Effects clock, seconds (Drunk, Tipsy, Blink).
    pub fn time(&self) -> f32 {
        self.time
    }

    fn k(&self) -> f32 {
        self.screen_h / SM_SCREEN_H
    }

    /// The notefield's zoom: Mini, and the slight shrink of a tilted camera.
    pub fn field_zoom(&self) -> f32 {
        let z = scale(self.mini, 0.0, 1.0, 1.0, 0.5);
        z * scale(self.tilt.abs(), 0.0, 1.0, 1.0, 0.9)
    }

    /// Camera tilt in degrees (positive tips the top of the field away),
    /// and the field's shift down the screen, StepMania px.
    pub fn tilt(&self) -> (f32, f32) {
        let rev = if self.reverse.first().copied().unwrap_or(0.0) > 0.5 {
            -1.0
        } else {
            1.0
        };
        let deg = scale(self.tilt, -1.0, 1.0, 30.0, -30.0) * rev;
        let y = if self.tilt > 0.0 {
            scale(self.tilt, 0.0, 1.0, 0.0, -45.0)
        } else {
            scale(self.tilt, 0.0, -1.0, 0.0, -20.0)
        } * rev;
        (deg, y)
    }

    /// Skew: 0 = the camera looks at this field, 1 = at the screen centre.
    pub fn skew(&self) -> f32 {
        self.skew
    }

    /// The camera is tilted (Hallway, Distant, Incoming, Space).
    pub fn has_perspective(&self) -> bool {
        self.tilt != 0.0
    }

    /// Anything moves arrows off their columns or bends holds.
    pub fn bends(&self) -> bool {
        self.drunk + self.tornado + self.tipsy + self.bumpy + self.beat != 0.0
            || self.accel == Accel::Boomerang
            || self.has_perspective()
    }

    /// Anything at all differs from plain play on screen (the game then
    /// places arrows through these effects instead of straight down the
    /// lanes).
    pub fn active(&self) -> bool {
        self.bends()
            || self.accel != Accel::Normal
            || self.dizzy + self.confusion + self.tiny + self.flip + self.invert != 0.0
            || self.mini != 0.0
            || self.hidden + self.sudden + self.stealth + self.blink + self.random_vanish != 0.0
            || self.centered != 0.0
            || self.reverse.iter().any(|&r| r != 0.0)
    }

    /// Column `col` scrolls downward (reverse).
    pub fn reversed(&self, col: usize) -> bool {
        self.reverse.get(col).copied().unwrap_or(0.0) > 0.5
    }

    /// How far ahead (y offset) notes must be looked at so every visible
    /// one is drawn, for a field whose far edge is `reach` px away.
    pub fn reach(&self, reach: f32) -> f32 {
        let k = self.k();
        let mut r = reach + WAVE_MAGNITUDE;
        if self.accel == Accel::Boost {
            r += BOOST_CLAMP * k;
        }
        if self.accel == Accel::Expand {
            r /= 0.75;
        }
        if self.accel == Accel::Boomerang {
            r = r.max(1.5 * self.screen_h) + ARROW;
        }
        r
    }

    /// Accel and Expand applied to a y offset (see the module docs).
    pub fn y_offset(&self, y: f32) -> f32 {
        if y < 0.0 {
            return y;
        }
        let k = self.k();
        let h = (SM_SCREEN_H + self.tilt.abs() * 200.0) * k;
        let mut out = y;
        match self.accel {
            Accel::Normal | Accel::Expand => {}
            Accel::Boost => {
                let new = y * 1.5 / ((y + h / 1.2) / h);
                out += (new - y).clamp(-BOOST_CLAMP * k, BOOST_CLAMP * k);
            }
            Accel::Brake => {
                let new = y * scale(y, 0.0, h, 0.0, 1.0);
                out += (new - y).clamp(-BRAKE_CLAMP * k, BRAKE_CLAMP * k);
            }
            Accel::Wave => out += WAVE_MAGNITUDE * (y / WAVE_HEIGHT).sin(),
            Accel::Boomerang => {
                let sh = self.screen_h;
                out = -out * out / sh + 1.5 * out;
            }
        }
        if self.accel == Accel::Expand {
            let mult = scale(
                (self.expand_seconds * EXPAND_FREQ).cos(),
                -1.0,
                1.0,
                0.75,
                1.75,
            );
            out *= mult;
        }
        out
    }

    /// Horizontal position of column `col` at y offset `y`, from the field
    /// centre (column spacing included).
    pub fn x(&self, col: usize, y: f32) -> f32 {
        let c = col.min(self.col_x.len() - 1);
        let mut x = 0.0;
        if self.tornado != 0.0 {
            let (lo, hi) = (self.tornado_min[c], self.tornado_max[c]);
            if hi > lo {
                let between = scale(self.col_x[c], lo, hi, -1.0, 1.0);
                let mut rads = between.clamp(-1.0, 1.0).acos();
                rads += y * TORNADO_OFFSET_FREQ / SM_SCREEN_H;
                let adjusted = scale(rads.cos(), -1.0, 1.0, lo, hi);
                x += (adjusted - self.col_x[c]) * self.tornado;
            }
        }
        if self.drunk != 0.0 {
            let angle =
                self.time + c as f32 * DRUNK_COLUMN_FREQ + y * DRUNK_OFFSET_FREQ / SM_SCREEN_H;
            x += self.drunk * angle.cos() * ARROW * DRUNK_MAGNITUDE;
        }
        if self.flip != 0.0 {
            let n = self.col_x.len();
            x += (self.col_x[n - 1 - c] - self.col_x[c]) * self.flip;
        }
        if self.invert != 0.0 {
            x += self.invert_dist[c] * self.invert;
        }
        if self.beat != 0.0 {
            let shift = self.beat_factor * (y / BEAT_OFFSET_HEIGHT + PI / BEAT_PI_HEIGHT).sin();
            x += self.beat * shift;
        }
        x += self.col_x[c];
        if self.tiny != 0.0 {
            // Tiny pulls the columns together, never apart.
            x *= TINY_BASE.powf(self.tiny).min(1.0);
        }
        x
    }

    /// Vertical position of column `col` at y offset `y`, from the field
    /// origin, with reverse (StepMania's `GetYPos`).
    pub fn y(&self, col: usize, y: f32) -> f32 {
        let c = col.min(self.reverse.len() - 1);
        let (shift, sc) = self.reverse_shift(c);
        let mut f = y * sc + shift;
        f += self.tipsy * self.tipsy_now[c];
        f
    }

    fn reverse_shift(&self, c: usize) -> (f32, f32) {
        let zoom = scale(self.mini, 0.0, 1.0, 1.0, 0.5).max(0.01);
        let r = self.reverse[c];
        let half = self.reverse_offset / zoom / 2.0;
        let shift = scale(r, 0.0, 1.0, -half, half);
        let shift = scale(self.centered, 0.0, 1.0, shift, 0.0);
        (shift, scale(r, 0.0, 1.0, 1.0, -1.0))
    }

    /// Depth of column `col` at y offset `y` (Bumpy).
    pub fn z(&self, _col: usize, y: f32) -> f32 {
        if self.bumpy != 0.0 {
            self.bumpy * 40.0 * (y / 16.0).sin()
        } else {
            0.0
        }
    }

    /// Spin of a receptor, degrees (Confusion).
    pub fn receptor_rotation(&self) -> f32 {
        if self.confusion != 0.0 {
            -((self.song_beat * self.confusion) % TAU).to_degrees()
        } else {
            0.0
        }
    }

    /// Spin of a note at `note_beat`, degrees (Confusion and Dizzy; Dizzy
    /// leaves hold heads alone).
    pub fn rotation(&self, note_beat: f32, hold_head: bool) -> f32 {
        let mut r = self.receptor_rotation();
        if self.dizzy != 0.0 && !hold_head {
            r += (((note_beat - self.song_beat) * self.dizzy) % TAU).to_degrees();
        }
        r
    }

    /// Arrow size from Tiny (1 = normal; Mini is in [`field_zoom`](Self::field_zoom)).
    pub fn zoom(&self) -> f32 {
        if self.tiny != 0.0 {
            TINY_BASE.powf(self.tiny)
        } else {
            1.0
        }
    }

    fn center_line(&self) -> f32 {
        let zoom = scale(self.mini, 0.0, 1.0, 1.0, 0.5).max(0.01);
        CENTER_LINE_Y * self.k() / zoom
    }

    /// How visible a note at y offset `y` is under the Appearance mods,
    /// 0..1 (StepMania's `ArrowGetPercentVisible`).
    pub fn percent_visible(&self, col: usize, y: f32) -> f32 {
        let c = col.min(self.tipsy_now.len() - 1);
        let y_pos = y + self.tipsy * self.tipsy_now[c];
        if y_pos < 0.0 {
            return 1.0;
        }
        let k = self.k();
        let center = self.center_line();
        let hs = self.hidden * self.sudden;
        let fade = FADE_DIST_Y * k;
        let mut adjust = 0.0;
        if self.hidden != 0.0 {
            let end = center + fade * scale(hs, 0.0, 1.0, -1.0, -1.25);
            let start = center + fade * scale(hs, 0.0, 1.0, 0.0, -0.25);
            adjust += self.hidden * scale(y_pos, start, end, 0.0, -1.0).clamp(-1.0, 0.0);
        }
        if self.sudden != 0.0 {
            let end = center + fade * scale(hs, 0.0, 1.0, 0.0, 0.25);
            let start = center + fade * scale(hs, 0.0, 1.0, 1.0, 1.25);
            adjust += self.sudden * scale(y_pos, start, end, -1.0, 0.0).clamp(-1.0, 0.0);
        }
        adjust -= self.stealth;
        if self.blink != 0.0 {
            let f = quantize((self.time * 10.0).sin(), BLINK_FREQ);
            adjust += scale(f, 0.0, 1.0, -1.0, 0.0);
        }
        if self.random_vanish != 0.0 {
            let d = (y_pos - center).abs();
            let real = 80.0 * k;
            adjust += scale(d, real, 2.0 * real, -1.0, 0.0) * self.random_vanish;
        }
        (1.0 + adjust).clamp(0.0, 1.0)
    }

    /// Alpha (0 or 1) and glow of a note at y offset `y`.
    pub fn alpha_glow(&self, col: usize, y: f32) -> (f32, f32) {
        let pv = self.percent_visible(col, y);
        let alpha = if pv > 0.5 { 1.0 } else { 0.0 };
        let glow = scale((pv - 0.5).abs(), 0.0, 0.5, 1.3, 0.0);
        (alpha, glow)
    }

    /// Everything about a note in column `col` at y offset `y` (raw, before
    /// Accel) on beat `note_beat`.
    pub fn note(&self, col: usize, raw_y: f32, note_beat: f32, hold_head: bool) -> Placement {
        let y = self.y_offset(raw_y);
        let (alpha, glow) = self.alpha_glow(col, y);
        Placement {
            x: self.x(col, y),
            y: self.y(col, y),
            z: self.z(col, y),
            rotation: self.rotation(note_beat, hold_head),
            alpha,
            glow,
            zoom: self.zoom(),
        }
    }

    /// A point along a hold body (no spin, no glow).
    pub fn body(&self, col: usize, raw_y: f32) -> Placement {
        let y = self.y_offset(raw_y);
        let (alpha, _) = self.alpha_glow(col, y);
        Placement {
            x: self.x(col, y),
            y: self.y(col, y),
            z: self.z(col, y),
            rotation: 0.0,
            alpha,
            glow: 0.0,
            zoom: self.zoom(),
        }
    }

    /// The receptor of column `col`.
    pub fn receptor(&self, col: usize) -> Placement {
        Placement {
            x: self.x(col, 0.0),
            y: self.y(col, 0.0),
            z: self.z(col, 0.0),
            rotation: self.receptor_rotation(),
            alpha: 1.0,
            glow: 0.0,
            zoom: self.zoom(),
        }
    }
}

/// StepMania's `UpdateBeat`: a sideways kick just after each beat,
/// alternating direction, peaking at 20 px.
fn beat_factor(song_beat: f32) -> f32 {
    const ACCEL: f32 = 0.2;
    const TOTAL: f32 = 0.5;
    let b = song_beat + ACCEL;
    if b < 0.0 {
        return 0.0;
    }
    let even = (b as i64) % 2 != 0;
    let mut f = b.fract();
    if f >= TOTAL {
        return 0.0;
    }
    f = if f < ACCEL {
        let s = scale(f, 0.0, ACCEL, 0.0, 1.0);
        s * s
    } else {
        let s = scale(f, ACCEL, TOTAL, 1.0, 0.0);
        1.0 - (1.0 - s) * (1.0 - s)
    };
    if even {
        f = -f;
    }
    f * 20.0
}

/// StepMania's notefield camera (`LoadMenuPerspective(45, ...)`): projects
/// field points to the canvas.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Camera {
    /// Canvas px per StepMania px (arrow size / 64).
    pub unit: f32,
    /// Field origin on the canvas: the field's centre x, and the y halfway
    /// between its standard and reverse receptor rows.
    pub origin: [f32; 2],
    /// Mini and tilt zoom ([`ArrowEffects::field_zoom`]).
    pub zoom: f32,
    /// Tilt, degrees, and the field's shift down the screen (StepMania px).
    pub tilt: (f32, f32),
    /// Vanishing point on the canvas.
    pub vanish: [f32; 2],
    /// Eye distance from the screen plane, canvas px.
    pub eye: f32,
}

impl Camera {
    /// The camera for a field at `origin` on a `canvas` (w, h) canvas.
    pub fn new(fx: &ArrowEffects, unit: f32, origin: [f32; 2], canvas: [f32; 2]) -> Self {
        let skew = fx.skew();
        let vx = scale(skew, 0.1, 1.0, origin[0], canvas[0] * 0.5);
        Camera {
            unit,
            origin,
            zoom: fx.field_zoom(),
            tilt: fx.tilt(),
            vanish: [vx, origin[1]],
            // 45 degree vertical field of view.
            eye: canvas[1] * 0.5 / (22.5f32).to_radians().tan(),
        }
    }

    /// Canvas position and scale of a field point.
    pub fn project(&self, p: &Placement) -> ([f32; 2], f32) {
        let u = self.unit * self.zoom;
        let (x, y, z) = (p.x * u, p.y * u, p.z * u);
        let (deg, shift) = self.tilt;
        let (s, c) = deg.to_radians().sin_cos();
        // Rotate about the field's x axis (top tips away for positive deg).
        let y2 = y * c - z * s;
        let z2 = y * s + z * c;
        let wx = self.origin[0] + x;
        let wy = self.origin[1] + shift * self.unit + y2;
        let k = self.eye / (self.eye - z2).max(1.0);
        let px = self.vanish[0] + (wx - self.vanish[0]) * k;
        let py = self.vanish[1] + (wy - self.vanish[1]) * k;
        ([px, py], u * k / self.unit)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use stepcraft_config::mods::Modifiers;

    fn fx(f: impl FnOnce(&mut Modifiers)) -> ArrowEffects {
        let mut m = Modifiers::default();
        f(&mut m);
        ArrowEffects::new(&m, 4)
    }

    #[test]
    fn plain_play_is_straight_columns() {
        let mut e = fx(|_| {});
        e.set_clock(1.0, 3.3);
        for c in 0..4 {
            let r = e.receptor(c);
            assert_eq!(r.x, (c as f32 - 1.5) * 64.0);
            assert_eq!(r.y, -135.0);
            let n = e.note(c, 200.0, 5.0, false);
            assert_eq!(n.x, r.x);
            assert_eq!(n.y, -135.0 + 200.0);
            assert_eq!((n.alpha, n.glow, n.zoom, n.rotation), (1.0, 0.0, 1.0, 0.0));
        }
        assert!(!e.bends() && !e.active());
        let cam = Camera::new(&e, 2.0, [960.0, 540.0], [1920.0, 1080.0]);
        let (p, s) = cam.project(&e.receptor(0));
        assert!((p[0] - (960.0 - 192.0)).abs() < 1e-3 && (p[1] - 270.0).abs() < 1e-3);
        assert!((s - 1.0).abs() < 1e-6);
    }

    #[test]
    fn reverse_and_split() {
        let r = fx(|m| m.scroll = Scroll::Reverse);
        assert_eq!(r.receptor(0).y, 135.0);
        assert_eq!(r.note(0, 100.0, 0.0, false).y, 35.0);
        let s = fx(|m| m.scroll = Scroll::Split);
        assert!(!s.reversed(1) && s.reversed(2));
        let a = fx(|m| m.scroll = Scroll::Alternate);
        assert!(!a.reversed(0) && a.reversed(1) && a.reversed(3));
        let x = fx(|m| m.scroll = Scroll::Cross);
        assert!(!x.reversed(0) && x.reversed(1) && x.reversed(2) && !x.reversed(3));
        let c = fx(|m| m.scroll = Scroll::Centered);
        assert_eq!(c.receptor(0).y, 0.0);
    }

    #[test]
    fn accel_shapes() {
        let b = fx(|m| m.accel = Accel::Boost);
        // Far notes are drawn closer than they are; the receptor stays put.
        assert!(b.y_offset(600.0) < 600.0);
        // ...and near ones further, so they rush in at the end.
        assert!(b.y_offset(100.0) > 100.0);
        assert_eq!(b.y_offset(0.0), 0.0);
        let br = fx(|m| m.accel = Accel::Brake);
        assert!(br.y_offset(200.0) < 200.0 && br.y_offset(200.0) > 0.0);
        let bm = fx(|m| m.accel = Accel::Boomerang);
        // Peak at 3/4 of the screen, back to the receptor at 1.5 screens.
        assert!((bm.y_offset(360.0) - 270.0).abs() < 1e-3);
        assert!(bm.y_offset(720.0).abs() < 1e-3);
        assert!(bm.reach(480.0) >= 720.0);
        let w = fx(|m| m.accel = Accel::Wave);
        assert!((w.y_offset(38.0 * PI / 2.0) - (38.0 * PI / 2.0 + 20.0)).abs() < 1e-3);
    }

    #[test]
    fn effects_move_arrows() {
        let mut d = fx(|m| _ = m.effects.insert(Effect::Drunk));
        d.set_clock(0.5, 0.0);
        assert_ne!(d.x(0, 100.0), d.x(0, 300.0));
        let f = fx(|m| _ = m.effects.insert(Effect::Flip));
        assert_eq!(f.receptor(0).x, 96.0);
        let i = fx(|m| _ = m.effects.insert(Effect::Invert));
        // Left <-> Down, Up <-> Right.
        assert_eq!(i.receptor(0).x, -32.0);
        assert_eq!(i.receptor(1).x, -96.0);
        assert_eq!(i.receptor(2).x, 96.0);
        let t = fx(|m| _ = m.effects.insert(Effect::Tiny));
        assert_eq!(t.receptor(3).x, 48.0);
        assert_eq!(t.zoom(), 0.5);
        let mut z = fx(|m| _ = m.effects.insert(Effect::Dizzy));
        z.set_clock(0.0, 1.0);
        assert!(z.rotation(2.0, false) > 50.0);
        assert_eq!(z.rotation(2.0, true), 0.0);
        let mut c = fx(|m| _ = m.effects.insert(Effect::Confusion));
        c.set_clock(0.0, 1.0);
        assert!(c.receptor(0).rotation < -50.0);
        let b = fx(|m| _ = m.effects.insert(Effect::Bumpy));
        assert!(b.z(0, 16.0 * PI / 2.0) > 39.0);
        let mut tp = fx(|m| _ = m.effects.insert(Effect::Tipsy));
        tp.set_clock(0.3, 0.0);
        assert_ne!(tp.receptor(0).y, tp.receptor(1).y);
        let tor = fx(|m| _ = m.effects.insert(Effect::Tornado));
        // At y 0 the arrows sit in their columns; further up they swing.
        assert!((tor.x(0, 0.0) - (-96.0)).abs() < 1e-3);
        assert!((tor.x(0, 120.0) - (-96.0)).abs() > 5.0);
    }

    #[test]
    fn beat_kicks_after_each_beat() {
        assert_eq!(beat_factor(0.5), 0.0);
        assert!(beat_factor(1.0).abs() > 10.0);
        assert!(beat_factor(1.0).signum() != beat_factor(2.0).signum());
    }

    #[test]
    fn appearance() {
        let h = fx(|m| _ = m.appearance.insert(Appearance::Hidden));
        // Visible far away, gone near the receptors, back once past them.
        assert_eq!(h.alpha_glow(0, 300.0).0, 1.0);
        assert_eq!(h.alpha_glow(0, 60.0).0, 0.0);
        assert_eq!(h.alpha_glow(0, -10.0).0, 1.0);
        assert!(h.alpha_glow(0, 140.0).1 > 0.5, "glows while fading");
        let s = fx(|m| _ = m.appearance.insert(Appearance::Sudden));
        assert_eq!(s.alpha_glow(0, 300.0).0, 0.0);
        assert_eq!(s.alpha_glow(0, 60.0).0, 1.0);
        let st = fx(|m| _ = m.appearance.insert(Appearance::Stealth));
        assert_eq!(st.alpha_glow(0, 100.0), (0.0, 0.0));
    }

    #[test]
    fn mini_and_perspective_camera() {
        let m = fx(|m| m.mini = 100);
        assert_eq!(m.field_zoom(), 0.5);
        let h = fx(|m| m.perspective = Perspective::Hallway);
        assert!(h.has_perspective() && h.bends());
        let cam = Camera::new(&h, 2.0, [960.0, 540.0], [1920.0, 1080.0]);
        // Hallway: the receptors (top) are further away, so smaller than
        // arrows near the bottom.
        let (_, top) = cam.project(&h.receptor(0));
        let (_, bottom) = cam.project(&h.note(0, 400.0, 0.0, false));
        assert!(top < bottom, "{top} {bottom}");
        let d = fx(|m| m.perspective = Perspective::Distant);
        let cam = Camera::new(&d, 2.0, [960.0, 540.0], [1920.0, 1080.0]);
        let (_, top) = cam.project(&d.receptor(0));
        let (_, bottom) = cam.project(&d.note(0, 400.0, 0.0, false));
        assert!(top > bottom);
    }
}
