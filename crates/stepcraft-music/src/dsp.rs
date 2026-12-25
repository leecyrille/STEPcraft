//! Building blocks: oscillators, filters, envelopes, saturation, delay and
//! reverb. Everything here runs offline (on the render thread), so clarity
//! and sound win over speed.

use std::f32::consts::{PI, TAU};

/// MIDI note number to Hz (69 = A4 = 440 Hz).
pub fn hz(note: f32) -> f32 {
    440.0 * ((note - 69.0) / 12.0).exp2()
}

/// Decibels to linear gain.
pub fn db(d: f32) -> f32 {
    10f32.powf(d / 20.0)
}

/// Small deterministic noise source: the same section always renders the same.
#[derive(Clone)]
pub struct Rng(u32);

impl Rng {
    pub fn new(seed: u32) -> Self {
        Self(seed.wrapping_mul(0x9E37_79B9) | 1)
    }
    pub fn next_u32(&mut self) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        self.0
    }
    /// 0..1
    pub fn unit(&mut self) -> f32 {
        (self.next_u32() >> 8) as f32 / (1u32 << 24) as f32
    }
    /// -1..1
    pub fn noise(&mut self) -> f32 {
        self.unit() * 2.0 - 1.0
    }
}

/// A band-limited (polyBLEP) oscillator; `inc` is frequency / sample rate.
#[derive(Clone, Copy)]
pub struct Osc {
    pub phase: f32,
}

fn blep(t: f32, dt: f32) -> f32 {
    if t < dt {
        let x = t / dt;
        2.0 * x - x * x - 1.0
    } else if t > 1.0 - dt {
        let x = (t - 1.0) / dt;
        x * x + 2.0 * x + 1.0
    } else {
        0.0
    }
}

impl Osc {
    pub fn new(phase: f32) -> Self {
        Self {
            phase: phase.rem_euclid(1.0),
        }
    }
    fn step(&mut self, inc: f32) -> f32 {
        let p = self.phase;
        self.phase += inc;
        if self.phase >= 1.0 {
            self.phase -= 1.0;
        }
        p
    }
    pub fn saw(&mut self, inc: f32) -> f32 {
        let p = self.step(inc);
        2.0 * p - 1.0 - blep(p, inc)
    }
    pub fn pulse(&mut self, inc: f32, width: f32) -> f32 {
        let p = self.step(inc);
        let q = if p < width {
            p + 1.0 - width
        } else {
            p - width
        };
        (if p < width { 1.0 } else { -1.0 }) + blep(p, inc) - blep(q, inc)
    }
    pub fn sine(&mut self, inc: f32) -> f32 {
        (self.step(inc) * TAU).sin()
    }
}

/// State variable filter (trapezoidal, stable under fast modulation).
#[derive(Clone, Copy, Default)]
pub struct Svf {
    a: f32,
    b: f32,
    /// The cutoff `g` was worked out for.
    cutoff: f32,
    g: f32,
}

/// The three outputs of [`Svf::tick`].
pub struct Bands {
    pub low: f32,
    pub band: f32,
    pub high: f32,
}

impl Svf {
    pub fn tick(&mut self, x: f32, cutoff: f32, q: f32, sr: f32) -> Bands {
        // A tangent per sample is most of a filter's cost; steps of a
        // thousandth in the cutoff can't be heard.
        if (cutoff - self.cutoff).abs() > 0.001 * cutoff {
            self.cutoff = cutoff;
            self.g = (PI * (cutoff / sr).clamp(0.0001, 0.47)).tan();
        }
        let g = self.g;
        // Keeps a filter fading into silence out of denormal numbers, which
        // are many times slower to work with.
        let x = x + 1e-18;
        let k = 1.0 / q;
        let a1 = 1.0 / (1.0 + g * (g + k));
        let a2 = g * a1;
        let v3 = x - self.b;
        let v1 = a1 * self.a + a2 * v3;
        let v2 = self.b + a2 * self.a + g * a2 * v3;
        self.a = 2.0 * v1 - self.a;
        self.b = 2.0 * v2 - self.b;
        Bands {
            low: v2,
            band: v1 * k,
            high: x - k * v1 - v2,
        }
    }
}

/// Four-pole low-pass: two [`Svf`]s in a row.
#[derive(Clone, Copy, Default)]
pub struct Lp4(Svf, Svf);

impl Lp4 {
    pub fn tick(&mut self, x: f32, cutoff: f32, q: f32, sr: f32) -> f32 {
        let y = self.0.tick(x, cutoff, 0.6, sr).low;
        self.1.tick(y, cutoff, q, sr).low
    }
}

/// Filter a whole buffer.
pub fn lowpass(buf: &mut [f32], fc: f32, q: f32, sr: f32) {
    let mut f = Svf::default();
    buf.iter_mut().for_each(|s| *s = f.tick(*s, fc, q, sr).low);
}
pub fn highpass(buf: &mut [f32], fc: f32, q: f32, sr: f32) {
    let mut f = Svf::default();
    buf.iter_mut().for_each(|s| *s = f.tick(*s, fc, q, sr).high);
}
/// Bell EQ: `gain` dB at `fc`.
pub fn bell(buf: &mut [f32], fc: f32, q: f32, gain: f32, sr: f32) {
    let g = db(gain) - 1.0;
    let mut f = Svf::default();
    buf.iter_mut()
        .for_each(|s| *s += g * f.tick(*s, fc, q, sr).band);
}

/// Attack / decay / sustain / release, exponential segments. Times in seconds.
#[derive(Clone, Copy)]
pub struct Adsr {
    pub a: f32,
    pub d: f32,
    pub s: f32,
    pub r: f32,
}

impl Adsr {
    /// Level `t` seconds into a note held for `gate` seconds.
    pub fn at(&self, t: f32, gate: f32) -> f32 {
        let on = |t: f32| {
            if t < self.a {
                t / self.a
            } else {
                self.s + (1.0 - self.s) * (-(t - self.a) * 4.0 / self.d.max(1e-4)).exp()
            }
        };
        if t < gate {
            on(t)
        } else {
            on(gate) * (-(t - gate) * 5.0 / self.r.max(1e-4)).exp()
        }
    }
    /// Seconds until the note is inaudible.
    pub fn total(&self, gate: f32) -> f32 {
        gate + self.r * 1.6
    }
}

const OS: usize = 4;
const TAPS: usize = 64;

fn os_kernel() -> [f32; TAPS] {
    let mut k = [0.0; TAPS];
    let mut sum = 0.0;
    for (i, v) in k.iter_mut().enumerate() {
        let x = i as f32 - (TAPS as f32 - 1.0) / 2.0;
        let fc = 0.42 / OS as f32;
        let sinc = (TAU * fc * x).sin() / (PI * x);
        let w = 0.42 - 0.5 * (TAU * (i as f32 + 0.5) / TAPS as f32).cos()
            + 0.08 * (2.0 * TAU * (i as f32 + 0.5) / TAPS as f32).cos();
        *v = sinc * w;
        sum += *v;
    }
    k.iter_mut().for_each(|v| *v /= sum);
    k
}

/// Dot product in lanes, so the compiler can vectorise it.
fn dot(a: &[f32], b: &[f32]) -> f32 {
    let mut acc = [0.0f32; 8];
    for (x, y) in a.chunks_exact(8).zip(b.chunks_exact(8)) {
        for i in 0..8 {
            acc[i] += x[i] * y[i];
        }
    }
    acc.iter().sum()
}

/// Close to `tanh`, at a fraction of the cost.
pub fn soft(x: f32) -> f32 {
    let x = x.clamp(-3.0, 3.0);
    x * (27.0 + x * x) / (27.0 + 9.0 * x * x)
}

/// Run a buffer through a waveshaper at four times the sample rate, so heavy
/// distortion doesn't fold back down as fizz. The filters' delay (under a
/// millisecond) is taken out again.
pub fn shape(buf: &mut [f32], f: impl Fn(f32) -> f32) {
    const PER: usize = TAPS / OS;
    let k = os_kernel();
    // One short filter for each of the new samples, oldest input first.
    let mut phase = [[0.0f32; PER]; OS];
    for (p, taps) in phase.iter_mut().enumerate() {
        for (j, t) in taps.iter_mut().enumerate() {
            *t = k[p + (PER - 1 - j) * OS] * OS as f32;
        }
    }
    let n = buf.len();
    let mut dry = vec![0.0f32; PER - 1];
    dry.extend_from_slice(buf);
    dry.resize(n + 2 * PER, 0.0);
    let mut up = vec![0.0f32; (n + PER) * OS];
    for (w, o) in dry.windows(PER).zip(up.chunks_exact_mut(OS)) {
        for (taps, o) in phase.iter().zip(o) {
            *o = f(dot(w, taps));
        }
    }
    // Both filters are linear phase: TAPS - 1 oversampled samples together.
    // The kernel is symmetric, so it needs no turning round.
    for (w, s) in up.windows(TAPS).step_by(OS).zip(buf) {
        *s = dot(w, &k);
    }
}

/// A stereo buffer.
#[derive(Clone, Default)]
pub struct Stereo {
    pub l: Vec<f32>,
    pub r: Vec<f32>,
}

impl Stereo {
    pub fn new(n: usize) -> Self {
        Self {
            l: vec![0.0; n],
            r: vec![0.0; n],
        }
    }
    pub fn len(&self) -> usize {
        self.l.len()
    }
    pub fn each(&mut self, mut f: impl FnMut(&mut [f32])) {
        f(&mut self.l);
        f(&mut self.r);
    }
    /// Mix `other` in at sample `at`.
    pub fn add(&mut self, other: &Stereo, at: usize, gain: f32) {
        self.add_pan(other, at, gain, gain);
    }
    pub fn add_pan(&mut self, other: &Stereo, at: usize, gl: f32, gr: f32) {
        if at >= self.len() {
            return;
        }
        for (d, s) in self.l[at..].iter_mut().zip(&other.l) {
            *d += s * gl;
        }
        for (d, s) in self.r[at..].iter_mut().zip(&other.r) {
            *d += s * gr;
        }
    }
    pub fn gain(&mut self, g: f32) {
        self.each(|b| b.iter_mut().for_each(|s| *s *= g));
    }
    /// Stereo width: 0 = mono, 1 = as is, more = wider.
    pub fn width(&mut self, w: f32) {
        for (l, r) in self.l.iter_mut().zip(self.r.iter_mut()) {
            let (m, s) = ((*l + *r) * 0.5, (*l - *r) * 0.5 * w);
            *l = m + s;
            *r = m - s;
        }
    }
}

/// Ping-pong delay added on top of the dry sound. `time` in samples.
pub fn ping_pong(buf: &mut Stereo, time: usize, feedback: f32, wet: f32, tone: f32, sr: f32) {
    let time = time.max(1);
    let (mut dl, mut dr) = (vec![0.0f32; time], vec![0.0f32; time]);
    let (mut fl, mut fr) = (Svf::default(), Svf::default());
    let mut hp = Svf::default();
    let mut p = 0;
    for i in 0..buf.len() {
        let (ol, or) = (dl[p], dr[p]);
        let input = hp.tick((buf.l[i] + buf.r[i]) * 0.5, 250.0, 0.7, sr).high;
        dl[p] = fl.tick(input + or * feedback, tone, 0.6, sr).low;
        dr[p] = fr.tick(ol * feedback, tone, 0.6, sr).low;
        buf.l[i] += ol * wet;
        buf.r[i] += or * wet;
        p = (p + 1) % time;
    }
}

/// Reverb settings.
#[derive(Clone, Copy)]
pub struct Verb {
    /// Seconds to fall by 60 dB.
    pub time: f32,
    pub predelay: f32,
    /// High damping cutoff, Hz.
    pub tone: f32,
    pub wet: f32,
}

/// Eight-line feedback delay network with a little modulation, added on top.
pub fn reverb(buf: &mut Stereo, v: Verb, sr: f32) {
    const MS: [f32; 8] = [31.3, 37.9, 41.1, 47.7, 53.3, 61.9, 68.3, 79.1];
    let lens: Vec<usize> = MS.iter().map(|m| (m * 0.001 * sr) as usize).collect();
    let mut lines: Vec<Vec<f32>> = lens.iter().map(|l| vec![0.0; l + 64]).collect();
    let gains: Vec<f32> = MS
        .iter()
        .map(|m| 10f32.powf(-3.0 * m * 0.001 / v.time))
        .collect();
    let mut damp = [Svf::default(); 8];
    // Where each line is written, and how far behind it is read.
    let mut at = [0usize; 8];
    let mut delay = [0.0f32; 8];
    let pre = (v.predelay * sr) as usize;
    let (mut hl, mut hr) = (Svf::default(), Svf::default());
    // Input diffusion.
    let ap = |ms: f32| vec![0.0f32; (ms * 0.001 * sr) as usize + 1];
    let mut diff = [
        [ap(4.77), ap(3.59), ap(12.73), ap(9.31)],
        [ap(5.03), ap(3.83), ap(11.97), ap(8.87)],
    ];
    let n = buf.len();
    let dry = buf.clone();
    for i in 0..n {
        let (mut il, mut ir) = if i >= pre {
            (dry.l[i - pre], dry.r[i - pre])
        } else {
            (0.0, 0.0)
        };
        il = hl.tick(il, 180.0, 0.7, sr).high;
        ir = hr.tick(ir, 180.0, 0.7, sr).high;
        for (c, x) in [&mut il, &mut ir].into_iter().enumerate() {
            for a in diff[c].iter_mut() {
                let len = a.len();
                let d = a[i % len];
                let y = d - 0.6 * *x;
                a[i % len] = *x + 0.6 * y;
                *x = y;
            }
        }
        let mut o = [0.0f32; 8];
        // The modulation is far slower than this.
        if i.is_multiple_of(32) {
            for (j, d) in delay.iter_mut().enumerate() {
                let ph = TAU * (0.31 + 0.07 * j as f32) * i as f32 / sr + j as f32;
                *d = lens[j] as f32 + 9.0 + 8.0 * ph.sin();
            }
        }
        for (j, line) in lines.iter().enumerate() {
            let size = line.len();
            let pos = (at[j] + size) as f32 - delay[j];
            let k = pos as usize;
            let fr = pos - k as f32;
            let k = if k >= size { k - size } else { k };
            let next = if k + 1 == size { 0 } else { k + 1 };
            o[j] = line[k] * (1.0 - fr) + line[next] * fr;
        }
        // Householder feedback keeps the energy and mixes every line.
        let sum: f32 = o.iter().sum::<f32>() * 0.25;
        for (j, line) in lines.iter_mut().enumerate() {
            let x = damp[j].tick((o[j] - sum) * gains[j], v.tone, 0.6, sr).low;
            line[at[j]] = x + if j.is_multiple_of(2) { il } else { ir };
            at[j] = if at[j] + 1 == line.len() {
                0
            } else {
                at[j] + 1
            };
        }
        buf.l[i] += v.wet * 0.4 * (o[0] - o[2] + o[4] + o[6]);
        buf.r[i] += v.wet * 0.4 * (o[1] + o[3] - o[5] + o[7]);
    }
}

/// Slow stereo chorus.
pub fn chorus(buf: &mut Stereo, depth_ms: f32, rate: f32, wet: f32, sr: f32) {
    let size = (0.06 * sr) as usize;
    for (c, b) in [&mut buf.l, &mut buf.r].into_iter().enumerate() {
        let mut line = vec![0.0f32; size];
        let mut at = 0;
        let mut delay = [0.0f32; 2];
        for (i, s) in b.iter_mut().enumerate() {
            line[at] = *s;
            if i.is_multiple_of(8) {
                for (v, d) in delay.iter_mut().enumerate() {
                    let ph = TAU * (rate * i as f32 / sr + 0.25 * c as f32 + 0.5 * v as f32);
                    *d = (12.0 + 5.0 * v as f32 + depth_ms * ph.sin()) * 0.001 * sr;
                }
            }
            let mut y = 0.0;
            for d in delay {
                let pos = (at + size) as f32 - d;
                let k = pos as usize;
                let fr = pos - k as f32;
                y += line[k % size] * (1.0 - fr) + line[(k + 1) % size] * fr;
            }
            at = if at + 1 == size { 0 } else { at + 1 };
            *s = *s * (1.0 - wet * 0.3) + y * wet * 0.5;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shaping_keeps_time_and_level() {
        let mut b: Vec<f32> = (0..2000)
            .map(|i| (i as f32 * TAU * 440.0 / 48_000.0).sin() * 0.5)
            .collect();
        let dry = b.clone();
        shape(&mut b, |x| x);
        for i in 200..1800 {
            assert!((b[i] - dry[i]).abs() < 0.01, "{i}: {} {}", b[i], dry[i]);
        }
    }

    #[test]
    fn oscillators_are_centred() {
        let mut o = Osc::new(0.0);
        let mean: f32 = (0..48_000).map(|_| o.saw(100.0 / 48_000.0)).sum::<f32>() / 48_000.0;
        assert!(mean.abs() < 0.01);
        let mut o = Osc::new(0.0);
        let s: Vec<f32> = (0..4800).map(|_| o.pulse(100.0 / 48_000.0, 0.5)).collect();
        assert!(s.iter().all(|v| v.abs() < 1.3));
    }

    #[test]
    fn reverb_dies_away() {
        let mut b = Stereo::new(96_000);
        b.l[0] = 1.0;
        b.r[0] = 1.0;
        let v = Verb {
            time: 1.0,
            predelay: 0.01,
            tone: 6000.0,
            wet: 1.0,
        };
        reverb(&mut b, v, 48_000.0);
        let e = |a: usize, z: usize| b.l[a..z].iter().map(|s| s * s).sum::<f32>();
        assert!(e(4_800, 9_600) > 0.0);
        assert!(e(80_000, 96_000) < e(4_800, 20_800) * 1e-2);
    }
}
