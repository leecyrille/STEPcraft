//! stepcraft-music: the training mode's soundtrack.
//!
//! The music is note data ([`Track`]) played by synths written for it, so
//! there are no audio files to ship and every tempo is played, not stretched.
//! A [`Session`] strings sections together while you play; each is rendered in
//! [`Layer`]s that are mixed live, so the music can fill out or strip back on
//! any beat. [`Segment::hints`] gives the notes as moments to step on.
//! See docs/SPEC.md, "Training music".

mod dsp;
mod instruments;
mod live;
mod render;
mod score;
mod tracks;

pub use live::{Segment, Session, Stream};
pub use score::{Drum, Hit, Layer, Note, Role, Score, SectionKind, StepHint, LAYERS};
pub use tracks::Track;
