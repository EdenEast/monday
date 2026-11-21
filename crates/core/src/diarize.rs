//! Speaker diarization seam (D2, D7, D8). No implementation yet.
//!
//! The planned implementation is Sortformer through `parakeet-rs`, run on the
//! system track only, through its streaming API to bound memory (spike S3).

use std::num::NonZeroU32;

use crate::BoxError;
use crate::meeting::Span;

/// A stretch of time when one remote speaker talks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Turn {
    /// 1-based speaker number within the meeting, as in "Speaker 1".
    pub speaker: NonZeroU32,
    pub span: Span,
}

/// Splits the system track into speaker turns.
///
/// Speaker numbers must stay stable across calls for one meeting.
pub trait Diarizer: Send {
    /// Feeds the next 16 kHz mono samples of the system track, contiguous
    /// from the meeting start. Returns the turns that are now final.
    fn feed(&mut self, samples: &[f32]) -> Result<Vec<Turn>, BoxError>;

    /// Ends the track and returns the remaining turns.
    fn flush(&mut self) -> Result<Vec<Turn>, BoxError>;
}
