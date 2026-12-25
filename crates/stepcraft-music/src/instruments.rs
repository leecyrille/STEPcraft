//! The instruments. Each one is synthesised from scratch: no samples.

use crate::dsp::*;
use std::f32::consts::TAU;

/// Samples between updates of a gliding pitch.
const PITCH_STEP: usize = 16;

/// A note for a pitched instrument, in samples.
#[derive(Clone, Copy, Debug)]
pub struct Voice {
    pub at: usize,
    /// Samples held.
    pub gate: usize,
    pub note: f32,
    pub vel: f32,
    /// Slide from this note.
    pub from: Option<f32>,
}

// ---- drums ---------------------------------------------------------------------------------

pub fn kick(sr: f32, punch: f32) -> Vec<f32> {
    let n = (0.42 * sr) as usize;
    let mut rng = Rng::new(11);
    let mut ph = 0.0f32;
    let mut hp = Svf::default();
    let mut b: Vec<f32> = (0..n)
        .map(|i| {
            let t = i as f32 / sr;
            let f = 52.0 + 95.0 * (-t * 32.0).exp() + 900.0 * punch * (-t * 260.0).exp();
            ph += f / sr;
            let amp = (-(t - 0.06).max(0.0) * 11.0).exp() * (1.0 - (t / 0.42)).max(0.0).sqrt();
            let click = hp.tick(rng.noise(), 2500.0, 0.7, sr).high * (-t * 380.0).exp();
            let knock = (TAU * 2300.0 * t).sin() * (-t * 420.0).exp();
            (ph * TAU).sin() * amp + (click * 0.55 + knock * 0.35) * punch
        })
        .collect();
    shape(&mut b, |x| soft(x * 2.6) * 0.95);
    bell(&mut b, 320.0, 0.9, -5.0, sr);
    bell(&mut b, 3600.0, 0.8, 3.0, sr);
    b
}

/// The eighties one: a hard crack, then a wall of room cut off by a gate.
pub fn snare(sr: f32, gate: f32) -> Stereo {
    let n = ((gate + 0.12) * sr) as usize;
    let mut out = Stereo::new(n);
    let mut rng = Rng::new(23);
    let (mut p1, mut p2) = (0.0f32, 0.0f32);
    let mut body = vec![0.0; n];
    let mut bp = Svf::default();
    for (i, s) in body.iter_mut().enumerate() {
        let t = i as f32 / sr;
        p1 += (182.0 + 120.0 * (-t * 70.0).exp()) / sr;
        p2 += (331.0 + 150.0 * (-t * 90.0).exp()) / sr;
        let tone =
            (p1 * TAU).sin() * (-t * 17.0).exp() + 0.5 * (p2 * TAU).sin() * (-t * 26.0).exp();
        let wires = bp.tick(rng.noise(), 1700.0, 0.55, sr).high * (-t * 19.0).exp();
        let crack = rng.noise() * (-t * 300.0).exp();
        *s = tone * 0.85 + wires * 0.75 + crack * 0.6;
    }
    shape(&mut body, |x| soft(x * 1.9));
    // The gated room, different on each side.
    for (c, ch) in [&mut out.l, &mut out.r].into_iter().enumerate() {
        let mut rng = Rng::new(31 + c as u32 * 7);
        let (mut lp, mut hp) = (Svf::default(), Svf::default());
        for (i, s) in ch.iter_mut().enumerate() {
            let t = i as f32 / sr;
            let env = (t / 0.012).min(1.0) * (-t * 3.2).exp();
            let shut = ((gate - t) / 0.035).clamp(0.0, 1.0);
            let x = lp.tick(rng.noise(), 5200.0 - 5000.0 * t, 0.6, sr).low;
            let x = hp.tick(x, 260.0, 0.7, sr).high;
            *s = body[i] * 0.8 + x * env * shut * 0.62;
        }
    }
    out.each(|b| {
        bell(b, 210.0, 1.0, 3.0, sr);
        bell(b, 4500.0, 0.7, 2.5, sr);
    });
    out
}

pub fn clap(sr: f32) -> Stereo {
    let n = (0.3 * sr) as usize;
    let mut out = Stereo::new(n);
    for (c, ch) in [&mut out.l, &mut out.r].into_iter().enumerate() {
        let mut rng = Rng::new(77 + c as u32);
        let mut bp = Svf::default();
        for (i, s) in ch.iter_mut().enumerate() {
            let t = i as f32 / sr;
            let mut e = 0.0f32;
            for k in 0..3 {
                let u = t - 0.011 * k as f32;
                if u >= 0.0 {
                    e = e.max((-u * 220.0).exp());
                }
            }
            let u = t - 0.033;
            if u >= 0.0 {
                e = e.max((-u * 17.0).exp() * 0.8);
            }
            *s = bp.tick(rng.noise(), 1400.0, 1.3, sr).band * e * 1.6;
        }
    }
    out
}

fn metal(sr: f32, n: usize, seed: u32, tune: f32) -> Vec<f32> {
    const F: [f32; 6] = [205.3, 304.4, 369.6, 522.7, 800.0, 1210.0];
    let mut rng = Rng::new(seed);
    let mut o: Vec<Osc> = (0..6).map(|_| Osc::new(rng.unit())).collect();
    (0..n)
        .map(|_| {
            let sq: f32 = o
                .iter_mut()
                .zip(F)
                .map(|(o, f)| o.pulse(f * tune * 4.1 / sr, 0.5))
                .sum();
            sq * 0.11 + rng.noise() * 0.45
        })
        .collect()
}

pub fn hat(sr: f32, open: bool) -> Stereo {
    let (len, fall) = if open { (0.34, 9.0) } else { (0.09, 62.0) };
    let n = (len * sr) as usize;
    let mut out = Stereo::new(n);
    for (c, ch) in [&mut out.l, &mut out.r].into_iter().enumerate() {
        let mut b = metal(sr, n, 41 + c as u32, 1.0);
        highpass(&mut b, 7200.0, 0.8, sr);
        highpass(&mut b, 6000.0, 0.7, sr);
        for (i, s) in b.iter_mut().enumerate() {
            let t = i as f32 / sr;
            *s *= (-t * fall).exp() * (1.0 - t / len).max(0.0);
        }
        *ch = b;
    }
    out.width(0.6);
    out
}

pub fn crash(sr: f32) -> Stereo {
    let n = (2.4 * sr) as usize;
    let mut out = Stereo::new(n);
    for (c, ch) in [&mut out.l, &mut out.r].into_iter().enumerate() {
        let mut b = metal(sr, n, 51 + c as u32, 1.37);
        highpass(&mut b, 3800.0, 0.6, sr);
        for (i, s) in b.iter_mut().enumerate() {
            let t = i as f32 / sr;
            *s *= (t / 0.003).min(1.0)
                * (0.65 * (-t * 2.3).exp() + 0.35 * (-t * 14.0).exp())
                * (1.0 - t / 2.4).max(0.0);
        }
        *ch = b;
    }
    out
}

/// Big gated tom. `pitch` in Hz.
pub fn tom(sr: f32, pitch: f32, pan: f32) -> Stereo {
    let n = (0.45 * sr) as usize;
    let mut rng = Rng::new(pitch as u32);
    let mut ph = 0.0f32;
    let mut lp = Svf::default();
    let mut b: Vec<f32> = (0..n)
        .map(|i| {
            let t = i as f32 / sr;
            ph += pitch * (1.0 + 0.9 * (-t * 24.0).exp()) / sr;
            let shut = ((0.4 - t) / 0.04).clamp(0.0, 1.0);
            let room = lp.tick(rng.noise(), 2600.0, 0.6, sr).low * (-t * 5.0).exp();
            ((ph * TAU).sin() * (-t * 7.5).exp()
                + room * 0.28
                + rng.noise() * 0.4 * (-t * 260.0).exp())
                * shut
        })
        .collect();
    shape(&mut b, |x| soft(x * 1.8));
    let (gl, gr) = ((1.0 - pan).min(1.0), (1.0 + pan).min(1.0));
    Stereo {
        l: b.iter().map(|s| s * gl).collect(),
        r: b.iter().map(|s| s * gr).collect(),
    }
}

/// Sub drop and a blast of noise.
pub fn impact(sr: f32) -> Stereo {
    let n = (2.6 * sr) as usize;
    let mut out = Stereo::new(n);
    let mut ph = 0.0f32;
    let sub: Vec<f32> = (0..n)
        .map(|i| {
            let t = i as f32 / sr;
            ph += (32.0 + 70.0 * (-t * 4.0).exp()) / sr;
            soft((ph * TAU).sin() * 1.8 * (-t * 2.4).exp()) * 0.7
        })
        .collect();
    for (c, ch) in [&mut out.l, &mut out.r].into_iter().enumerate() {
        let mut rng = Rng::new(91 + c as u32);
        let mut lp = Svf::default();
        for (i, s) in ch.iter_mut().enumerate() {
            let t = i as f32 / sr;
            let x = lp
                .tick(rng.noise(), 300.0 + 7000.0 * (-t * 5.0).exp(), 0.7, sr)
                .low;
            *s = sub[i] + x * (-t * 2.8).exp() * 0.5;
        }
    }
    reverb(
        &mut out,
        Verb {
            time: 2.2,
            predelay: 0.0,
            tone: 3500.0,
            wet: 0.35,
        },
        sr,
    );
    out
}

/// Noise and a rising tone over `len` samples, cut dead at the end.
pub fn riser(sr: f32, len: usize, note: f32) -> Stereo {
    let mut out = Stereo::new(len);
    for (c, ch) in [&mut out.l, &mut out.r].into_iter().enumerate() {
        let mut rng = Rng::new(61 + c as u32);
        let mut bp = Svf::default();
        let mut lp = Lp4::default();
        let mut o = [Osc::new(0.1), Osc::new(0.6), Osc::new(0.35)];
        for (i, s) in ch.iter_mut().enumerate() {
            let x = i as f32 / len as f32;
            let e = x * x;
            let n = bp
                .tick(rng.noise(), 350.0 * (24.0f32).powf(x), 2.0, sr)
                .band;
            let f = hz(note + 12.0 * x);
            let d = 0.004 * (c as f32 * 2.0 - 1.0);
            let t: f32 = o
                .iter_mut()
                .enumerate()
                .map(|(k, o)| o.saw(f * (1.0 + d + 0.006 * (k as f32 - 1.0)) / sr))
                .sum();
            let t = lp.tick(t, 400.0 + 6500.0 * e, 1.2, sr);
            // A tremolo that speeds up.
            let trem = 0.65 + 0.35 * (TAU * (4.0 * x + 14.0 * x * x)).cos();
            let end = ((len - i) as f32 / (0.004 * sr)).min(1.0);
            *s = (n * 1.1 + t * 0.13 * trem) * e * end;
        }
    }
    out
}

// ---- pitched -------------------------------------------------------------------------------

/// Bass character.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum BassTone {
    /// Round and plucky.
    Disco,
    /// Overdriven saws with a clean sub under them.
    Grind,
    /// Moving, detuned and wide.
    Reese,
}

pub fn bass(voices: &[Voice], n: usize, sr: f32, tone: BassTone, drive: f32) -> Stereo {
    let mut mid = vec![0.0f32; n];
    let mut side = vec![0.0f32; n];
    let mut sub = vec![0.0f32; n];
    let env = Adsr {
        a: 0.002,
        d: 0.25,
        s: 0.75,
        r: 0.05,
    };
    let (base, sweep, fall, q) = match tone {
        BassTone::Disco => (170.0, 1500.0, 13.0, 1.6),
        BassTone::Grind => (300.0, 3200.0, 9.0, 1.3),
        BassTone::Reese => (420.0, 1500.0, 3.0, 1.0),
    };
    let detune = match tone {
        BassTone::Disco => 0.05,
        BassTone::Grind => 0.09,
        BassTone::Reese => 0.22,
    };
    for v in voices {
        let gate = v.gate as f32 / sr;
        let len = (env.total(gate) * sr) as usize;
        let mut o = [Osc::new(0.0), Osc::new(0.33), Osc::new(0.71)];
        let mut s0 = Osc::new(0.0);
        let mut lp = Lp4::default();
        let mut lps = Svf::default();
        let note = v.note;
        // Keep the sub where speakers and pads can still use it.
        let low = if note < 34.0 { note } else { note - 12.0 };
        let low = if low < 26.0 { low + 12.0 } else { low };
        for i in 0..len.min(n.saturating_sub(v.at)) {
            let t = i as f32 / sr;
            let slide = v.from.map_or(0.0, |f| (f - note) * (-t * 60.0).exp());
            let e = env.at(t, gate) * v.vel;
            let f = hz(note + slide);
            let a = o[0].saw(f * (1.0 + detune * 0.0578) / sr);
            let b = o[1].saw(f * (1.0 - detune * 0.0578) / sr);
            let c = o[2].pulse(f * 0.5 / sr, 0.5);
            let fc = base + sweep * v.vel * (-t * fall).exp() + f * 2.0;
            let x = lp.tick(a + b + 0.45 * c, fc, q, sr);
            mid[v.at + i] += x * e * 0.5;
            side[v.at + i] += lps.tick(a - b, fc * 1.2, 0.7, sr).low * e * 0.22;
            sub[v.at + i] += s0.sine(hz(low + slide) / sr) * e;
        }
    }
    let gain = 1.0 + drive * 7.0;
    let make = 0.85 / soft(gain * 0.5).max(0.4);
    shape(&mut mid, |x| {
        let y = soft(x * gain + 0.12) - soft(0.12);
        // Fold the peaks back a little when pushed: that's the snarl.
        (y - 0.18 * drive * (y * 4.7).sin()) * make
    });
    highpass(&mut mid, 85.0, 0.7, sr);
    highpass(&mut side, 260.0, 0.7, sr);
    bell(&mut mid, 260.0, 0.8, -3.0, sr);
    if tone != BassTone::Disco {
        bell(&mut mid, 1300.0, 0.7, 3.5, sr);
        lowpass(&mut mid, 6500.0, 0.6, sr);
    }
    lowpass(&mut sub, 130.0, 0.7, sr);
    let wide = match tone {
        BassTone::Disco => 0.25,
        BassTone::Grind => 0.6,
        BassTone::Reese => 1.2,
    };
    let mut out = Stereo::new(n);
    for i in 0..n {
        let m = mid[i] * 0.72 + soft(sub[i] * 1.3) * 0.44;
        out.l[i] = m + side[i] * wide;
        out.r[i] = m - side[i] * wide;
    }
    out
}

/// Double-tracked distorted power chords. `voices` carry the root; notes with
/// `vel` below 0.75 are palm-muted.
pub fn guitar(voices: &[Voice], n: usize, sr: f32) -> Stereo {
    let mut out = Stereo::new(n);
    for (c, ch) in [&mut out.l, &mut out.r].into_iter().enumerate() {
        let mut rng = Rng::new(131 + c as u32 * 13);
        let mut b = vec![0.0f32; n];
        for v in voices {
            let muted = v.vel < 0.75;
            let env = if muted {
                Adsr {
                    a: 0.001,
                    d: 0.11,
                    s: 0.0,
                    r: 0.03,
                }
            } else {
                Adsr {
                    a: 0.001,
                    d: 1.6,
                    s: 0.55,
                    r: 0.06,
                }
            };
            let gate = v.gate as f32 / sr;
            let len = (env.total(gate) * sr) as usize;
            // The two takes are never quite together or in tune.
            let late = (rng.unit() * 0.006 * sr) as usize;
            let tune = rng.noise() * 0.05;
            let mut o: Vec<Osc> = (0..4).map(|_| Osc::new(rng.unit())).collect();
            let mut lp = Svf::default();
            let mut root = 0.0;
            let at = v.at + late;
            for i in 0..len.min(n.saturating_sub(at)) {
                let t = i as f32 / sr;
                let e = env.at(t, gate);
                if i.is_multiple_of(PITCH_STEP) {
                    root = hz(v.note + tune + 0.25 * (-t * 45.0).exp());
                }
                let mut x = 0.0;
                for (k, ratio) in [1.0, 1.498_307, 2.0].into_iter().enumerate() {
                    let f = root * ratio;
                    let w = [1.0, 0.8, 0.55][k];
                    x += o[k].pulse(f / sr, 0.28 + 0.07 * k as f32) * w * 0.5
                        + if k == 0 { o[3].saw(f / sr) * 0.5 } else { 0.0 };
                }
                let pick = rng.noise() * (-t * 350.0).exp() * 0.8;
                let fc = if muted {
                    900.0 + 1800.0 * (-t * 60.0).exp()
                } else {
                    4200.0
                };
                b[at + i] += lp.tick(x + pick, fc, 0.7, sr).low * e * v.vel.max(0.6) * 0.5;
            }
        }
        // Amp: tighten, two gain stages, then the speaker cabinet.
        highpass(&mut b, 130.0, 0.7, sr);
        bell(&mut b, 750.0, 0.6, 5.0, sr);
        shape(&mut b, |x| {
            let y = soft(x * 9.0 + 0.2) - 0.197;
            soft(y * 2.6)
        });
        highpass(&mut b, 95.0, 0.8, sr);
        lowpass(&mut b, 5600.0, 0.9, sr);
        lowpass(&mut b, 6800.0, 0.7, sr);
        bell(&mut b, 420.0, 1.0, -5.5, sr);
        bell(&mut b, 2700.0, 0.8, 6.0, sr);
        bell(&mut b, 125.0, 1.0, 3.0, sr);
        // The distortion keeps ringing on hiss: gate it to the notes.
        let mut g = vec![0.0f32; n];
        for v in voices {
            let end = (v.at + v.gate + (0.09 * sr) as usize).min(n);
            g[v.at.min(end)..end].fill(1.0);
        }
        let k = 1.0 - (-1.0 / (0.008 * sr)).exp();
        let mut e = 0.0;
        for (s, g) in b.iter_mut().zip(g) {
            e += (g - e) * k;
            *s *= e * 0.5;
        }
        *ch = b;
    }
    out
}

/// Lead character.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum LeadTone {
    /// Wide, singing saws.
    Neon,
    /// A screaming overdriven lead.
    Razor,
    /// Hollow pulse, a wink at the arcade.
    Arcade,
}

pub fn lead(voices: &[Voice], n: usize, sr: f32, tone: LeadTone) -> Stereo {
    let mut out = Stereo::new(n);
    let env = Adsr {
        a: 0.006,
        d: 0.35,
        s: 0.72,
        r: 0.16,
    };
    for (c, ch) in [&mut out.l, &mut out.r].into_iter().enumerate() {
        let side = c as f32 * 2.0 - 1.0;
        let mut rng = Rng::new(171 + c as u32);
        for v in voices {
            let gate = v.gate as f32 / sr;
            let len = (env.total(gate) * sr) as usize;
            let mut o: Vec<Osc> = (0..5).map(|_| Osc::new(rng.unit())).collect();
            let mut lp = Lp4::default();
            let mut lfo = Osc::new(0.0);
            for i in 0..len.min(n.saturating_sub(v.at)) {
                let t = i as f32 / sr;
                let slide = v.from.map_or(0.0, |f| (f - v.note) * (-t * 48.0).exp());
                let vib = lfo.sine(5.6 / sr) * 0.22 * ((t - 0.18) * 3.0).clamp(0.0, 1.0);
                let f = hz(v.note + slide + vib);
                let x = match tone {
                    LeadTone::Neon => {
                        let mut x = 0.0;
                        for (k, o) in o.iter_mut().enumerate() {
                            let d = (k as f32 - 2.0) * 0.0035 + side * 0.0012;
                            x += o.saw(f * (1.0 + d) / sr);
                        }
                        x * 0.32
                    }
                    LeadTone::Razor => {
                        let a = o[0].saw(f * (1.0 + side * 0.0016) / sr);
                        let b = o[1].saw(f * (1.0 - 0.004) / sr);
                        let s = o[2].pulse(f * 0.5 / sr, 0.35);
                        (a + b) * 0.5 + s * 0.25
                    }
                    LeadTone::Arcade => {
                        let w = 0.3 + 0.12 * (TAU * 0.7 * t).sin();
                        o[0].pulse(f * (1.0 + side * 0.0012) / sr, w) * 0.55
                            + o[1].pulse(f * 2.0 / sr, 0.5) * 0.14
                    }
                };
                let fc = 1300.0 + f * 2.5 + 4200.0 * v.vel * (-t * 5.0).exp();
                ch[v.at + i] += lp.tick(x, fc, 0.9, sr) * env.at(t, gate) * v.vel * 0.55;
            }
        }
        match tone {
            LeadTone::Razor => {
                highpass(ch, 240.0, 0.7, sr);
                shape(ch, |x| soft(soft(x * 6.0 + 0.1) * 1.9) * 0.6);
                bell(ch, 1100.0, 0.7, 2.5, sr);
                lowpass(ch, 6200.0, 0.8, sr);
            }
            _ => shape(ch, |x| soft(x * 1.5) * 0.7),
        }
        highpass(ch, 220.0, 0.7, sr);
    }
    out
}

/// Short plucked sequencer notes.
pub fn arp(voices: &[Voice], n: usize, sr: f32, bright: f32) -> Stereo {
    let mut out = Stereo::new(n);
    let env = Adsr {
        a: 0.001,
        d: 0.22,
        s: 0.12,
        r: 0.09,
    };
    for (j, v) in voices.iter().enumerate() {
        let gate = v.gate as f32 / sr;
        let len = (env.total(gate) * sr) as usize;
        let mut o = [Osc::new(0.0), Osc::new(0.4), Osc::new(0.8)];
        let mut lp = Lp4::default();
        let pan = if j.is_multiple_of(2) { -0.3 } else { 0.3 };
        let f = hz(v.note);
        for i in 0..len.min(n.saturating_sub(v.at)) {
            let t = i as f32 / sr;
            let x = o[0].saw(f * 1.003 / sr) * 0.5
                + o[1].pulse(f * 0.997 / sr, 0.3) * 0.4
                + o[2].pulse(f * 0.5 / sr, 0.5) * 0.2;
            let fc = 500.0 + f + (1800.0 + 5200.0 * bright) * v.vel * (-t * 15.0).exp();
            let y = lp.tick(x, fc, 1.7, sr) * env.at(t, gate) * v.vel * 0.6;
            out.l[v.at + i] += y * (1.0 - pan);
            out.r[v.at + i] += y * (1.0 + pan);
        }
    }
    out.each(|b| highpass(b, 230.0, 0.7, sr));
    out
}

/// Glassy FM bell, for the quiet and uneasy parts.
pub fn bell_keys(voices: &[Voice], n: usize, sr: f32) -> Stereo {
    let mut out = Stereo::new(n);
    for (j, v) in voices.iter().enumerate() {
        let len = (1.8 * sr) as usize;
        let f = hz(v.note);
        let pan = [-0.35, 0.2, 0.35, -0.2][j % 4];
        for i in 0..len.min(n.saturating_sub(v.at)) {
            let t = i as f32 / sr;
            let m = (TAU * f * 3.501 * t).sin() * 1.6 * (-t * 7.0).exp();
            let m2 = (TAU * f * 1.0 * t).sin() * 0.7 * (-t * 2.0).exp();
            let y = (TAU * f * t + m + m2).sin()
                * (t / 0.002).min(1.0)
                * (-t * 3.2).exp()
                * (1.0 - t / 1.8)
                * v.vel
                * 0.4;
            out.l[v.at + i] += y * (1.0 - pan);
            out.r[v.at + i] += y * (1.0 + pan);
        }
    }
    out
}

/// Pad character.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PadTone {
    /// Wide analogue strings.
    Strings,
    /// A dark synthetic choir.
    Choir,
}

pub fn pad(voices: &[Voice], n: usize, sr: f32, tone: PadTone, open: f32) -> Stereo {
    let mut out = Stereo::new(n);
    let env = Adsr {
        a: 0.09,
        d: 0.8,
        s: 0.85,
        r: 0.45,
    };
    for (c, ch) in [&mut out.l, &mut out.r].into_iter().enumerate() {
        let side = c as f32 * 2.0 - 1.0;
        let mut rng = Rng::new(211 + c as u32 * 5);
        for v in voices {
            let gate = v.gate as f32 / sr;
            let len = (env.total(gate) * sr) as usize;
            let mut o: Vec<Osc> = (0..5).map(|_| Osc::new(rng.unit())).collect();
            for i in 0..len.min(n.saturating_sub(v.at)) {
                let t = i as f32 / sr;
                let vib = 0.0012 * (TAU * (5.1 * t + 0.2 * v.note)).sin();
                let f = hz(v.note) * (1.0 + vib);
                let mut x = 0.0;
                for (k, o) in o.iter_mut().enumerate() {
                    let d = (k as f32 - 2.0) * 0.0042 + side * 0.0017;
                    x += o.saw(f * (1.0 + d) / sr);
                }
                ch[v.at + i] += x * 0.09 * env.at(t, gate) * v.vel;
            }
        }
        match tone {
            PadTone::Strings => {
                let mut lp = Svf::default();
                for (i, s) in ch.iter_mut().enumerate() {
                    let sweep = 1.0 + 0.25 * (TAU * 0.11 * i as f32 / sr + c as f32).sin();
                    *s = lp.tick(*s, (1100.0 + 3800.0 * open) * sweep, 0.7, sr).low;
                }
            }
            PadTone::Choir => {
                // "Aah" formants.
                let mut f = [Svf::default(); 4];
                for s in ch.iter_mut() {
                    let x = *s;
                    *s = f[0].tick(x, 640.0, 5.0, sr).band * 1.6
                        + f[1].tick(x, 1080.0, 7.0, sr).band * 1.1
                        + f[2].tick(x, 2650.0, 8.0, sr).band * 0.55
                        + f[3].tick(x, 320.0, 0.8, sr).low * 0.35;
                }
            }
        }
        highpass(ch, 170.0, 0.7, sr);
    }
    out
}
