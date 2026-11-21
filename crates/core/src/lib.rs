//! Monday's core: the recording engine and the domain model.
//!
//! The core never depends on a UI library or an async runtime (ARCHITECTURE
//! D6, D12). Each UI is a thin shell that sends [`Command`]s to the
//! [`Engine`] and reacts to its [`Event`]s.
//!
//! Modules:
//! - [`meeting`]: the data model (meetings, tracks, segments, speakers).
//! - [`engine`]: the engine thread and its command/event API.
//! - [`capture`], [`vad`], [`asr`], [`diarize`]: pipeline seams as traits.
//!   They have no implementations yet.

pub mod asr;
pub mod audio;
pub mod capture;
pub mod data_dir;
pub mod dedupe;
pub mod diarize;
pub mod engine;
pub mod meeting;
pub mod models;
mod onnx;
pub mod store;
pub mod vad;

pub use engine::{Command, Config, Engine, EngineError, EngineStopped, Event};

/// The error type the pipeline traits return until each stage needs its own.
pub type BoxError = Box<dyn std::error::Error + Send + Sync>;
