//! A phase vocoder: a song's sound faster or slower with its pitch kept.
//!
//! Each output frame is the input's spectrum at that place, its phases
//! turned so the sound carries on from the output frame before. The loudest
//! spots go first and hand their turn on to the quieter ones around them
//! (after Prusa and Holighaus, "Phase Vocoder Done Right", 2017), which keeps
//! notes whole instead of the hollow sound of a plain vocoder.
//!
//! Both channels go through one complex transform (left as the real part,
//! right as the imaginary part) and always turn together, so the stereo
//! picture stays put.

use std::cmp::Ordering;
use std::collections::BinaryHeap;
use std::ops::Range;
use std::sync::Arc;

use rustfft::{num_complex::Complex32, Fft, FftPlanner};

use super::TimeMap;

const ZERO: Complex32 = Complex32::new(0.0, 0.0);
const ONE: Complex32 = Complex32::new(1.0, 0.0);

/// Frames overlap by all but one part in this many (75%).
const OVERLAP: usize = 4;
/// Frame length for the lows: long enough to tell bass notes apart.
const LOW_SECONDS: f64 = 0.093;
/// Frame length for the highs: short enough for crisp drum hits.
const HIGH_SECONDS: f64 = 0.046;
/// Where the lows end and the highs begin.
const CROSSOVER_HZ: f64 = 2000.0;
/// The two bands fade into each other over this many octaves.
const CROSSOVER_OCTAVES: f64 = 1.0 / 3.0;
/// The highs are done in up to this many pieces at once, none shorter than
/// this many seconds.
const MAX_PIECES: usize = 4;
const PIECE_SECONDS: f64 = 10.0;
/// Quieter than this next to the frame's loudest spot (in energy), a spot's
/// phase doesn't matter.
const FAINT: f32 = 1e-9;
/// A spot this many times louder (in energy) than a moment before is a new
/// sound: it starts as recorded instead of carrying on from the last one.
const NEW_SOUND: f32 = 15.0;

/// Which part of the sound to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Band {
    Low,
    High,
}

impl Band {
    fn seconds(self) -> f64 {
        match self {
            Band::Low => LOW_SECONDS,
            Band::High => HIGH_SECONDS,
        }
    }

    /// How much of `hz` is in this band; the two add up to 1.
    fn gain(self, hz: f64) -> f32 {
        let x = ((hz / CROSSOVER_HZ).log2() / CROSSOVER_OCTAVES + 0.5).clamp(0.0, 1.0);
        let high = (x * x * (3.0 - 2.0 * x)) as f32;
        match self {
            Band::Low => 1.0 - high,
            Band::High => high,
        }
    }
}

/// A windowed transform of stereo sound, there and back.
struct Frames {
    size: usize,
    window: Vec<f32>,
    there: Arc<dyn Fft<f32>>,
    back: Arc<dyn Fft<f32>>,
    scratch: Vec<Complex32>,
    buf: Vec<Complex32>,
}

impl Frames {
    fn new(size: usize) -> Self {
        let mut planner = FftPlanner::new();
        let (there, back) = (
            planner.plan_fft_forward(size),
            planner.plan_fft_inverse(size),
        );
        let scratch = there
            .get_inplace_scratch_len()
            .max(back.get_inplace_scratch_len());
        Frames {
            size,
            window: (0..size)
                .map(|i| {
                    let x = std::f64::consts::TAU * i as f64 / size as f64;
                    (0.5 - 0.5 * x.cos()) as f32
                })
                .collect(),
            there,
            back,
            scratch: vec![ZERO; scratch],
            buf: vec![ZERO; size],
        }
    }

    fn hop(&self) -> usize {
        self.size / OVERLAP
    }

    /// The spectrum of each channel around input frame `centre`: the bins
    /// from `first` on, times `gain`.
    fn read(
        &mut self,
        input: &[f32],
        centre: isize,
        gain: &[f32],
        first: usize,
        out: &mut [[Complex32; 2]],
    ) {
        let start = centre - (self.size / 2) as isize;
        for (i, w) in self.window.iter().enumerate() {
            let at = start + i as isize;
            let s = usize::try_from(at)
                .ok()
                .and_then(|a| input.get(a * 2..a * 2 + 2))
                .map_or(ZERO, |s| Complex32::new(s[0] * w, s[1] * w));
            self.buf[i] = s;
        }
        self.there
            .process_with_scratch(&mut self.buf, &mut self.scratch);
        for (i, (o, g)) in out.iter_mut().zip(gain).enumerate() {
            let k = first + i;
            let a = self.buf[k];
            let b = self.buf[(self.size - k) % self.size].conj();
            let l = (a + b) * (0.5 * g);
            let r = (a - b) * (0.5 * g);
            // r is i times the right channel's bin.
            *o = [l, Complex32::new(r.im, -r.re)];
        }
    }

    /// Adds the sound of a spectrum (from bin `first` on) around output frame `centre`.
    fn add(&mut self, spectrum: &[[Complex32; 2]], first: usize, centre: isize, out: &mut [f32]) {
        let n = self.size;
        self.buf.fill(ZERO);
        for (i, [l, r]) in spectrum.iter().enumerate() {
            let k = first + i;
            let ir = Complex32::new(-r.im, r.re);
            self.buf[k] = l + ir;
            if k > 0 && k < n / 2 {
                let (lc, rc) = (l.conj(), r.conj());
                self.buf[n - k] = lc + Complex32::new(-rc.im, rc.re);
            }
        }
        self.back
            .process_with_scratch(&mut self.buf, &mut self.scratch);
        // The squared windows of overlapping frames add up to 1.5.
        let gain = 1.0 / (n as f32 * 1.5);
        let start = centre - (n / 2) as isize;
        for (i, w) in self.window.iter().enumerate() {
            let Some(o) = usize::try_from(start + i as isize)
                .ok()
                .and_then(|a| out.get_mut(a * 2..a * 2 + 2))
            else {
                continue;
            };
            o[0] += self.buf[i].re * w * gain;
            o[1] += self.buf[i].im * w * gain;
        }
    }
}

fn energy(x: &[Complex32; 2]) -> f32 {
    x[0].norm_sqr() + x[1].norm_sqr()
}

/// A spot of the spectrum waiting to pass its phase on, loudest first.
struct Spot {
    energy: f32,
    bin: u32,
    /// From this frame (to its neighbours in pitch), or from the one before
    /// (to the same pitch now).
    now: bool,
}

impl PartialEq for Spot {
    fn eq(&self, o: &Self) -> bool {
        self.cmp(o) == Ordering::Equal
    }
}
impl Eq for Spot {}
impl PartialOrd for Spot {
    fn partial_cmp(&self, o: &Self) -> Option<Ordering> {
        Some(self.cmp(o))
    }
}
impl Ord for Spot {
    fn cmp(&self, o: &Self) -> Ordering {
        self.energy.total_cmp(&o.energy)
    }
}

/// The power of two nearest to `seconds`.
fn frame_size(sample_rate: f64, seconds: f64) -> usize {
    1 << (seconds * sample_rate).max(64.0).log2().round() as u32
}

/// One band of `input` at the times `map` gives, `out_frames` long. The
/// highs of a long song are done in a few pieces side by side, joined at
/// `attacks` (input frames), where nobody can hear a join.
pub(super) fn vocode(
    input: &[f32],
    sample_rate: f64,
    map: &TimeMap,
    attacks: &[usize],
    out_frames: usize,
    band: Band,
) -> Vec<f32> {
    let size = frame_size(sample_rate, band.seconds());
    let hop = size / OVERLAP;
    // The first frame ends just inside the song, the last starts there.
    let steps = out_frames.div_ceil(hop) + 3;
    let pieces = match band {
        Band::Low => 1,
        // Leaves half the processor to the game.
        Band::High => (std::thread::available_parallelism().map_or(1, |n| n.get()) / 2)
            .min(MAX_PIECES)
            .min((out_frames as f64 / sample_rate / PIECE_SECONDS) as usize)
            .max(1),
    };
    let mut ends: Vec<usize> = (1..pieces)
        .map(|i| {
            let want = steps * i / pieces;
            let step = |a: usize| (a as f64 / map.rate / hop as f64).round() as usize + 1;
            attacks
                .iter()
                .map(|a| step(*a))
                .min_by_key(|s| s.abs_diff(want))
                .filter(|s| s.abs_diff(want) < steps / pieces / 4)
                .unwrap_or(want)
        })
        .collect();
    ends.push(steps);
    let mut out = vec![0.0f32; out_frames * 2];
    std::thread::scope(|s| {
        let mut start = 0;
        let running: Vec<_> = ends
            .into_iter()
            .map(|end| {
                let range = start..end;
                start = end;
                let from = range.start;
                let piece = s.spawn(move || piece(input, sample_rate, map, size, range, band));
                (from, piece)
            })
            .collect();
        for (from, piece) in running {
            // Frames before the song's start are cut off.
            let skip = (size / 2 + hop).saturating_sub(from * hop);
            let at = (from * hop).saturating_sub(size / 2 + hop);
            let piece = piece.join().unwrap_or_default();
            for (o, v) in out.iter_mut().skip(at * 2).zip(piece.iter().skip(skip * 2)) {
                *o += v;
            }
        }
    });
    out
}

/// The sound of the output frames `steps` alone, from where the first one
/// starts. Step `k` is centred on output frame `(k - 1) * hop`.
fn piece(
    input: &[f32],
    sample_rate: f64,
    map: &TimeMap,
    size: usize,
    steps: Range<usize>,
    band: Band,
) -> Vec<f32> {
    let mut fr = Frames::new(size);
    let hop = fr.hop() as isize;
    let gain: Vec<f32> = (0..=size / 2)
        .map(|k| band.gain(k as f64 * sample_rate / size as f64))
        .collect();
    // The bins with anything of this band in them.
    let first = gain.iter().position(|g| *g > 0.0).unwrap_or(0);
    let last = gain.iter().rposition(|g| *g > 0.0).map_or(first, |k| k + 1);
    let gain = &gain[first..last];
    let mut out = vec![0.0f32; (steps.len() * fr.hop() + size) * 2];
    let mut turns = Turns::new(last - first);
    let mut seg = 0;
    for (i, k) in steps.enumerate() {
        let from = map.at(((k as isize - 1) * hop) as f64, &mut seg).round() as isize;
        fr.read(input, from, gain, first, &mut turns.now);
        if i > 0 {
            fr.read(input, from - hop, gain, first, &mut turns.before);
            turns.find();
        }
        turns.apply();
        fr.add(
            &turns.put,
            first,
            i as isize * hop + (size / 2) as isize,
            &mut out,
        );
    }
    out
}

/// How far each spot of the spectrum is turned, frame after frame.
struct Turns {
    /// The input's spectrum at this frame, and one output hop before it.
    now: Vec<[Complex32; 2]>,
    before: Vec<[Complex32; 2]>,
    /// The last output frame and its energy.
    put: Vec<[Complex32; 2]>,
    put_energy: Vec<f32>,
    turn: Vec<Complex32>,
    /// Energy now, 0 for spots that are done or too faint to matter.
    open: Vec<f32>,
    heap: BinaryHeap<Spot>,
}

impl Turns {
    fn new(n: usize) -> Self {
        Turns {
            now: vec![[ZERO; 2]; n],
            before: vec![[ZERO; 2]; n],
            put: vec![[ZERO; 2]; n],
            put_energy: vec![0.0; n],
            turn: vec![ONE; n],
            open: vec![0.0; n],
            heap: BinaryHeap::with_capacity(n * 2),
        }
    }

    /// Settles the turns for the frame in `now`.
    fn find(&mut self) {
        let loudest = self.now.iter().map(energy).fold(0.0f32, f32::max);
        let floor = (loudest * FAINT).max(1e-14);
        self.heap.clear();
        let mut left = 0;
        for k in 0..self.now.len() {
            let (e, was) = (energy(&self.now[k]), self.put_energy[k]);
            self.open[k] = 0.0;
            if e > floor {
                if e > NEW_SOUND * was.max(energy(&self.before[k])) {
                    self.turn[k] = ONE;
                    self.push(k, e, true);
                } else {
                    self.open[k] = e;
                    left += 1;
                }
            }
            if was > floor {
                self.push(k, was, false);
            }
        }
        while left > 0 {
            let Some(s) = self.heap.pop() else { break };
            let k = s.bin as usize;
            let (turn, to) = if s.now {
                (self.turn[k], [k.checked_sub(1), Some(k + 1)])
            } else {
                // The turn that makes the input just before this frame line
                // up with what was last put out.
                let (y, x) = (&self.put[k], &self.before[k]);
                let c = y[0] * x[0].conj() + y[1] * x[1].conj();
                let n = c.norm();
                (if n > 1e-20 { c / n } else { ONE }, [Some(k), None])
            };
            for k in to.into_iter().flatten() {
                let Some(e) = self.open.get(k).copied().filter(|e| *e > 0.0) else {
                    continue;
                };
                self.open[k] = 0.0;
                left -= 1;
                self.turn[k] = turn;
                self.push(k, e, true);
            }
        }
    }

    fn push(&mut self, k: usize, energy: f32, now: bool) {
        self.heap.push(Spot {
            energy,
            bin: k as u32,
            now,
        });
    }

    /// The output frame: `now`, turned.
    fn apply(&mut self) {
        for (k, x) in self.now.iter().enumerate() {
            let t = self.turn[k];
            self.put[k] = [x[0] * t, x[1] * t];
            self.put_energy[k] = energy(x);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_add_up_to_the_input() {
        // Untouched frames of both bands give the sound back, each channel
        // on its own side.
        let input: Vec<f32> = (0..8192)
            .flat_map(|i| {
                let t = i as f32 / 8000.0;
                [(t * 2500.0).sin() * 0.5, (t * 19000.0).sin() * 0.3]
            })
            .collect();
        let map = TimeMap::new(&[], input.len() / 2, 8000.0, 1.0);
        let mut out = vocode(&input, 8000.0, &map, &[], input.len() / 2, Band::Low);
        for (o, h) in out.iter_mut().zip(vocode(
            &input,
            8000.0,
            &map,
            &[],
            input.len() / 2,
            Band::High,
        )) {
            *o += h;
        }
        for (i, (a, b)) in input.iter().zip(&out).enumerate() {
            assert!((a - b).abs() < 1e-3, "{a} vs {b} at {i}");
        }
    }
}
