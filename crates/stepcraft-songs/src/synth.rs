//! Instruments the song pack adds to the ones from the training music. Like
//! those, every sound is synthesised: no samples.

use crate::dsp::*;
use crate::instruments::Voice;
use std::f32::consts::TAU;

fn mono(b: Vec<f32>) -> Stereo {
    Stereo { l: b.clone(), r: b }
}

// ---- drums ---------------------------------------------------------------------------------

/// How a kick is built.
#[derive(Clone, Copy)]
pub struct Kick {
    /// Where the pitch settles, Hz.
    pub low: f32,
    pub sweep: f32,
    pub fall: f32,
    /// Seconds.
    pub len: f32,
    pub click: f32,
    pub drive: f32,
}

pub fn kick(sr: f32, k: Kick) -> Stereo {
    let n = (k.len * sr) as usize;
    let mut rng = Rng::new(5);
    let mut hp = Svf::default();
    let mut ph = 0.0;
    let mut b: Vec<f32> = (0..n)
        .map(|i| {
            let t = i as f32 / sr;
            let f = k.low + k.sweep * (-t * k.fall).exp() + 1400.0 * k.click * (-t * 300.0).exp();
            ph += f / sr;
            let u = t / k.len;
            let amp = (1.0 - u).max(0.0).powf(0.7) * (-(t - 0.05).max(0.0) * 1.6 / k.len).exp();
            let c = hp.tick(rng.noise(), 3000.0, 0.7, sr).high * (-t * 420.0).exp();
            (ph * TAU).sin() * amp + c * 0.5 * k.click
        })
        .collect();
    shape(&mut b, |x| soft(x * (1.0 + k.drive)) * 0.95);
    if k.drive > 4.0 {
        // A hard kick: distort, colour, distort again.
        bell(&mut b, 900.0, 0.8, 5.0, sr);
        shape(&mut b, |x| soft(x * 2.2 + 0.1) - 0.1);
        lowpass(&mut b, 7000.0, 0.7, sr);
    } else {
        bell(&mut b, 300.0, 0.9, -4.0, sr);
    }
    let fade = (0.01 * sr) as usize;
    for (i, s) in b.iter_mut().rev().take(fade).enumerate() {
        *s *= i as f32 / fade as f32;
    }
    mono(b)
}

/// A tight drum & bass snare: a knock near 200 Hz and bright wires.
pub fn snare(sr: f32, tune: f32, len: f32) -> Stereo {
    let n = (len * sr) as usize;
    let mut out = Stereo::new(n);
    for (c, ch) in [&mut out.l, &mut out.r].into_iter().enumerate() {
        let mut rng = Rng::new(301 + c as u32);
        let mut centre = Rng::new(300);
        let (mut a, mut b, mut hp) = (0.0f32, 0.0f32, Svf::default());
        for (i, s) in ch.iter_mut().enumerate() {
            let t = i as f32 / sr;
            a += tune * (1.0 + 0.8 * (-t * 90.0).exp()) / sr;
            b += tune * 1.78 * (1.0 + 0.5 * (-t * 90.0).exp()) / sr;
            let tone =
                (a * TAU).sin() * (-t * 20.0).exp() + 0.45 * (b * TAU).sin() * (-t * 32.0).exp();
            let hiss = centre.noise() * 0.7 + rng.noise() * 0.5;
            let wires = hp.tick(hiss, 2100.0, 0.6, sr).high
                * (0.75 * (-t * 16.0).exp() + 0.9 * (-t * 90.0).exp());
            *s = (tone + wires * 0.8) * (1.0 - t / len).max(0.0).sqrt();
        }
        shape(ch, |x| soft(x * 2.1));
        bell(ch, 205.0, 1.2, 3.0, sr);
        bell(ch, 5200.0, 0.7, 2.0, sr);
    }
    out
}

/// Band of noise with a fast fall: shakers, rides and brushes.
pub fn tick(sr: f32, seed: u32, fc: f32, attack: f32, fall: f32, len: f32) -> Stereo {
    let n = (len * sr) as usize;
    let mut out = Stereo::new(n);
    for (c, ch) in [&mut out.l, &mut out.r].into_iter().enumerate() {
        let mut rng = Rng::new(seed + c as u32);
        let mut centre = Rng::new(seed + 9);
        let (mut a, mut b) = (Svf::default(), Svf::default());
        for (i, s) in ch.iter_mut().enumerate() {
            let t = i as f32 / sr;
            let x = centre.noise() * 0.8 + rng.noise() * 0.4;
            let x = a.tick(x, fc, 0.8, sr).high;
            let x = b.tick(x, fc * 1.7, 0.9, sr).low;
            *s = x * (t / attack).min(1.0) * (-t * fall).exp() * (1.0 - t / len).max(0.0);
        }
    }
    out
}

/// A ride cymbal: inharmonic partials and air.
pub fn ride(sr: f32) -> Stereo {
    let n = (0.9 * sr) as usize;
    let mut air = tick(sr, 420, 6500.0, 0.001, 6.0, 0.9);
    for (c, ch) in [&mut air.l, &mut air.r].into_iter().enumerate() {
        for (i, s) in ch.iter_mut().enumerate().take(n) {
            let t = i as f32 / sr;
            let ping: f32 = [3170.0, 4230.0, 5390.0, 6710.0, 8130.0]
                .iter()
                .enumerate()
                .map(|(k, f)| (TAU * (f + 9.0 * c as f32) * t + k as f32).sin())
                .sum();
            *s = *s * 0.6 + ping * 0.05 * (-t * 9.0).exp();
        }
    }
    air
}

/// Skins and blocks: a sine that drops onto its pitch, with a tap of noise.
pub fn tuned(sr: f32, f: f32, drop: f32, fall: f32, tap: f32, pan: f32) -> Stereo {
    let len = (5.0 / fall).min(0.6);
    let n = (len * sr) as usize;
    let mut rng = Rng::new(f as u32);
    let mut bp = Svf::default();
    let mut ph = 0.0;
    let mut b: Vec<f32> = (0..n)
        .map(|i| {
            let t = i as f32 / sr;
            ph += f * (1.0 + drop * (-t * 60.0).exp()) / sr;
            let x = (ph * TAU).sin() + 0.25 * (ph * 2.76 * TAU).sin() * (-t * 40.0).exp();
            let k = bp.tick(rng.noise(), 1800.0 + f, 0.8, sr).band * (-t * 160.0).exp();
            (x * (-t * fall).exp() + k * tap) * (1.0 - t / len)
        })
        .collect();
    shape(&mut b, |x| soft(x * 1.4) * 0.8);
    let (gl, gr) = ((1.0 - pan).min(1.0), (1.0 + pan).min(1.0));
    Stereo {
        l: b.iter().map(|s| s * gl).collect(),
        r: b.iter().map(|s| s * gr).collect(),
    }
}

/// A cowbell-like block from two square waves.
pub fn bell_block(sr: f32) -> Stereo {
    let n = (0.22 * sr) as usize;
    let (mut a, mut b) = (Osc::new(0.0), Osc::new(0.3));
    let mut f = Svf::default();
    mono(
        (0..n)
            .map(|i| {
                let t = i as f32 / sr;
                let x = a.pulse(562.0 / sr, 0.5) + b.pulse(845.0 / sr, 0.5);
                f.tick(x, 1100.0, 1.4, sr).band * (-t * 22.0).exp() * 0.5
            })
            .collect(),
    )
}

/// A fist on the body of an acoustic guitar.
pub fn thump(sr: f32) -> Stereo {
    let mut b = tuned(sr, 92.0, 0.7, 17.0, 0.8, 0.0);
    let knock = tuned(sr, 188.0, 0.2, 34.0, 0.7, -0.15);
    b.add(&knock, 0, 0.45);
    b
}

/// Nails across muted strings.
pub fn slap(sr: f32) -> Stereo {
    let n = (0.16 * sr) as usize;
    let mut out = Stereo::new(n);
    for (c, ch) in [&mut out.l, &mut out.r].into_iter().enumerate() {
        let mut rng = Rng::new(631 + c as u32);
        let (mut f, mut g) = (Svf::default(), Svf::default());
        for (i, s) in ch.iter_mut().enumerate() {
            let t = i as f32 / sr;
            let x = rng.noise() * ((-t * 60.0).exp() + 0.7 * (-(t - 0.012).abs() * 300.0).exp());
            let y = f.tick(x, 1500.0, 1.2, sr).band * 0.8 + g.tick(x, 330.0, 2.5, sr).band * 0.9;
            *s = soft(y * 1.5) * (1.0 - t / 0.16);
        }
    }
    out
}

/// The same sound backwards: a swell into the next section.
pub fn reversed(mut b: Stereo) -> Stereo {
    b.each(|c| c.reverse());
    b
}

// ---- pitched -------------------------------------------------------------------------------

/// Run `f(t, i)` over a voice and add it to a buffer.
fn play(v: &Voice, len: f32, sr: f32, out: &mut [f32], mut f: impl FnMut(f32) -> f32) {
    if v.at >= out.len() {
        return;
    }
    let n = (len * sr) as usize;
    for (i, o) in out[v.at..].iter_mut().take(n).enumerate() {
        *o += f(i as f32 / sr);
    }
}

fn slide(v: &Voice, t: f32, speed: f32) -> f32 {
    v.from.map_or(0.0, |f| (f - v.note) * (-t * speed).exp())
}

/// A clean low sine under a bass line, one octave class for every note.
fn sub(voices: &[Voice], n: usize, sr: f32) -> Vec<f32> {
    let mut b = vec![0.0; n];
    let env = Adsr {
        a: 0.004,
        d: 0.4,
        s: 0.9,
        r: 0.04,
    };
    for v in voices {
        let mut low = v.note;
        while low > 40.0 {
            low -= 12.0;
        }
        let gate = v.gate as f32 / sr;
        let mut o = Osc::new(0.0);
        play(v, env.total(gate), sr, &mut b, |t| {
            o.sine(hz(low + slide(v, t, 50.0)) / sr) * env.at(t, gate) * v.vel
        });
    }
    shape(&mut b, |x| soft(x * 1.5));
    lowpass(&mut b, 170.0, 0.7, sr);
    b
}

/// The drum & bass Reese: detuned saws through a moving filter, driven, over
/// a clean sub. `wob` is filter swings a beat, 0 for a slow drift.
pub fn reese(voices: &[Voice], n: usize, sr: f32, beat: f32, wob: f32, drive: f32) -> Stereo {
    let low = sub(voices, n, sr);
    let mut out = Stereo::new(n);
    let env = Adsr {
        a: 0.003,
        d: 0.5,
        s: 0.85,
        r: 0.05,
    };
    for (c, ch) in [&mut out.l, &mut out.r].into_iter().enumerate() {
        let side = c as f32 * 2.0 - 1.0;
        for v in voices {
            let gate = v.gate as f32 / sr;
            let mut o = [0.0, 0.37, 0.61, 0.82].map(Osc::new);
            let (mut lp, mut notch) = (Lp4::default(), Svf::default());
            let start = v.at as f32 / sr;
            play(v, env.total(gate), sr, ch, |t| {
                let f = hz(v.note + slide(v, t, 40.0));
                let mut x = 0.0;
                for (k, o) in o.iter_mut().enumerate() {
                    let d = [-0.011, -0.004, 0.005, 0.0115][k] + side * 0.0016;
                    x += o.saw(f * (1.0 + d) / sr);
                }
                let lfo = if wob > 0.0 {
                    0.5 - 0.5 * (TAU * wob * t / beat).cos()
                } else {
                    0.45 + 0.35 * (TAU * 0.35 * (start + t)).sin()
                };
                let y = lp.tick(x * 0.3, 180.0 + 2600.0 * lfo * lfo * v.vel, 1.5, sr);
                // A notch that wanders gives it the hollow, phasing middle.
                let m = notch.tick(
                    y,
                    500.0 + 900.0 * (0.5 + 0.5 * (TAU * 0.6 * (start + t)).sin()),
                    0.8,
                    sr,
                );
                (y - 0.75 * m.band) * env.at(t, gate) * v.vel
            });
        }
        highpass(ch, 95.0, 0.7, sr);
        shape(ch, |x| {
            let y = soft(x * (1.5 + 7.0 * drive));
            y - 0.22 * drive * (y * 5.0).sin()
        });
        bell(ch, 280.0, 0.8, -2.5, sr);
        bell(ch, 1500.0, 0.7, 3.0, sr);
        lowpass(ch, 7000.0, 0.7, sr);
        highpass(ch, 110.0, 0.7, sr);
        for (s, l) in ch.iter_mut().zip(&low) {
            *s = *s * 0.42 + l * 0.6;
        }
    }
    out
}

/// A talking FM bass for bass house: the brightness opens and shuts in each note.
pub fn growl(voices: &[Voice], n: usize, sr: f32, beat: f32, rate: f32) -> Stereo {
    let low = sub(voices, n, sr);
    let mut b = vec![0.0; n];
    let env = Adsr {
        a: 0.003,
        d: 0.3,
        s: 0.8,
        r: 0.03,
    };
    for v in voices {
        let gate = v.gate as f32 / sr;
        let (mut p, mut f1, mut f2) = (0.0f32, Svf::default(), Svf::default());
        play(v, env.total(gate), sr, &mut b, |t| {
            p = (p + hz(v.note + slide(v, t, 35.0)) / sr).fract();
            let m = 0.5 - 0.5 * (TAU * rate * t / beat + 0.9).cos();
            let i = 1.0 + 5.0 * m * v.vel;
            let x = (TAU * p + i * (TAU * p * 2.0).sin() + 0.4 * i * (TAU * p * 3.0).sin()).sin();
            let y = f1.tick(x, 350.0 + 900.0 * m, 3.0, sr).band * 1.3
                + f2.tick(x, 1300.0 + 1500.0 * m, 4.0, sr).band
                + x * 0.35;
            y * env.at(t, gate) * v.vel
        });
    }
    shape(&mut b, |x| soft(x * 3.2) * 0.8);
    highpass(&mut b, 110.0, 0.7, sr);
    lowpass(&mut b, 7500.0, 0.7, sr);
    let mut out = mono(b);
    chorus(&mut out, 1.2, 0.5, 0.35, sr);
    for ch in [&mut out.l, &mut out.r] {
        highpass(ch, 110.0, 0.7, sr);
        for (s, l) in ch.iter_mut().zip(&low) {
            *s = *s * 0.42 + l * 0.65;
        }
    }
    out
}

/// A short round house bass: sine and a filtered square.
pub fn roll(voices: &[Voice], n: usize, sr: f32, bite: f32) -> Stereo {
    let mut b = vec![0.0; n];
    let env = Adsr {
        a: 0.002,
        d: 0.22,
        s: 0.55,
        r: 0.035,
    };
    for v in voices {
        let gate = v.gate as f32 / sr;
        let (mut a, mut o, mut lp) = (Osc::new(0.0), Osc::new(0.0), Lp4::default());
        play(v, env.total(gate), sr, &mut b, |t| {
            let f = hz(v.note + slide(v, t, 45.0));
            let s = a.sine(f / sr);
            let q = o.pulse(f / sr, 0.42);
            let fc = 160.0 + f + (400.0 + 2600.0 * bite) * v.vel * (-t * 22.0).exp();
            (s * 0.75 + lp.tick(q, fc, 1.5, sr) * 0.6) * env.at(t, gate) * v.vel
        });
    }
    shape(&mut b, |x| soft(x * 1.9) * 0.8);
    highpass(&mut b, 32.0, 0.7, sr);
    bell(&mut b, 700.0, 0.7, 3.0, sr);
    mono(b)
}

/// Drawbar organ with a click: garage basses and stabs.
pub fn organ(voices: &[Voice], n: usize, sr: f32, hold: f32) -> Stereo {
    let mut b = vec![0.0; n];
    let env = Adsr {
        a: 0.002,
        d: 0.28,
        s: hold,
        r: 0.05,
    };
    for v in voices {
        let gate = v.gate as f32 / sr;
        let mut p = 0.0f32;
        play(v, env.total(gate), sr, &mut b, |t| {
            p += hz(v.note + slide(v, t, 40.0)) / sr;
            if p > 64.0 {
                p -= 64.0;
            }
            let s = |r: f32| (TAU * p * r).sin();
            let click = (-t * 55.0).exp();
            let x = s(1.0)
                + 0.55 * s(2.0)
                + (0.18 + 0.5 * click) * s(3.0)
                + (0.12 + 0.35 * click) * s(4.0)
                + 0.3 * click * s(6.0);
            x * 0.45 * env.at(t, gate) * v.vel
        });
    }
    shape(&mut b, |x| soft(x * 1.5) * 0.8);
    mono(b)
}

/// A hollow, bouncing FM bass: the "donk" of hard club music.
pub fn donk(voices: &[Voice], n: usize, sr: f32) -> Stereo {
    let mut b = vec![0.0; n];
    for v in voices {
        let len = (v.gate as f32 / sr).min(0.3) + 0.04;
        let gate = len - 0.04;
        let mut p = 0.0f32;
        play(v, len, sr, &mut b, |t| {
            p = (p + hz(v.note + 7.0 * (-t * 90.0).exp()) / sr).fract();
            let i = 3.2 * (-t * 26.0).exp() + 0.5;
            let x = (TAU * p + i * (TAU * p * 2.0).sin()).sin();
            let e = (-t * 7.0).exp() * ((gate + 0.04 - t) / 0.04).clamp(0.0, 1.0);
            x * e * (t / 0.0015).min(1.0) * v.vel
        });
    }
    shape(&mut b, |x| soft(x * 2.0) * 0.8);
    mono(b)
}

/// Shape of a [`supersaw`] note.
#[derive(Clone, Copy)]
pub struct Saws {
    pub env: Adsr,
    /// Filter: resting cutoff, how far a note opens it and how fast it falls.
    pub base: f32,
    pub sweep: f32,
    pub fall: f32,
    pub detune: f32,
}

pub fn supersaw(voices: &[Voice], n: usize, sr: f32, s: Saws) -> Stereo {
    let mut out = Stereo::new(n);
    for (c, ch) in [&mut out.l, &mut out.r].into_iter().enumerate() {
        let side = c as f32 * 2.0 - 1.0;
        let mut rng = Rng::new(711 + c as u32 * 3);
        for v in voices {
            let gate = v.gate as f32 / sr;
            let mut o: Vec<Osc> = (0..7).map(|_| Osc::new(rng.unit())).collect();
            let mut lp = Lp4::default();
            let mut f = 0.0;
            let mut i = 0usize;
            play(v, s.env.total(gate), sr, ch, |t| {
                if i.is_multiple_of(16) {
                    f = hz(v.note + slide(v, t, 45.0));
                }
                i += 1;
                let mut x = 0.0;
                for (k, o) in o.iter_mut().enumerate() {
                    let d = (k as f32 - 3.0) / 3.0;
                    let g = if k == 3 { 1.0 } else { 0.62 };
                    x += g * o.saw(f * (1.0 + s.detune * (d + side * 0.12)) / sr);
                }
                let fc = s.base + f + s.sweep * v.vel * (-t * s.fall).exp();
                lp.tick(x * 0.2, fc, 0.9, sr) * s.env.at(t, gate) * v.vel
            });
        }
        shape(ch, |x| soft(x * 1.3) * 0.85);
        highpass(ch, 190.0, 0.7, sr);
    }
    out
}

/// A resonant acid line. Notes above 0.85 velocity are accents.
pub fn acid(voices: &[Voice], n: usize, sr: f32, open: f32) -> Stereo {
    let mut b = vec![0.0; n];
    let env = Adsr {
        a: 0.002,
        d: 0.3,
        s: 0.5,
        r: 0.02,
    };
    for v in voices {
        let gate = v.gate as f32 / sr;
        let acc = if v.vel > 0.85 { 1.0 } else { 0.0 };
        let (mut o, mut lp) = (Osc::new(0.0), Lp4::default());
        play(v, env.total(gate), sr, &mut b, |t| {
            let f = hz(v.note + slide(v, t, 30.0));
            let fc = 250.0
                + 900.0 * open
                + (900.0 + 2600.0 * open) * (1.0 + 0.7 * acc) * (-t * (14.0 - 5.0 * acc)).exp();
            lp.tick(o.saw(f / sr), fc, 5.5, sr) * env.at(t, gate) * (0.6 + 0.4 * acc)
        });
    }
    shape(&mut b, |x| soft(x * 3.0) * 0.6);
    highpass(&mut b, 140.0, 0.7, sr);
    mono(b)
}

/// Piano-like: stretched partials that fall at their own speeds, and a hammer.
pub fn piano(voices: &[Voice], n: usize, sr: f32) -> Stereo {
    let mut out = Stereo::new(n);
    let mut rng = Rng::new(811);
    for v in voices {
        let gate = v.gate as f32 / sr;
        let f = hz(v.note);
        let len = (gate + 0.25).min(4.0);
        let pan = ((v.note - 64.0) / 60.0).clamp(-0.35, 0.35);
        let parts = ((9000.0 / f) as usize).clamp(4, 14);
        let mut b = vec![0.0; (len * sr) as usize];
        for k in 1..=parts {
            let kf = k as f32;
            let fk = f * kf * (1.0 + 0.0004 * kf * kf).sqrt();
            let g = (0.62 + 0.25 * v.vel).powi(k as i32 - 1) * (1.0 + 0.4 * (kf * 0.8).sin());
            let fall = 0.9 + 0.45 * kf + f * 0.0015;
            for (d, ph) in [(-0.0006, rng.unit()), (0.0007, rng.unit())] {
                let mut o = Osc::new(ph * 0.1);
                for (i, s) in b.iter_mut().enumerate() {
                    let t = i as f32 / sr;
                    *s += o.sine(fk * (1.0 + d) / sr) * g * 0.5 * (-t * fall).exp();
                }
            }
        }
        let mut lp = Svf::default();
        for (i, s) in b.iter_mut().enumerate() {
            let t = i as f32 / sr;
            let hammer = lp.tick(rng.noise(), 1800.0, 0.7, sr).low * (-t * 120.0).exp() * 0.5;
            let stop = if t > gate {
                (-(t - gate) * 22.0).exp()
            } else {
                1.0
            };
            *s = (*s + hammer) * (t / 0.0015).min(1.0) * stop * v.vel * 0.4;
        }
        let one = Stereo { l: b.clone(), r: b };
        out.add_pan(&one, v.at, 1.0 - pan, 1.0 + pan);
    }
    out.each(|b| {
        shape(b, |x| soft(x * 1.2) * 0.85);
        bell(b, 2600.0, 0.7, 2.5, sr);
        highpass(b, 90.0, 0.7, sr);
    });
    out
}

/// A soft glassy pluck.
pub fn pluck(voices: &[Voice], n: usize, sr: f32) -> Stereo {
    let mut out = Stereo::new(n);
    for (j, v) in voices.iter().enumerate() {
        let pan = if j.is_multiple_of(2) { -0.22 } else { 0.22 };
        let mut b = vec![0.0; (0.7 * sr) as usize];
        let at0 = Voice { at: 0, ..*v };
        let mut p = 0.0f32;
        play(&at0, 0.7, sr, &mut b, |t| {
            p = (p + hz(v.note + slide(v, t, 60.0)) / sr).fract();
            let i = 1.9 * v.vel * (-t * 24.0).exp();
            let x = (TAU * p + i * (TAU * p * 2.0).sin()).sin()
                + 0.3 * (TAU * p * 2.0).sin() * (-t * 12.0).exp();
            x * (t / 0.002).min(1.0) * (-t * 6.5).exp() * (1.0 - t / 0.7).max(0.0) * v.vel * 0.6
        });
        let one = Stereo { l: b.clone(), r: b };
        out.add_pan(&one, v.at, 1.0 - pan, 1.0 + pan);
    }
    out
}

/// How a steel string is struck.
#[derive(Clone, Copy, PartialEq)]
pub enum Pick {
    Open,
    Tapped,
    Harmonic,
}

/// Steel-string acoustic guitar: a plucked-string model (Karplus-Strong) with a
/// tuned loop, a pick position, and a wooden body.
pub fn steel(voices: &[Voice], n: usize, sr: f32, pick: Pick, seed: u32) -> Stereo {
    let mut b = vec![0.0f32; n];
    let mut rng = Rng::new(901 + seed);
    for v in voices {
        let f = hz(v.note + rng.noise() * 0.025) * if pick == Pick::Harmonic { 2.0 } else { 1.0 };
        let period = sr / f;
        let (bright, damp, ring) = match pick {
            Pick::Open => (0.55 + 0.35 * v.vel, 0.16, 3.6),
            Pick::Tapped => (0.4 + 0.25 * v.vel, 0.3, 1.4),
            Pick::Harmonic => (0.3, 0.12, 4.0),
        };
        // The loop's filter delays by `damp`; an all-pass makes up the rest.
        let rest = period - damp;
        let whole = (rest - 0.3).floor();
        let fr = rest - whole;
        let ap = (1.0 - fr) / (1.0 + fr);
        let size = whole as usize;
        // Excite with a burst that has a gap where the pick sits.
        let mut lp = Svf::default();
        let raw: Vec<f32> = (0..size)
            .map(|_| {
                lp.tick(rng.noise(), 700.0 + 5200.0 * bright * bright, 0.6, sr)
                    .low
            })
            .collect();
        let gap = ((size as f32 * 0.17) as usize).max(1);
        let mut line: Vec<f32> = (0..size)
            .map(|i| raw[i] - 0.85 * raw[(i + size - gap) % size])
            .collect();
        let mean = line.iter().sum::<f32>() / size as f32;
        line.iter_mut().for_each(|s| *s -= mean);
        let e = (line.iter().map(|s| s * s).sum::<f32>() / size as f32)
            .sqrt()
            .max(1e-6);
        line.iter_mut().for_each(|s| *s *= 0.3 / e);
        let t60 = ring * (110.0 / f).powf(0.35);
        let keep = 10f32.powf(-3.0 / (f * t60));
        let stop = 10f32.powf(-3.0 / (f * 0.09));
        let gate = v.gate as f32 / sr;
        let (mut x1, mut a1, mut y1, mut at) = (0.0f32, 0.0f32, 0.0f32, 0usize);
        play(v, gate.min(t60) + 0.12, sr, &mut b, |t| {
            let x = line[at];
            let l = (1.0 - damp) * x + damp * x1;
            x1 = x;
            let y = ap * l + a1 - ap * y1;
            a1 = l;
            y1 = y;
            line[at] = y * if t > gate { stop } else { keep };
            at = (at + 1) % size;
            let bend = (t / 0.0012).min(1.0);
            x * bend * v.vel
        });
    }
    // The body: air and top-plate resonances around the direct sound.
    let dry = b.clone();
    let mut f = [Svf::default(); 5];
    const BODY: [(f32, f32, f32); 5] = [
        (104.0, 5.0, 0.7),
        (196.0, 6.0, 0.6),
        (395.0, 3.0, 0.6),
        (560.0, 3.0, 0.45),
        (2900.0, 1.2, 0.1),
    ];
    for (s, x) in b.iter_mut().zip(dry) {
        let mut y = x * 0.75;
        for (f, (fc, q, g)) in f.iter_mut().zip(BODY) {
            y += f.tick(x, fc, q, sr).band * g;
        }
        *s = y;
    }
    highpass(&mut b, 75.0, 0.7, sr);
    shape(&mut b, |x| soft(x * 1.2) * 0.85);
    let mut out = mono(b);
    chorus(&mut out, 0.5, 0.2, 0.12, sr);
    out
}

/// Upright-ish bass for the acoustic song: a dark string over a sine.
pub fn wood_bass(voices: &[Voice], n: usize, sr: f32) -> Stereo {
    let mut out = steel(voices, n, sr, Pick::Tapped, 77);
    out.each(|b| lowpass(b, 1100.0, 0.7, sr));
    let low = sub(voices, n, sr);
    for ch in [&mut out.l, &mut out.r] {
        for (s, l) in ch.iter_mut().zip(&low) {
            *s = *s * 0.7 + l * 0.45;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The strongest pitch near `want`, found by correlating with sines.
    fn pitch(b: &[f32], want: f32, sr: f32) -> f32 {
        let power = |f: f32| {
            let (mut c, mut s) = (0.0f64, 0.0f64);
            for (i, x) in b.iter().enumerate() {
                let p = std::f64::consts::TAU * f as f64 * i as f64 / sr as f64;
                let w = 0.5 - 0.5 * (std::f64::consts::TAU * i as f64 / b.len() as f64).cos();
                c += *x as f64 * w * p.cos();
                s += *x as f64 * w * p.sin();
            }
            c * c + s * s
        };
        (-60..=60)
            .map(|c| want * (c as f32 / 1200.0).exp2())
            .max_by(|a, b| power(*a).total_cmp(&power(*b)))
            .unwrap()
    }

    #[test]
    fn strings_are_in_tune() {
        let sr = 48_000.0;
        for note in [38.0, 50.0, 62.0, 74.0, 86.0] {
            let v = [Voice {
                at: 0,
                gate: 40_000,
                note,
                vel: 0.9,
                from: None,
            }];
            let b = steel(&v, 48_000, sr, Pick::Open, 0);
            let f = pitch(&b.l[4_000..36_000], hz(note), sr);
            let cents = 1200.0 * (f / hz(note)).log2();
            assert!(cents.abs() < 6.0, "{note}: {cents} cents out");
        }
    }
}
