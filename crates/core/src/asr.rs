//! Speech-to-text seam (D8). No implementation yet.
//!
//! The planned implementation is Parakeet TDT 0.6B v3 (Ultra, int8) through
//! `parakeet-rs`. One transcriber thread serves both tracks (spike S3).

use crate::BoxError;
use crate::meeting::Span;
use crate::vad::SpeechChunk;

/// The text of one chunk, with word timings for diarization.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Transcript {
    pub text: String,
    pub words: Vec<Word>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Word {
    pub text: String,
    /// On the meeting clock, not relative to the chunk.
    pub span: Span,
}

/// Turns speech chunks into text.
pub trait Transcriber: Send {
    fn transcribe(&mut self, chunk: &SpeechChunk) -> Result<Transcript, BoxError>;
}
