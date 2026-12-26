//! stepcraft-chart: StepMania `.sm` / `.ssc` parsing, timing data and notes.
//! See docs/SPEC.md.
//!
//! Parsing works on `&str` without touching the file system
//! ([`parse_simfile`], [`parse_sm`], [`parse_ssc`]); [`scan`] walks song library
//! folders on disk.
//!
//! Behavior follows StepMania 5 (MIT licensed): the MSD tokenizer, the 48
//! rows-per-beat note grid, difficulty name aliases, and timing semantics for
//! stops, delays and warps.

mod error;
mod hash;
pub mod msd;
mod notes;
pub mod rating;
pub mod scan;
mod song;
mod timing;

pub use error::ChartError;
pub use hash::{steps_text, ChartHashes, HashedChart};
pub use notes::{parse_note_data, Note, NoteKind};
pub use scan::{
    find_simfile, hash_song_file, load_song_file, scan_library, song_file_texts, ScanReport,
    ScannedSong,
};
pub use song::{
    chart_hashes, chart_texts, parse_bg_changes, parse_simfile, parse_sm, parse_ssc, BgChange,
    Chart, Difficulty, DisplayBpm, PresetCue, SimfileFormat, Song, StepsType,
};
pub use timing::{BeatValue, SongPosition, TimingData, TimingSegments};

/// Note rows per beat (StepMania's `ROWS_PER_BEAT`).
pub const ROWS_PER_BEAT: i32 = 48;

/// Note rows per 4/4 measure.
pub const ROWS_PER_MEASURE: i32 = ROWS_PER_BEAT * 4;

/// Converts a note row to a beat.
#[inline]
pub fn row_to_beat(row: i32) -> f64 {
    f64::from(row) / f64::from(ROWS_PER_BEAT)
}

/// Converts a beat to the nearest note row (a tie goes to the even one, as in
/// StepMania).
#[inline]
pub fn beat_to_row(beat: f64) -> i32 {
    (beat * f64::from(ROWS_PER_BEAT)).round_ties_even() as i32
}
