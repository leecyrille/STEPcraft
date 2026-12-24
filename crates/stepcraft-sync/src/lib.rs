//! stepcraft-sync: finds songs whose steps are early or late against the
//! music, and corrects them. See docs/SPEC.md, "Song timing check".
//!
//! [`onset`] turns the audio into "a sound starts here" at 1 ms steps,
//! [`measure`] lines the chart's beats up with it, [`check`](mod@check)
//! decides what is wrong and how to fix it, [`job`] does that for a whole
//! library and [`store`] keeps the results. [`hits`] compares with how
//! players hit the song.

pub mod check;
pub mod hits;
pub mod job;
pub mod measure;
pub mod onset;
pub mod store;

pub use check::{Check, Fix, Verdict};
pub use hits::Hits;
pub use job::{Checker, Item, Status};
pub use store::{Counts, Entry, SongTiming};
