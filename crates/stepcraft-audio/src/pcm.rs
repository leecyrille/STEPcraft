//! A lock-free tap of the mixed output, for the music visualizer.
//!
//! The audio callback copies each block (interleaved stereo, before the
//! master volume) into a ring of `f32` bits in atomics; readers on other
//! threads pull whatever arrived since their cursor. A reader that falls
//! more than the ring behind just gets the newest ring's worth.

use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::Arc;

/// Ring size in samples (interleaved stereo): about 170 ms at 48 kHz.
pub const PCM_RING: usize = 16_384;

pub(crate) struct PcmRing {
    buf: Box<[AtomicU32]>,
    /// Samples written so far (monotonic).
    written: AtomicU64,
}

impl PcmRing {
    pub fn new() -> Self {
        Self {
            buf: (0..PCM_RING).map(|_| AtomicU32::new(0)).collect(),
            written: AtomicU64::new(0),
        }
    }

    /// Append interleaved samples (audio thread).
    pub fn push(&self, samples: &[f32]) {
        let start = self.written.load(Ordering::Relaxed);
        let skip = samples.len().saturating_sub(PCM_RING);
        for (i, s) in samples.iter().enumerate().skip(skip) {
            let pos = (start + i as u64) as usize % PCM_RING;
            self.buf[pos].store(s.to_bits(), Ordering::Relaxed);
        }
        self.written
            .store(start + samples.len() as u64, Ordering::Release);
    }

    /// Append the samples written since `cursor` to `out` and move the
    /// cursor to the end. Returns how many were appended.
    pub fn read(&self, cursor: &mut u64, out: &mut Vec<f32>) -> usize {
        let end = self.written.load(Ordering::Acquire);
        if *cursor > end {
            *cursor = end; // the engine restarted
        }
        let start = (*cursor).max(end.saturating_sub(PCM_RING as u64));
        for i in start..end {
            out.push(f32::from_bits(
                self.buf[i as usize % PCM_RING].load(Ordering::Relaxed),
            ));
        }
        *cursor = end;
        (end - start) as usize
    }
}

/// Reads one or more PCM rings from any thread: the game's mixed output
/// ([`crate::AudioEngine::pcm_tap`]) or captured devices
/// ([`crate::capture::Capture::tap`]). Several rings are summed.
#[derive(Clone)]
pub struct PcmTap {
    rings: Vec<Arc<PcmRing>>,
    cursors: Vec<u64>,
    scratch: Vec<f32>,
}

impl PcmTap {
    pub(crate) fn from_rings(rings: Vec<Arc<PcmRing>>) -> Self {
        // Start at the newest sample: what played before isn't wanted.
        let cursors = rings
            .iter()
            .map(|r| r.written.load(Ordering::Acquire))
            .collect();
        PcmTap {
            rings,
            cursors,
            scratch: Vec::new(),
        }
    }

    /// A tap that never has samples.
    pub fn silent() -> Self {
        PcmTap::from_rings(Vec::new())
    }

    /// Appends the samples (interleaved stereo) written since the last
    /// read to `out`; returns how many. With several rings each one's new
    /// samples are added up from the same start (devices run on their own
    /// clocks, so this lines them up within one read, which is all a
    /// visualizer needs).
    pub fn read(&mut self, out: &mut Vec<f32>) -> usize {
        if let [ring] = self.rings.as_slice() {
            return ring.read(&mut self.cursors[0], out);
        }
        let base = out.len();
        let mut longest = 0;
        for (ring, cursor) in self.rings.iter().zip(&mut self.cursors) {
            self.scratch.clear();
            let n = ring.read(cursor, &mut self.scratch) & !1;
            if base + n > out.len() {
                out.resize(base + n, 0.0);
            }
            for (o, s) in out[base..base + n].iter_mut().zip(&self.scratch) {
                *o += *s;
            }
            longest = longest.max(n);
        }
        longest
    }

    /// Both read the same rings (the same engine or capture).
    pub fn same_engine(&self, other: &PcmTap) -> bool {
        self.rings.len() == other.rings.len()
            && self
                .rings
                .iter()
                .zip(&other.rings)
                .all(|(a, b)| Arc::ptr_eq(a, b))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_what_was_written_since_the_cursor() {
        let ring = PcmRing::new();
        let mut cur = 0;
        let mut out = Vec::new();
        assert_eq!(ring.read(&mut cur, &mut out), 0);
        ring.push(&[0.1, 0.2, 0.3, 0.4]);
        assert_eq!(ring.read(&mut cur, &mut out), 4);
        assert_eq!(out, vec![0.1, 0.2, 0.3, 0.4]);
        out.clear();
        ring.push(&[0.5, 0.6]);
        ring.read(&mut cur, &mut out);
        assert_eq!(out, vec![0.5, 0.6]);
    }

    #[test]
    fn a_slow_reader_gets_the_newest_ring() {
        let ring = PcmRing::new();
        let block: Vec<f32> = (0..1000).map(|i| i as f32).collect();
        for _ in 0..40 {
            ring.push(&block);
        }
        let mut cur = 0;
        let mut out = Vec::new();
        assert_eq!(ring.read(&mut cur, &mut out), PCM_RING);
        assert_eq!(*out.last().unwrap(), 999.0);
        assert_eq!(cur, 40_000);
        // Oversized block: only its tail fits.
        let big: Vec<f32> = (0..PCM_RING + 10).map(|i| i as f32).collect();
        ring.push(&big);
        out.clear();
        ring.read(&mut cur, &mut out);
        assert_eq!(out.len(), PCM_RING);
        assert_eq!(out[0], 10.0);
    }
}

#[cfg(test)]
mod tap_tests {
    use super::*;

    #[test]
    fn tap_sums_several_rings() {
        let a = Arc::new(PcmRing::new());
        let b = Arc::new(PcmRing::new());
        let mut tap = PcmTap::from_rings(vec![a.clone(), b.clone()]);
        a.push(&[0.25, 0.25, 0.5, 0.5]);
        b.push(&[0.25, -0.25]);
        let mut out = vec![9.0];
        assert_eq!(tap.read(&mut out), 4);
        assert_eq!(out, vec![9.0, 0.5, 0.0, 0.5, 0.5]);
        assert_eq!(tap.read(&mut out), 0);
        assert!(tap.same_engine(&tap.clone()));
        assert!(!tap.same_engine(&PcmTap::silent()));
    }
}
