//! Voice activity detection seam (D5, D8). No implementation yet.
//!
//! The planned implementation is Silero on `ort`, which beat a simple energy
//! VAD in spike S3.

use std::time::Duration;

use crate::BoxError;
use crate::meeting::Source;

/// One stretch of speech, cut on pauses, ready to transcribe.
#[derive(Debug, Clone, PartialEq)]
pub struct SpeechChunk {
    pub source: Source,
    /// Offset of the first sample from the meeting start.
    pub start: Duration,
    /// 16 kHz mono samples.
    pub samples: Vec<f32>,
}

/// Cuts one track's audio into speech chunks. One instance per track.
pub trait Vad: Send {
    /// Feeds the next 16 kHz mono samples of the track.
    ///
    /// Samples must be contiguous from the meeting start, with gaps already
    /// filled with silence, so sample offsets are meeting times. Returns the
    /// chunks that ended within these samples.
    fn feed(&mut self, samples: &[f32]) -> Result<Vec<SpeechChunk>, BoxError>;

    /// Ends the track and returns any speech still buffered.
    fn flush(&mut self) -> Result<Vec<SpeechChunk>, BoxError>;
}
