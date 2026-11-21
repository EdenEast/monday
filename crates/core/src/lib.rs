//! Monday's core: the recording engine and the domain model.
//!
//! The core never depends on a UI library or an async runtime (ARCHITECTURE
//! D6, D12).

pub mod asr;
pub mod capture;
pub mod diarize;
pub mod meeting;
pub mod vad;

/// The error type the pipeline traits return until each stage needs its own.
pub type BoxError = Box<dyn std::error::Error + Send + Sync>;
