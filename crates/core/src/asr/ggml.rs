//! Speech-to-text through transcribe.cpp, which runs many model families
//! (Cohere Transcribe, Whisper and more) from one GGUF file each.
//!
//! transcribe.cpp is built on ggml, and so is llama.cpp, which runs dictation
//! cleanup. The two need different versions of it, so transcribe.cpp is
//! linked as shared libraries that carry their own (see `Cargo.toml` and
//! `.cargo/config.toml`). It picks the fastest code the processor can run
//! when it starts. CPU only for now.

use std::path::Path;
use std::sync::OnceLock;
use std::time::Duration;

use transcribe_cpp::{Model, RunOptions, Session, SessionOptions, TimestampKind};

use super::{Transcriber, Transcript};
use crate::BoxError;
use crate::meeting::{Span, Word};
use crate::memory::{self, Tracked};
use crate::vad::SpeechChunk;

/// A GGUF speech model, loaded.
pub struct Ggml {
    session: Tracked<Session>,
    /// What is asked for with each chunk: word times if the model has them.
    options: RunOptions,
}

/// Finds transcribe.cpp's processor libraries, once, before any model loads.
pub(crate) fn start() -> Result<(), String> {
    static STARTED: OnceLock<Result<(), String>> = OnceLock::new();
    STARTED
        .get_or_init(|| {
            transcribe_cpp::init_logging();
            transcribe_cpp::init_backends_default().map_err(|error| error.to_string())
        })
        .clone()
}

impl Ggml {
    pub fn load(path: &Path) -> Result<Self, BoxError> {
        Self::load_with_threads(path, crate::ggml_threads())
    }

    pub fn load_with_threads(path: &Path, n_threads: i32) -> Result<Self, BoxError> {
        start().map_err(|error| format!("starting transcribe.cpp: {error}"))?;
        let mut word_times = false;
        let session = Tracked::load("speech model load", "speech model unload", || {
            let model = Model::load(path)?;
            word_times = matches!(
                model.capabilities()?.max_timestamp_kind,
                TimestampKind::Word | TimestampKind::Token
            );
            model.session_with(&SessionOptions {
                n_threads,
                ..SessionOptions::default()
            })
        })
        .map_err(|error: transcribe_cpp::Error| format!("loading the speech model: {error}"))?;
        Ok(Self {
            session,
            options: RunOptions {
                timestamps: if word_times {
                    TimestampKind::Word
                } else {
                    TimestampKind::None
                },
                ..RunOptions::default()
            },
        })
    }
}

impl Transcriber for Ggml {
    fn transcribe(&mut self, chunk: &SpeechChunk) -> Result<Transcript, BoxError> {
        let before = memory::snapshot_if(log::Level::Debug);
        let result = self
            .session
            .run(&chunk.samples, &self.options)
            .map_err(|error| format!("transcription failed: {error}"))?;
        memory::log_delta(log::Level::Debug, "speech transcribe", before);
        let at = |ms: i64| chunk.start + Duration::from_millis(u64::try_from(ms).unwrap_or(0));
        Ok(Transcript {
            text: result.text.trim().to_owned(),
            words: result
                .words
                .iter()
                .filter(|word| !word.text.trim().is_empty())
                .map(|word| Word {
                    text: word.text.trim().to_owned(),
                    span: Span::between(at(word.t0_ms), at(word.t1_ms.max(word.t0_ms))),
                })
                .collect(),
        })
    }
}
