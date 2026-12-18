//! Colours and note quantization.

/// Straight (non-premultiplied) RGBA colour, components 0..1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Color {
    /// Red.
    pub r: f32,
    /// Green.
    pub g: f32,
    /// Blue.
    pub b: f32,
    /// Alpha.
    pub a: f32,
}

impl Color {
    /// Opaque white (no tint).
    pub const WHITE: Self = Self::rgb(1.0, 1.0, 1.0);
    /// Opaque black.
    pub const BLACK: Self = Self::rgb(0.0, 0.0, 0.0);
    /// Fully transparent.
    pub const TRANSPARENT: Self = Self::rgba(0.0, 0.0, 0.0, 0.0);

    /// Opaque colour from 0..1 components.
    pub const fn rgb(r: f32, g: f32, b: f32) -> Self {
        Self { r, g, b, a: 1.0 }
    }

    /// Colour from 0..1 components.
    pub const fn rgba(r: f32, g: f32, b: f32, a: f32) -> Self {
        Self { r, g, b, a }
    }

    /// Opaque colour from a `0xRRGGBB` literal.
    pub const fn hex(rgb: u32) -> Self {
        Self::rgb(
            ((rgb >> 16) & 0xff) as f32 / 255.0,
            ((rgb >> 8) & 0xff) as f32 / 255.0,
            (rgb & 0xff) as f32 / 255.0,
        )
    }

    /// Same colour with alpha replaced.
    pub const fn with_alpha(self, a: f32) -> Self {
        Self { a, ..self }
    }

    /// Multiply RGB by `k` (brightness), keeping alpha.
    pub fn scale_rgb(self, k: f32) -> Self {
        Self {
            r: self.r * k,
            g: self.g * k,
            b: self.b * k,
            a: self.a,
        }
    }

    /// Linear interpolation towards `other`.
    pub fn lerp(self, other: Self, t: f32) -> Self {
        let m = |a: f32, b: f32| a + (b - a) * t;
        Self {
            r: m(self.r, other.r),
            g: m(self.g, other.g),
            b: m(self.b, other.b),
            a: m(self.a, other.a),
        }
    }

    /// Premultiplied components as the GPU wants them.
    pub fn premultiplied(self) -> [f32; 4] {
        [self.r * self.a, self.g * self.a, self.b * self.a, self.a]
    }

    /// 8-bit components.
    pub fn to_rgba8(self) -> [u8; 4] {
        let c = |v: f32| (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
        [c(self.r), c(self.g), c(self.b), c(self.a)]
    }
}

impl Default for Color {
    fn default() -> Self {
        Self::WHITE
    }
}

/// Note quantization (the beat subdivision a note falls on), coloured StepMania-style.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Quant {
    /// 4th notes: red.
    Q4,
    /// 8th notes: blue.
    Q8,
    /// 12th notes: purple.
    Q12,
    /// 16th notes: yellow.
    Q16,
    /// 24th notes: pink.
    Q24,
    /// 32nd notes: orange.
    Q32,
    /// 48th notes: cyan.
    Q48,
    /// 64th notes: green.
    Q64,
    /// 192nd (and anything finer): grey.
    Q192,
}

impl Quant {
    /// All quantizations in order.
    pub const ALL: [Quant; 9] = [
        Quant::Q4,
        Quant::Q8,
        Quant::Q12,
        Quant::Q16,
        Quant::Q24,
        Quant::Q32,
        Quant::Q48,
        Quant::Q64,
        Quant::Q192,
    ];

    /// Index into [`Quant::ALL`].
    pub fn index(self) -> usize {
        self as usize
    }

    /// The note colour.
    pub fn color(self) -> Color {
        match self {
            Quant::Q4 => Color::hex(0xE8_2A_2A),   // red
            Quant::Q8 => Color::hex(0x2A_6C_F0),   // blue
            Quant::Q12 => Color::hex(0xA0_3C_E8),  // purple
            Quant::Q16 => Color::hex(0xF0_D2_28),  // yellow
            Quant::Q24 => Color::hex(0xF0_6C_C8),  // pink
            Quant::Q32 => Color::hex(0xF0_8C_1E),  // orange
            Quant::Q48 => Color::hex(0x28_D8_E8),  // cyan
            Quant::Q64 => Color::hex(0x3C_D0_50),  // green
            Quant::Q192 => Color::hex(0x9A_9A_9A), // grey
        }
    }

    /// Quantization of a note at `beat` (in quarter-note beats), using a
    /// 192-ticks-per-measure grid like StepMania (48 ticks per beat).
    pub fn from_beat(beat: f64) -> Self {
        let ticks = (beat * 48.0).round() as i64;
        let t = ticks.rem_euclid(48);
        if t == 0 {
            Quant::Q4
        } else if t % 24 == 0 {
            Quant::Q8
        } else if t % 16 == 0 {
            Quant::Q12
        } else if t % 12 == 0 {
            Quant::Q16
        } else if t % 8 == 0 {
            Quant::Q24
        } else if t % 6 == 0 {
            Quant::Q32
        } else if t % 4 == 0 {
            Quant::Q48
        } else if t % 3 == 0 {
            Quant::Q64
        } else {
            Quant::Q192
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quant_from_beat() {
        assert_eq!(Quant::from_beat(0.0), Quant::Q4);
        assert_eq!(Quant::from_beat(3.0), Quant::Q4);
        assert_eq!(Quant::from_beat(0.5), Quant::Q8);
        assert_eq!(Quant::from_beat(1.0 / 3.0), Quant::Q12);
        assert_eq!(Quant::from_beat(2.0 / 3.0), Quant::Q12);
        assert_eq!(Quant::from_beat(0.25), Quant::Q16);
        assert_eq!(Quant::from_beat(0.75), Quant::Q16);
        assert_eq!(Quant::from_beat(1.0 / 6.0), Quant::Q24);
        assert_eq!(Quant::from_beat(0.125), Quant::Q32);
        assert_eq!(Quant::from_beat(1.0 / 12.0), Quant::Q48);
        assert_eq!(Quant::from_beat(1.0 / 16.0), Quant::Q64);
        assert_eq!(Quant::from_beat(1.0 / 48.0), Quant::Q192);
        assert_eq!(Quant::from_beat(-0.5), Quant::Q8);
    }

    #[test]
    fn quant_colours_match_stepmania_hues() {
        let c = |q: Quant| q.color();
        // red: r dominant; blue: b dominant; yellow: r and g high, b low; etc.
        assert!(c(Quant::Q4).r > 0.8 && c(Quant::Q4).g < 0.3 && c(Quant::Q4).b < 0.3);
        assert!(c(Quant::Q8).b > 0.8 && c(Quant::Q8).r < 0.3);
        assert!(c(Quant::Q12).r > 0.5 && c(Quant::Q12).b > 0.8 && c(Quant::Q12).g < 0.3);
        assert!(c(Quant::Q16).r > 0.8 && c(Quant::Q16).g > 0.8 && c(Quant::Q16).b < 0.3);
        assert!(c(Quant::Q24).r > 0.8 && c(Quant::Q24).b > 0.6 && c(Quant::Q24).g < 0.5);
        assert!(
            c(Quant::Q32).r > 0.8 && (0.4..0.7).contains(&c(Quant::Q32).g) && c(Quant::Q32).b < 0.2
        );
        assert!(c(Quant::Q48).g > 0.8 && c(Quant::Q48).b > 0.8 && c(Quant::Q48).r < 0.3);
        assert!(c(Quant::Q64).g > 0.7 && c(Quant::Q64).r < 0.3 && c(Quant::Q64).b < 0.4);
        let g = c(Quant::Q192);
        assert!((g.r - g.g).abs() < 1e-6 && (g.g - g.b).abs() < 1e-6);
        // All distinct.
        for (i, a) in Quant::ALL.iter().enumerate() {
            for b in &Quant::ALL[i + 1..] {
                assert_ne!(a.color(), b.color());
            }
        }
    }

    #[test]
    fn premultiply() {
        assert_eq!(
            Color::rgba(1.0, 0.5, 0.0, 0.5).premultiplied(),
            [0.5, 0.25, 0.0, 0.5]
        );
        assert_eq!(Color::hex(0xff8000).to_rgba8(), [255, 128, 0, 255]);
    }
}
