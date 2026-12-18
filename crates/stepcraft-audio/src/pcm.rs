//! A lock-free tap of the mixed output, for the music visualizer.
//!
//! The audio callback copies each block (interleaved stereo, before the
//! master volume) into a ring of `f32` bits in atomics; readers on other
//! threads pull whatever arrived since their cursor. A reader that falls
//! more than the ring behind just gets the newest ring's worth.

use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};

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
