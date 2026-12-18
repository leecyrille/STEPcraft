//! Error type for the renderer.

/// Everything that can go wrong in `stepcraft-render`.
#[derive(Debug, thiserror::Error)]
pub enum RenderError {
    /// No GPU adapter matched the requested backends (headless CI, no drivers).
    #[error("no suitable GPU adapter found: {0}")]
    NoAdapter(String),
    /// Window surface creation or configuration failed.
    #[error("surface error: {0}")]
    Surface(String),
    /// Device request failed.
    #[error("device error: {0}")]
    Device(String),
    /// A font could not be parsed.
    #[error("font error: {0}")]
    Font(String),
    /// An image could not be decoded or encoded.
    #[error("image error: {0}")]
    Image(String),
    /// File I/O.
    #[error(transparent)]
    Io(#[from] std::io::Error),
}

/// Result alias for this crate.
pub type Result<T, E = RenderError> = std::result::Result<T, E>;
