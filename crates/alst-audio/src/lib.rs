//! Audio for Alstroemeria (SPEC §18.3, §18.5): decoding to mono PCM, pitch contours and their comparison.
//! Pure Rust, no Tauri.

pub mod compare;
pub mod contour;
pub mod decode;

pub use compare::{Comparison, compare};
pub use contour::{Contour, contour, CONTOUR_RATE};
pub use decode::{MAX_PCM_MS, decode_mono, duration_ms};

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("can't open the audio file: {0}")]
    Open(String),
    #[error("can't analyse this audio format (Opus); convert it to MP3 or M4A")]
    Opus,
    #[error("can't analyse this audio format: {0}")]
    Unsupported(String),
    #[error("a request may cover at most 15 minutes of audio")]
    TooLong,
    #[error("decoding failed: {0}")]
    Decode(String),
    #[error("{0}")]
    Invalid(String),
}

pub type Result<T> = std::result::Result<T, Error>;
