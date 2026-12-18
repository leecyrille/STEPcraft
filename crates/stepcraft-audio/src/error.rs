//! Error type for the audio crate.

use std::path::PathBuf;

/// Everything that can go wrong in `stepcraft-audio`.
#[derive(Debug, thiserror::Error)]
pub enum AudioError {
    /// The file could not be opened or read.
    #[error("cannot read {path}: {source}")]
    Io {
        /// File that failed.
        path: PathBuf,
        /// Underlying I/O error.
        source: std::io::Error,
    },
    /// The file was readable but could not be decoded.
    #[error("cannot decode {path}: {message}")]
    Decode {
        /// File that failed.
        path: PathBuf,
        /// What the decoder said.
        message: String,
    },
    /// No output device was found (or the named one does not exist).
    #[error("audio device not found: {0}")]
    DeviceNotFound(String),
    /// The audio host or device reported an error.
    #[error("audio device error: {0}")]
    Device(String),
    /// The background loader thread went away without an answer.
    #[error("audio loader thread died")]
    LoaderGone,
}

/// Result alias for this crate.
pub type Result<T, E = AudioError> = std::result::Result<T, E>;
