//! Speech-to-text (D5, D8) with the model the user picked ([`crate::models::SpeechModel`]).
//!
//! [`Transcriber`] is all the rest of Stenna knows about a speech model.
//! [`ggml::Ggml`] implements it through transcribe.cpp for every GGUF model
//! family Stenna ships (Parakeet, Cohere Transcribe, Moonshine and Whisper).
//!
//! One transcriber thread with one model serves both tracks (spike S3), so
//! the model is loaded once per recording. Chunks are always short (see
//! [`crate::vad`]): whole-file input fails above about 4.4 minutes.

pub mod ggml;

use crate::BoxError;
use crate::meeting::Word;
use crate::vad::SpeechChunk;

pub use ggml::Ggml;

/// The text of one chunk, with word timings for diarization. `words` is
/// empty when the model gives no word times, as Whisper does; its lines then
/// go to one speaker each, rather than being split where the speaker changes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Transcript {
    pub text: String,
    pub words: Vec<Word>,
}

/// Turns speech chunks into text.
pub trait Transcriber: Send {
    fn transcribe(&mut self, chunk: &SpeechChunk) -> Result<Transcript, BoxError>;
}
