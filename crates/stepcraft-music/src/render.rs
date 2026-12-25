//! Notes to audio: one stereo stem per layer.

use crate::dsp::*;
use crate::instruments::{self as ins, LeadTone, Voice};
use crate::score::{Drum, Layer, Note, Score};

/// A rendered layer: 16-bit, with headroom to twice full scale.
pub(crate) struct Stem {
    /// Interleaved stereo.
    pub data: Vec<i16>,
}

/// Turns stem samples back into floats.
pub(crate) const STEM_SCALE: f32 = 1.0 / 16_000.0;

impl Stem {
    fn new(b: &Stereo) -> Self {
        let q = |s: f32| (s / STEM_SCALE).clamp(-32_767.0, 32_767.0) as i16;
        // Cut the silent end off.
        let end =
            b.l.iter()
                .zip(&b.r)
                .rposition(|(l, r)| l.abs().max(r.abs()) > 2e-4)
                .map_or(0, |p| p + 1);
        Self {
            data: (0..end).flat_map(|i| [q(b.l[i]), q(b.r[i])]).collect(),
        }
    }
    pub fn frames(&self) -> usize {
        self.data.len() / 2
    }
}

/// Seconds a layer may ring into the next section.
fn tail(layer: Layer) -> f32 {
    match layer {
        Layer::Kick | Layer::Hats | Layer::Bass | Layer::Heavy => 0.6,
        Layer::Snare | Layer::Perc => 1.2,
        _ => 3.0,
    }
}

/// Bus level of each layer in the full mix.
fn level(layer: Layer) -> f32 {
    db(match layer {
        Layer::Kick => -6.0,
        Layer::Snare => -6.5,
        Layer::Hats => -7.0,
        Layer::Perc => -10.0,
        Layer::Bass => -9.5,
        Layer::Heavy => -8.0,
        Layer::Arp => -7.5,
        Layer::Pad => -7.0,
        Layer::Guitar => -13.5,
        Layer::Lead => -8.0,
        Layer::Fx => -11.0,
    })
}

/// Frames from the section's start to a beat.
pub(crate) fn frame_of(beat: f64, bpm: f64, sr: f32) -> usize {
    (beat * 60.0 / bpm * sr as f64).round() as usize
}

/// Render one layer of a section, its tail included.
pub(crate) fn layer(s: &Score, layer: Layer, drive: f32, sr: f32) -> Stem {
    let n = frame_of(s.beats(), s.bpm, sr) + (tail(layer) * sr) as usize;
    let beat = 60.0 / s.bpm as f32 * sr;
    if !s.hits.iter().any(|(l, _)| *l == layer) && !s.notes.iter().any(|(l, _)| *l == layer) {
        return Stem { data: Vec::new() };
    }
    let mut out = match layer {
        Layer::Kick | Layer::Snare | Layer::Hats | Layer::Perc | Layer::Fx => {
            drums(s, layer, n, sr)
        }
        Layer::Bass => ins::bass(&voices(s, layer, sr, true), n, sr, s.bass, drive * 0.55),
        Layer::Heavy => {
            let mut b = ins::bass(&voices(s, layer, sr, false), n, sr, s.heavy, drive);
            // The clean bass owns the bottom.
            b.each(|c| highpass(c, 150.0, 0.7, sr));
            b
        }
        Layer::Arp => {
            let v = voices(s, layer, sr, false);
            let mut b = if s.bells {
                ins::bell_keys(&v, n, sr)
            } else {
                ins::arp(&v, n, sr, 0.35 + 0.5 * s.open)
            };
            ping_pong(&mut b, (beat * 0.75) as usize, 0.42, 0.38, 4200.0, sr);
            let time = if s.bells { 2.4 } else { 1.3 };
            reverb(
                &mut b,
                Verb {
                    time,
                    predelay: 0.01,
                    tone: 5000.0,
                    wet: 0.16,
                },
                sr,
            );
            b
        }
        Layer::Pad => {
            let mut b = ins::pad(&voices(s, layer, sr, false), n, sr, s.pad, s.open);
            chorus(&mut b, 2.5, 0.37, 0.7, sr);
            reverb(
                &mut b,
                Verb {
                    time: 2.8,
                    predelay: 0.02,
                    tone: 4000.0,
                    wet: 0.22,
                },
                sr,
            );
            b.width(1.3);
            b
        }
        Layer::Guitar => {
            let mut b = ins::guitar(&voices(s, layer, sr, false), n, sr);
            reverb(
                &mut b,
                Verb {
                    time: 0.7,
                    predelay: 0.0,
                    tone: 3800.0,
                    wet: 0.06,
                },
                sr,
            );
            b.width(1.25);
            b
        }
        Layer::Lead => {
            let mut b = ins::lead(&voices(s, layer, sr, true), n, sr, s.lead);
            ping_pong(&mut b, (beat * 0.75) as usize, 0.36, 0.3, 3500.0, sr);
            reverb(
                &mut b,
                Verb {
                    time: 1.9,
                    predelay: 0.025,
                    tone: 5000.0,
                    wet: 0.13,
                },
                sr,
            );
            b
        }
    };
    out.gain(level(layer));
    if layer == Layer::Lead {
        out.gain(db(match s.lead {
            LeadTone::Neon => 5.0,
            LeadTone::Arcade => 3.0,
            LeadTone::Razor => -5.5,
        }));
    }
    // Never end on a step.
    let fade = (0.25 * sr) as usize;
    out.each(|b| {
        for (i, x) in b.iter_mut().rev().take(fade).enumerate() {
            *x *= i as f32 / fade as f32;
        }
    });
    Stem::new(&out)
}

/// The fanfare for a breakthrough: up two octaves in sixteenths and hold.
/// Only roots and fifths, so it fits whatever chord it lands on.
pub(crate) fn stinger(s: &Score, sr: f32) -> Stem {
    let step = frame_of(0.25, s.bpm, sr);
    let n = step * 16 + (2.5 * sr) as usize;
    let run = [0, 7, 12, 19, 24];
    let mut v: Vec<Voice> = Vec::new();
    for (i, up) in run.into_iter().enumerate() {
        let last = i + 1 == run.len();
        v.push(Voice {
            at: i * step,
            gate: if last { step * 6 } else { step * 9 / 10 },
            note: (s.tonic + up) as f32,
            vel: 1.0,
            from: None,
        });
    }
    // The last note is a chord.
    for down in [5, 12] {
        let top = v[4];
        v.push(Voice {
            note: top.note - down as f32,
            vel: 0.7,
            ..top
        });
    }
    let mut b = ins::lead(&v, n, sr, LeadTone::Neon);
    ping_pong(&mut b, step * 3, 0.4, 0.35, 5000.0, sr);
    let hall = Verb {
        time: 2.2,
        predelay: 0.02,
        tone: 6000.0,
        wet: 0.2,
    };
    reverb(&mut b, hall, sr);
    b.gain(db(-3.5));
    let fade = (0.25 * sr) as usize;
    b.each(|b| {
        for (i, x) in b.iter_mut().rev().take(fade).enumerate() {
            *x *= i as f32 / fade as f32;
        }
    });
    Stem::new(&b)
}

fn voices(s: &Score, layer: Layer, sr: f32, glide: bool) -> Vec<Voice> {
    let notes: Vec<Note> = s
        .notes
        .iter()
        .filter(|(l, _)| *l == layer)
        .map(|(_, n)| *n)
        .collect();
    let mut out: Vec<Voice> = Vec::with_capacity(notes.len());
    let mut prev: Option<Note> = None;
    for n in notes {
        // Slide only between notes that touch, and only the melody itself.
        let from = prev
            .filter(|p| glide && n.vel > 0.6 && p.vel > 0.6)
            .filter(|p| (p.beat + p.len / 0.95 - n.beat).abs() < 0.08)
            .filter(|p| p.note.abs_diff(n.note) <= 5)
            .map(|p| p.note as f32);
        out.push(Voice {
            at: frame_of(n.beat, s.bpm, sr),
            gate: frame_of(n.len.max(0.02), s.bpm, sr),
            note: n.note as f32,
            vel: n.vel,
            from,
        });
        if n.vel > 0.6 {
            prev = Some(n);
        }
    }
    out
}

fn mono(b: Vec<f32>) -> Stereo {
    Stereo { l: b.clone(), r: b }
}

/// The big toms, panned across the kit.
pub(crate) fn toms(sr: f32) -> [Stereo; 3] {
    [
        ins::tom(sr, 165.0, -0.45),
        ins::tom(sr, 118.0, 0.0),
        ins::tom(sr, 82.0, 0.45),
    ]
}

/// Seconds the snare's room is held open: about an eighth note.
pub(crate) fn snare_gate(bpm: f64) -> f32 {
    (30.0 / bpm as f32 * 0.95).clamp(0.14, 0.26)
}

fn drums(s: &Score, layer: Layer, n: usize, sr: f32) -> Stereo {
    let mut out = Stereo::new(n);
    let has = |f: &dyn Fn(Drum) -> bool| s.hits.iter().any(|(l, h)| *l == layer && f(h.drum));
    let empty = Stereo::default;
    let kick = if has(&|d| d == Drum::Kick) {
        mono(ins::kick(sr, if layer == Layer::Perc { 0.6 } else { 1.0 }))
    } else {
        empty()
    };
    let snare = if has(&|d| d == Drum::Snare) {
        ins::snare(sr, snare_gate(s.bpm))
    } else {
        empty()
    };
    let clap = if has(&|d| d == Drum::Clap) {
        ins::clap(sr)
    } else {
        empty()
    };
    let closed = if has(&|d| d == Drum::HatClosed) {
        ins::hat(sr, false)
    } else {
        empty()
    };
    let open = if has(&|d| d == Drum::HatOpen) {
        ins::hat(sr, true)
    } else {
        empty()
    };
    let tom = if has(&|d| matches!(d, Drum::Tom(_))) {
        toms(sr)
    } else {
        [empty(), empty(), empty()]
    };
    let crash = if has(&|d| d == Drum::Crash) {
        ins::crash(sr)
    } else {
        empty()
    };
    let impact = if has(&|d| d == Drum::Impact) {
        ins::impact(sr)
    } else {
        empty()
    };
    // The cymbal layers sit far lower than the drums that also play in them.
    let up = if layer == Layer::Perc { db(0.0) } else { 1.0 };
    let mut rng = Rng::new(7);
    for (_, h) in s.hits.iter().filter(|(l, _)| *l == layer) {
        let at = frame_of(h.beat, s.bpm, sr);
        let v = h.vel;
        match h.drum {
            Drum::Kick => out.add(&kick, at, v * up * 0.8),
            Drum::Snare => out.add(&snare, at, v * up),
            Drum::Clap => out.add(&clap, at, v * 0.8),
            Drum::HatClosed => {
                let v = v * (0.92 + 0.16 * rng.unit());
                out.add(&closed, at, v)
            }
            Drum::HatOpen => out.add(&open, at, v),
            Drum::Tom(i) => out.add(&tom[i as usize % 3], at, v * up),
            Drum::Crash => out.add(&crash, at, v * 0.55),
            Drum::Impact => out.add(&impact, at, v),
            Drum::Riser(beats) => {
                let len = frame_of(beats as f64, s.bpm, sr);
                out.add(&ins::riser(sr, len, s.root as f32 + 12.0), at, v * 0.8)
            }
        }
    }
    if layer == Layer::Snare {
        reverb(
            &mut out,
            Verb {
                time: 0.9,
                predelay: 0.0,
                tone: 4500.0,
                wet: 0.07,
            },
            sr,
        );
    }
    out
}

/// Samples between two points of the duck curve.
pub(crate) const DUCK_STEP: usize = 32;

/// How far everything makes way for the kick, 0..1, one point every
/// [`DUCK_STEP`] frames.
pub(crate) fn duck_curve(s: &Score, sr: f32) -> Vec<f32> {
    let n = (frame_of(s.beats(), s.bpm, sr) + (0.6 * sr) as usize) / DUCK_STEP + 2;
    let mut out = vec![0.0f32; n];
    let release = (60.0 / s.bpm as f32 * 0.55).min(0.3);
    for (_, h) in s
        .hits
        .iter()
        .filter(|(l, h)| *l == Layer::Kick && h.vel > 0.8)
    {
        let at = frame_of(h.beat, s.bpm, sr) as f32 / sr;
        let first = ((at - 0.004).max(0.0) * sr) as usize / DUCK_STEP;
        for (i, o) in out.iter_mut().enumerate().skip(first) {
            let t = (i * DUCK_STEP) as f32 / sr - at;
            let x = if t < 0.0 {
                1.0 + t / 0.004
            } else if t < 0.035 {
                1.0
            } else if t < 0.035 + release {
                let u = (t - 0.035) / release;
                0.5 + 0.5 * (u * std::f32::consts::PI).cos()
            } else {
                break;
            };
            *o = o.max(x.max(0.0));
        }
    }
    out
}

/// How much of the duck curve a layer takes.
pub(crate) fn duck_depth(layer: Layer) -> f32 {
    match layer {
        Layer::Bass => 0.85,
        Layer::Heavy => 0.6,
        Layer::Pad => 0.7,
        Layer::Arp => 0.4,
        Layer::Guitar => 0.4,
        Layer::Lead => 0.22,
        Layer::Fx => 0.3,
        _ => 0.0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::score::SectionKind;
    use crate::tracks::Track;

    /// Peak and loudness of every layer, and what it takes to render, to
    /// balance the mix by:
    /// `cargo test --release -p stepcraft-music balance -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn balance() {
        let sr = 48_000.0;
        for t in Track::all()
            .iter()
            .filter(|t| std::env::var("TRACK").map_or(true, |id| id == t.id))
        {
            for kind in [
                SectionKind::Verse,
                SectionKind::Drop,
                SectionKind::Breakdown,
            ] {
                let bpm = (t.bpm.0 + t.bpm.1) / 2.0;
                let s = Score::new(t, kind, bpm, 4, 0, 0);
                println!("{} {} {bpm}", t.id, kind.name());
                for l in Layer::ALL {
                    let at = std::time::Instant::now();
                    let stem = layer(&s, l, t.drive, sr);
                    let ms = at.elapsed().as_millis();
                    let x: Vec<f32> = stem.data.iter().map(|v| *v as f32 * STEM_SCALE).collect();
                    let peak = x.iter().fold(0.0f32, |m, v| m.max(v.abs()));
                    let mut loud = x.iter().step_by(2).copied().collect::<Vec<_>>();
                    // Rough K weighting.
                    highpass(&mut loud, 60.0, 0.7, sr);
                    let mut hi = loud.clone();
                    highpass(&mut hi, 1500.0, 0.7, sr);
                    let e: f32 = loud
                        .iter()
                        .zip(&hi)
                        .map(|(a, b)| (a + 0.58 * b).powi(2))
                        .sum::<f32>()
                        / loud.len().max(1) as f32;
                    println!(
                        "  {:11} peak {:6.1} dB  loud {:6.1} dB  {ms} ms",
                        l.name(),
                        20.0 * peak.max(1e-6).log10(),
                        10.0 * e.max(1e-12).log10()
                    );
                }
            }
        }
    }
}
