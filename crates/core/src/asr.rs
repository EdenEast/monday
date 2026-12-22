//! Speech-to-text (D5, D8) with the model the user picked ([`SpeechModel`]).
//!
//! [`Transcriber`] is all the rest of Monday knows about a speech model. Two
//! engines implement it: [`Parakeet`], through `parakeet-rs` on ONNX
//! Runtime, and `ggml`, through transcribe.cpp.
//!
//! One transcriber thread with one model serves both tracks (spike S3), so
//! the model is loaded once per recording. Chunks are always short (see
//! [`crate::vad`]): whole-file input fails above about 4.4 minutes.

#[cfg(feature = "transcribe")]
pub mod ggml;

use std::path::Path;
use std::time::Duration;

use parakeet_rs::{ParakeetTDT, TimestampMode, Transcriber as _};

use crate::BoxError;
use crate::meeting::{Span, Word};
use crate::memory::{self, Tracked};
use crate::models::SpeechModel;
use crate::onnx::{self, Compute};
use crate::vad::{self, SpeechChunk};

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

/// Parakeet through ONNX Runtime.
pub struct Parakeet {
    model: Tracked<ParakeetTDT>,
}

impl Parakeet {
    /// Loads `speech` from the models folder, on the GPU if asked and
    /// able, else on the CPU. Takes about 1.5 s.
    pub fn load(
        models_dir: &Path,
        speech: SpeechModel,
        compute: Compute,
    ) -> Result<Self, BoxError> {
        Self::load_with_threads(models_dir, speech, compute, onnx::model_threads())
    }

    /// Loads `speech` with an explicit intra-op thread count.
    pub fn load_with_threads(
        models_dir: &Path,
        speech: SpeechModel,
        compute: Compute,
        threads: usize,
    ) -> Result<Self, BoxError> {
        let model = Tracked::load("speech model load", "speech model unload", || {
            onnx::load("the speech model", compute, |compute| {
                // The decoder runs once per token on tiny tensors. On a GPU
                // each run would pay for a round trip, so it stays on the CPU.
                ParakeetTDT::from_pretrained_with_joint_config(
                    speech.dir(models_dir),
                    Some(onnx::config(threads, compute)?),
                    Some(onnx::config(threads, Compute::Cpu)?),
                )
                .map_err(|error| format!("loading the speech model: {error}").into())
            })
        })?;
        Ok(Self { model })
    }
}

impl Transcriber for Parakeet {
    fn transcribe(&mut self, chunk: &SpeechChunk) -> Result<Transcript, BoxError> {
        let before = memory::snapshot_if(log::Level::Debug);
        let result = self
            .model
            .transcribe_samples(
                chunk.samples.clone(),
                vad::RATE,
                1,
                Some(TimestampMode::Words),
            )
            .map_err(|error| format!("transcription failed: {error}"))?;
        memory::log_delta(log::Level::Debug, "speech transcribe", before);
        let tokens = result
            .tokens
            .iter()
            .map(|token| (token.text.as_str(), token.start, token.end));
        Ok(Transcript {
            text: result.text.trim().to_owned(),
            words: words(tokens, chunk.start),
        })
    }
}

/// Builds words from `(text, start, end)` tokens, with times in seconds from
/// the chunk start. Parakeet returns punctuation as its own token
/// (`"season"`, `"."`); it is glued to the word before, as in the text.
pub fn words<'a>(
    tokens: impl IntoIterator<Item = (&'a str, f32, f32)>,
    offset: Duration,
) -> Vec<Word> {
    // Token times sit on an 80 ms grid; whole milliseconds are exact enough
    // and avoid f32 rounding (0.32 s is 319.99 ms as f32).
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "clamped, small"
    )]
    let at =
        |seconds: f32| offset + Duration::from_millis((seconds.max(0.0) * 1000.0).round() as u64);
    let mut words: Vec<Word> = Vec::new();
    for (text, start, end) in tokens {
        let text = text.trim();
        if text.is_empty() {
            continue;
        }
        let punctuation = !text.chars().any(char::is_alphanumeric);
        match words.last_mut() {
            Some(previous) if punctuation => {
                previous.text.push_str(text);
                previous.span =
                    Span::between(previous.span.start, at(end).max(previous.span.end()));
            }
            _ => words.push(Word {
                text: text.to_owned(),
                span: Span::between(at(start), at(end)),
            }),
        }
    }
    words
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn punctuation_joins_the_previous_word_and_times_are_on_the_meeting_clock() {
        let tokens = [
            ("Hello", 0.0, 0.32),
            (",", 0.32, 0.4),
            (" world", 0.48, 0.8),
            (".", 0.8, 0.88),
        ];
        let parsed = words(tokens, Duration::from_secs(10));
        let shown: Vec<_> = parsed
            .iter()
            .map(|w| {
                (
                    w.text.as_str(),
                    w.span.start.as_millis(),
                    w.span.end().as_millis(),
                )
            })
            .collect();
        assert_eq!(
            shown,
            [("Hello,", 10_000, 10_400), ("world.", 10_480, 10_880)]
        );

        let leading = words(
            [("", 0.0, 0.1), ("¿", 0.1, 0.2), ("Qué", 0.2, 0.5)],
            Duration::ZERO,
        );
        let texts: Vec<_> = leading.iter().map(|w| w.text.as_str()).collect();
        assert_eq!(texts, ["¿", "Qué"]);
    }
}
