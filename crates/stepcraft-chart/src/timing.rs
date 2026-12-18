//! Beat <-> time conversion honoring BPM changes, stops, delays, warps and the
//! song offset.
//!
//! Semantics follow StepMania 5's `TimingData` (MIT):
//! - `#OFFSET` is the negated time of beat 0: beat 0 sounds at `-offset` s.
//! - A stop at beat `b` freezes the song *after* a note at `b` is hit.
//! - A delay at beat `b` freezes the song *before* a note at `b` is hit.
//! - A warp at `b` of length `L` skips beats `[b, b + L)` instantly; notes
//!   there are not judgable.
//! - At one beat, events apply in the order BPM change, delay, stop, warp.
//! - Negative BPMs and negative stops (old `.sm` gimmicks) are converted to
//!   warps the way StepMania does.
//!
//! All conversions are `O(log n)` binary searches over segments precomputed
//! by [`TimingData::new`].

use serde::{Deserialize, Serialize};

use crate::{beat_to_row, row_to_beat};

/// A `beat=value` pair from a timing tag.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct BeatValue {
    pub beat: f64,
    pub value: f64,
}

impl BeatValue {
    pub fn new(beat: f64, value: f64) -> Self {
        Self { beat, value }
    }
}

/// Raw timing tags as written in a simfile.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct TimingSegments {
    /// `#OFFSET` in seconds.
    pub offset: f64,
    /// `#BPMS`: beat = BPM.
    pub bpms: Vec<BeatValue>,
    /// `#STOPS` (or `#FREEZES`): beat = seconds.
    pub stops: Vec<BeatValue>,
    /// `#DELAYS`: beat = seconds.
    pub delays: Vec<BeatValue>,
    /// `#WARPS`: beat = length in beats.
    pub warps: Vec<BeatValue>,
    /// `#FAKES`: beat = length in beats. Notes inside are not judged.
    pub fakes: Vec<BeatValue>,
}

/// Where the song is at a given time.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SongPosition {
    /// Song time in seconds (offset already applied).
    pub time: f64,
    /// Beat at that time.
    pub beat: f64,
    /// Beats per second of the active BPM (even while frozen).
    pub bps: f64,
    /// True during a stop or delay.
    pub frozen: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PieceKind {
    /// Beats advance linearly at `bps`.
    Normal,
    /// Frozen at `beat` (note at `beat` already hit).
    Stop,
    /// Frozen at `beat` (note at `beat` not yet hit).
    Delay,
    /// Start of a warp: every beat up to the next piece maps to `time`.
    Warp,
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Piece {
    beat: f64,
    time: f64,
    bps: f64,
    kind: PieceKind,
}

/// Precomputed timing for a song or chart. Cheap to query every frame.
///
/// Serializes as its [`TimingSegments`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(from = "TimingSegments", into = "TimingSegments")]
pub struct TimingData {
    segments: TimingSegments,
    pieces: Vec<Piece>,
    /// Normalized positive BPMs, sorted by beat.
    bpms: Vec<BeatValue>,
    /// Sorted, merged `[start, end)` beat ranges that are not judgable.
    unjudgable: Vec<(f64, f64)>,
    initial_bps: f64,
}

/// BPM used when a simfile has no usable `#BPMS`.
const FALLBACK_BPM: f64 = 120.0;

fn snap(beat: f64) -> f64 {
    row_to_beat(beat_to_row(beat))
}

impl Default for TimingData {
    fn default() -> Self {
        Self::constant(FALLBACK_BPM, 0.0)
    }
}

impl From<TimingSegments> for TimingData {
    fn from(s: TimingSegments) -> Self {
        Self::new(s)
    }
}

impl From<TimingData> for TimingSegments {
    fn from(t: TimingData) -> Self {
        t.segments
    }
}

#[derive(Debug, Clone, Copy, PartialEq, PartialOrd)]
enum EventKind {
    // Declaration order is the processing order at one beat.
    Bpm(f64),
    Delay(f64),
    Stop(f64),
    Warp(f64),
}

impl EventKind {
    fn order(self) -> u8 {
        match self {
            EventKind::Bpm(_) => 0,
            EventKind::Delay(_) => 1,
            EventKind::Stop(_) => 2,
            EventKind::Warp(_) => 3,
        }
    }
}

impl TimingData {
    /// A single BPM with no stops.
    pub fn constant(bpm: f64, offset: f64) -> Self {
        Self::new(TimingSegments {
            offset,
            bpms: vec![BeatValue::new(0.0, bpm)],
            ..Default::default()
        })
    }

    /// Builds the lookup tables. Invalid entries (NaN, zero BPM) are dropped.
    pub fn new(segments: TimingSegments) -> Self {
        let clean = |v: &[BeatValue]| -> Vec<BeatValue> {
            let mut out: Vec<BeatValue> = v
                .iter()
                .filter(|b| b.beat.is_finite() && b.value.is_finite())
                .map(|b| BeatValue::new(snap(b.beat), b.value))
                .collect();
            out.sort_by(|a, b| a.beat.total_cmp(&b.beat));
            out
        };

        // BPMs: drop zeros, keep the last of duplicates at one beat.
        let mut raw_bpms = clean(&segments.bpms);
        raw_bpms.retain(|b| b.value != 0.0);
        raw_bpms.dedup_by(|later, earlier| {
            if later.beat == earlier.beat {
                *earlier = *later;
                true
            } else {
                false
            }
        });
        if raw_bpms.is_empty() {
            raw_bpms.push(BeatValue::new(0.0, FALLBACK_BPM));
        }

        let mut warps = clean(&segments.warps);
        warps.retain(|w| w.value > 0.0);
        let mut stops = clean(&segments.stops);
        let delays: Vec<BeatValue> = clean(&segments.delays)
            .into_iter()
            .filter(|d| d.value > 0.0)
            .collect();

        // Negative BPM from b1 to b2 → warp over [b1, b2) plus the beats after b2
        // that would pay back the negative time at the next BPM (as SM5 does).
        let mut bpms = Vec::with_capacity(raw_bpms.len());
        for (i, b) in raw_bpms.iter().enumerate() {
            if b.value < 0.0 {
                let next = raw_bpms[i + 1..].iter().find(|n| n.value > 0.0);
                if let Some(n) = next {
                    let span = n.beat - b.beat;
                    let neg_seconds = span * 60.0 / -b.value;
                    let extra = neg_seconds * n.value / 60.0;
                    warps.push(BeatValue::new(b.beat, span + extra));
                }
                bpms.push(BeatValue::new(b.beat, next.map_or(-b.value, |n| n.value)));
            } else {
                bpms.push(*b);
            }
        }
        let bpm_at = |beat: f64| -> f64 {
            let i = bpms.partition_point(|b| b.beat <= beat);
            bpms[i.saturating_sub(1)].value
        };
        // Negative stop → warp of the beats that pass in that many seconds.
        for s in stops.iter().filter(|s| s.value < 0.0) {
            warps.push(BeatValue::new(s.beat, -s.value * bpm_at(s.beat) / 60.0));
        }
        stops.retain(|s| s.value > 0.0);
        warps.sort_by(|a, b| a.beat.total_cmp(&b.beat));

        let initial_bps = bpms[0].value / 60.0;

        let mut events: Vec<(f64, EventKind)> = Vec::new();
        events.extend(
            bpms.iter()
                .map(|b| (b.beat.max(0.0), EventKind::Bpm(b.value))),
        );
        events.extend(delays.iter().map(|b| (b.beat, EventKind::Delay(b.value))));
        events.extend(stops.iter().map(|b| (b.beat, EventKind::Stop(b.value))));
        events.extend(warps.iter().map(|b| (b.beat, EventKind::Warp(b.value))));
        events.retain(|(beat, _)| *beat >= 0.0);
        events.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.order().cmp(&b.1.order())));

        let mut b = Builder {
            pieces: Vec::new(),
            beat: 0.0,
            time: -segments.offset,
            bps: initial_bps,
            warp_end: f64::NEG_INFINITY,
        };
        b.push(PieceKind::Normal);
        for (beat, ev) in events {
            b.advance(beat);
            let in_warp = b.beat < b.warp_end;
            match ev {
                EventKind::Bpm(bpm) => {
                    b.bps = bpm / 60.0;
                    if !in_warp {
                        b.push(PieceKind::Normal);
                    }
                }
                EventKind::Delay(secs) | EventKind::Stop(secs) => {
                    if !in_warp {
                        let kind = if matches!(ev, EventKind::Delay(_)) {
                            PieceKind::Delay
                        } else {
                            PieceKind::Stop
                        };
                        b.push(kind);
                        b.time += secs;
                        b.push(PieceKind::Normal);
                    }
                }
                EventKind::Warp(len) => {
                    if !in_warp {
                        b.push(PieceKind::Warp);
                    }
                    b.warp_end = b.warp_end.max(beat + len);
                }
            }
        }
        if b.beat < b.warp_end {
            let end = b.warp_end;
            b.advance(end);
        }

        // Unjudgable ranges: warps (as finally applied) and fakes.
        let mut unjudgable: Vec<(f64, f64)> = Vec::new();
        for w in b.pieces.windows(2) {
            if w[0].kind == PieceKind::Warp {
                unjudgable.push((w[0].beat, w[1].beat));
            }
        }
        for f in clean(&segments.fakes).iter().filter(|f| f.value > 0.0) {
            unjudgable.push((f.beat, f.beat + f.value));
        }
        unjudgable.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut merged: Vec<(f64, f64)> = Vec::new();
        for r in unjudgable {
            match merged.last_mut() {
                Some(last) if r.0 <= last.1 => last.1 = last.1.max(r.1),
                _ => merged.push(r),
            }
        }

        Self {
            segments,
            pieces: b.pieces,
            bpms,
            unjudgable: merged,
            initial_bps,
        }
    }

    /// The raw tags this was built from.
    pub fn segments(&self) -> &TimingSegments {
        &self.segments
    }

    /// `#OFFSET` in seconds.
    pub fn offset(&self) -> f64 {
        self.segments.offset
    }

    /// Song time (seconds) at which a note on `beat` should be hit.
    pub fn time_at_beat(&self, beat: f64) -> f64 {
        let p = &self.pieces;
        if beat < p[0].beat {
            return p[0].time + (beat - p[0].beat) / self.initial_bps;
        }
        let idx = p.partition_point(|x| x.beat <= beat) - 1;
        let piece = p[idx];
        if piece.beat == beat {
            // Several pieces may start on this beat: delays come first and
            // a note is hit after them, before any stop.
            let mut j = idx;
            while j > 0 && p[j - 1].beat == beat {
                j -= 1;
            }
            while p[j].kind == PieceKind::Delay && j < idx {
                j += 1;
            }
            return p[j].time;
        }
        match piece.kind {
            PieceKind::Normal => {
                let t = piece.time + (beat - piece.beat) / piece.bps;
                match p.get(idx + 1) {
                    Some(next) => t.min(next.time),
                    None => t,
                }
            }
            _ => piece.time,
        }
    }

    /// Song time at which note row `row` should be hit.
    pub fn time_at_row(&self, row: i32) -> f64 {
        self.time_at_beat(row_to_beat(row))
    }

    /// Beat at song time `time`.
    pub fn beat_at_time(&self, time: f64) -> f64 {
        self.position_at(time).beat
    }

    /// Full position (beat, BPS, frozen flag) at song time `time`.
    pub fn position_at(&self, time: f64) -> SongPosition {
        let p = &self.pieces;
        if time < p[0].time {
            return SongPosition {
                time,
                beat: p[0].beat + (time - p[0].time) * self.initial_bps,
                bps: self.initial_bps,
                frozen: false,
            };
        }
        let idx = p.partition_point(|x| x.time <= time) - 1;
        let piece = p[idx];
        match piece.kind {
            PieceKind::Normal => SongPosition {
                time,
                beat: piece.beat + (time - piece.time) * piece.bps,
                bps: piece.bps,
                frozen: false,
            },
            _ => SongPosition {
                time,
                beat: piece.beat,
                bps: self.bpm_at_beat(piece.beat) / 60.0,
                frozen: matches!(piece.kind, PieceKind::Stop | PieceKind::Delay),
            },
        }
    }

    /// The BPM in effect at `beat` (negative BPMs already normalized).
    pub fn bpm_at_beat(&self, beat: f64) -> f64 {
        let i = self.bpms.partition_point(|b| b.beat <= beat);
        self.bpms[i.saturating_sub(1)].value
    }

    /// Lowest and highest BPM in the timing.
    pub fn bpm_range(&self) -> (f64, f64) {
        self.bpms
            .iter()
            .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), b| {
                (lo.min(b.value), hi.max(b.value))
            })
    }

    /// False for beats inside a warp or a fake segment.
    pub fn is_judgable(&self, beat: f64) -> bool {
        let i = self.unjudgable.partition_point(|r| r.0 <= beat);
        i == 0 || beat >= self.unjudgable[i - 1].1
    }

    /// [`TimingData::is_judgable`] for a note row.
    pub fn is_judgable_row(&self, row: i32) -> bool {
        self.is_judgable(row_to_beat(row))
    }
}

struct Builder {
    pieces: Vec<Piece>,
    beat: f64,
    time: f64,
    bps: f64,
    warp_end: f64,
}

impl Builder {
    fn push(&mut self, kind: PieceKind) {
        let piece = Piece {
            beat: self.beat,
            time: self.time,
            bps: if kind == PieceKind::Normal {
                self.bps
            } else {
                0.0
            },
            kind,
        };
        if let Some(last) = self.pieces.last_mut() {
            if last.kind == PieceKind::Normal
                && kind == PieceKind::Normal
                && last.beat == piece.beat
                && last.time == piece.time
            {
                *last = piece;
                return;
            }
        }
        self.pieces.push(piece);
    }

    /// Moves to `target`, skipping warped beats.
    fn advance(&mut self, target: f64) {
        if target <= self.beat {
            return;
        }
        if self.beat < self.warp_end {
            if target < self.warp_end {
                self.beat = target;
                return;
            }
            self.beat = self.warp_end;
            self.push(PieceKind::Normal);
        }
        self.time += (target - self.beat) / self.bps;
        self.beat = target;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bv(pairs: &[(f64, f64)]) -> Vec<BeatValue> {
        pairs.iter().map(|&(b, v)| BeatValue::new(b, v)).collect()
    }

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-9
    }

    #[test]
    fn constant_bpm_and_offset() {
        let t = TimingData::constant(120.0, -0.5);
        assert!(close(t.time_at_beat(0.0), 0.5));
        assert!(close(t.time_at_beat(4.0), 2.5));
        assert!(close(t.beat_at_time(2.5), 4.0));
        assert!(close(t.time_at_beat(-2.0), -0.5));
        assert!(close(t.beat_at_time(0.0), -1.0));
    }

    #[test]
    fn bpm_change_and_stop() {
        // 120 BPM, then 240 from beat 4; a 1 s stop at beat 2.
        let t = TimingData::new(TimingSegments {
            offset: 0.0,
            bpms: bv(&[(0.0, 120.0), (4.0, 240.0)]),
            stops: bv(&[(2.0, 1.0)]),
            ..Default::default()
        });
        assert!(close(t.time_at_beat(1.0), 0.5));
        // Note on the stop is hit before the stop.
        assert!(close(t.time_at_beat(2.0), 1.0));
        assert!(close(t.time_at_beat(3.0), 2.5));
        assert!(close(t.time_at_beat(4.0), 3.0));
        assert!(close(t.time_at_beat(8.0), 4.0));
        let p = t.position_at(1.5);
        assert!(p.frozen && close(p.beat, 2.0));
        assert!(close(t.beat_at_time(2.5), 3.0));
        assert!(close(t.beat_at_time(3.5), 6.0));
        assert_eq!(t.bpm_range(), (120.0, 240.0));
        assert_eq!(t.bpm_at_beat(5.0), 240.0);
    }

    #[test]
    fn delay_is_before_the_note() {
        let t = TimingData::new(TimingSegments {
            bpms: bv(&[(0.0, 60.0)]),
            delays: bv(&[(2.0, 0.5)]),
            stops: bv(&[(4.0, 0.25)]),
            ..Default::default()
        });
        assert!(close(t.time_at_beat(2.0), 2.5));
        assert!(close(t.time_at_beat(3.0), 3.5));
        assert!(close(t.time_at_beat(4.0), 4.5));
        assert!(close(t.time_at_beat(5.0), 5.75));
        assert!(t.position_at(2.2).frozen);
        assert!(close(t.beat_at_time(2.2), 2.0));
    }

    #[test]
    fn delay_and_stop_on_same_beat() {
        let t = TimingData::new(TimingSegments {
            bpms: bv(&[(0.0, 60.0)]),
            delays: bv(&[(1.0, 1.0)]),
            stops: bv(&[(1.0, 2.0)]),
            ..Default::default()
        });
        assert!(close(t.time_at_beat(1.0), 2.0));
        assert!(close(t.time_at_beat(2.0), 5.0));
    }

    #[test]
    fn warps_skip_beats() {
        let t = TimingData::new(TimingSegments {
            bpms: bv(&[(0.0, 60.0)]),
            warps: bv(&[(4.0, 2.0)]),
            ..Default::default()
        });
        assert!(close(t.time_at_beat(4.0), 4.0));
        assert!(close(t.time_at_beat(5.0), 4.0));
        assert!(close(t.time_at_beat(6.0), 4.0));
        assert!(close(t.time_at_beat(7.0), 5.0));
        assert!(close(t.beat_at_time(4.0), 6.0));
        assert!(close(t.beat_at_time(4.5), 6.5));
        assert!(t.is_judgable(3.99));
        assert!(!t.is_judgable(4.0));
        assert!(!t.is_judgable(5.5));
        assert!(t.is_judgable(6.0));
    }

    #[test]
    fn negative_stop_becomes_warp() {
        let t = TimingData::new(TimingSegments {
            bpms: bv(&[(0.0, 120.0)]),
            stops: bv(&[(4.0, -0.5)]),
            ..Default::default()
        });
        // -0.5 s at 2 beats/s → warp of 1 beat.
        assert!(close(t.time_at_beat(4.0), 2.0));
        assert!(close(t.time_at_beat(5.0), 2.0));
        assert!(close(t.time_at_beat(6.0), 2.5));
        assert!(!t.is_judgable(4.5));
    }

    #[test]
    fn negative_bpm_becomes_warp() {
        // 60 BPM; -60 BPM over beats 4..6 (−2 s), back to 60 at 6:
        // beats 4..8 are skipped.
        let t = TimingData::new(TimingSegments {
            bpms: bv(&[(0.0, 60.0), (4.0, -60.0), (6.0, 60.0)]),
            ..Default::default()
        });
        assert!(close(t.time_at_beat(4.0), 4.0));
        assert!(close(t.time_at_beat(8.0), 4.0));
        assert!(close(t.time_at_beat(9.0), 5.0));
        assert!(close(t.beat_at_time(5.0), 9.0));
    }

    #[test]
    fn fakes_are_unjudgable() {
        let t = TimingData::new(TimingSegments {
            bpms: bv(&[(0.0, 120.0)]),
            fakes: bv(&[(8.0, 1.0)]),
            ..Default::default()
        });
        assert!(!t.is_judgable(8.5));
        assert!(t.is_judgable(9.0));
        assert!(close(t.time_at_beat(8.5), 4.25));
    }

    #[test]
    fn monotonic_round_trip() {
        let t = TimingData::new(TimingSegments {
            offset: 0.1,
            bpms: bv(&[(0.0, 150.0), (16.0, 75.0), (32.0, 300.0)]),
            stops: bv(&[(10.0, 0.3), (40.0, 0.1)]),
            delays: bv(&[(20.0, 0.2)]),
            ..Default::default()
        });
        let mut prev = f64::NEG_INFINITY;
        for i in 0..2000 {
            let beat = i as f64 * 0.03;
            let time = t.time_at_beat(beat);
            assert!(time >= prev);
            prev = time;
            let back = t.beat_at_time(time);
            // Back-conversion lands on the beat (or the frozen beat of a stop).
            assert!(
                close(back, beat) || t.position_at(time).frozen,
                "{beat} {back}"
            );
        }
    }

    #[test]
    fn serde_round_trip_through_segments() {
        let t = TimingData::new(TimingSegments {
            offset: 0.2,
            bpms: bv(&[(0.0, 100.0)]),
            stops: bv(&[(1.0, 0.5)]),
            ..Default::default()
        });
        let json = serde_json::to_string(&t).unwrap();
        let back: TimingData = serde_json::from_str(&json).unwrap();
        assert_eq!(t, back);
    }
}
