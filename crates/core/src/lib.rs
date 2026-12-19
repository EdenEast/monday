//! Monday's core: capture, transcription, diarization, storage, and the
//! engine that drives them.
//!
//! The core never depends on a UI library or an async runtime (ARCHITECTURE
//! D6, D12). Each UI is a thin shell that sends [`Command`]s to the
//! [`Engine`] and reacts to its [`Event`]s, and reads meetings from its
//! [`store::Store`].
//!
//! Modules:
//! - [`engine`]: the engine threads and the command/event API.
//! - [`pipeline`]: track workers, the transcriber thread and processing.
//! - [`clock`]: the meeting clock, which stops while paused.
//! - [`import`]: an audio file made into a meeting.
//! - [`dictation`]: speech made into text for other apps; not a meeting.
//! - [`capture`], [`vad`], [`asr`], [`diarize`], [`dedupe`]: the stages.
//! - [`audio`]: timeline gap fill, resampling, Opus and WAV files.
//! - [`store`], [`data_dir`]: SQLite and the folder layout.
//! - [`search`]: the words, phrases and filters a search asks for.
//! - [`models`]: the model manifest and downloader.
//! - [`meeting`]: the data model.
//! - [`transcript`]: names, timestamps and pauses as people read them,
//!   and export to Markdown or plain text.
//! - [`notes`]: meeting notes written by a language model.
//! - [`people`]: speaker labels matched across meetings, as text only.
//! - [`word_list`]: fixes for misheard words, and snippets for dictation.
//! - [`cleanup`]: dictation tidied by a local language model.

pub mod asr;
pub mod audio;
pub mod calendar;
pub mod capture;
pub mod cleanup;
pub mod clock;
pub mod data_dir;
pub mod dedupe;
pub mod diarize;
pub mod dictation;
pub mod engine;
pub mod import;
pub mod meeting;
pub mod memory;
pub mod models;
pub mod notes;
pub mod obsidian;
mod onnx;
pub mod people;
pub mod pipeline;
mod process;
pub mod redo;
pub mod rewrite;

pub mod search;
pub mod store;
pub mod transcript;
pub mod vad;
pub mod word_list;

pub use engine::{Command, Config, Engine, EngineError, EngineStopped, Event, NotesSetup};
pub use onnx::{Compute, GPU_SUPPORTED, gpu_ready};

/// The error type the pipeline stages return.
pub type BoxError = Box<dyn std::error::Error + Send + Sync>;

/// Threads for a model that runs on ggml: half the processor, up to 8.
/// Whisper, and reading a cleanup prompt, are slow enough to need more than
/// the 4 that Parakeet gets. 8 take a third off Whisper's time, and 12 no
/// more.
#[cfg(any(feature = "cleanup", feature = "transcribe"))]
fn ggml_threads() -> i32 {
    let half = std::thread::available_parallelism().map_or(2, |n| n.get() / 2);
    i32::try_from(half.clamp(1, 8)).unwrap_or(1)
}
