//! The process's one ONNX Runtime environment, shared by every model (S3:
//! ONNX Runtime allows one per process).

use std::path::Path;
use std::sync::OnceLock;

use parakeet_rs::ExecutionConfig;
use parakeet_rs::ort::environment::Environment;
use parakeet_rs::ort::session::Session;

use crate::BoxError;

static ENVIRONMENT: OnceLock<Result<Environment, String>> = OnceLock::new();

/// Session settings on the shared environment, with `threads` intra-op
/// threads.
pub fn config(threads: usize) -> Result<ExecutionConfig, BoxError> {
    let environment = ENVIRONMENT
        .get_or_init(|| {
            parakeet_rs::ort::init()
                .with_name("monday")
                .build()
                .map_err(|error| error.to_string())
        })
        .clone()?;
    Ok(ExecutionConfig::new()
        .with_environment(environment)
        .with_intra_threads(threads))
}

/// Loads a plain ONNX model, such as Silero.
pub fn session(path: &Path, threads: usize) -> Result<Session, BoxError> {
    config(threads)?
        .build_session(path)
        .map_err(|error| format!("loading {}: {error}", path.display()).into())
}

/// Intra-op threads per big model. S3: 4 threads gives most of the speed,
/// and two tracks still run far faster than real time with fewer.
pub fn model_threads() -> usize {
    std::thread::available_parallelism().map_or(2, |n| n.get().clamp(1, 4))
}
