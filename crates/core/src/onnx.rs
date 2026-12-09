//! The process's one ONNX Runtime environment, shared by every model (S3:
//! ONNX Runtime allows one per process), and where models run (#34).

use std::path::Path;
use std::sync::OnceLock;

use parakeet_rs::ExecutionConfig;
use parakeet_rs::ort::environment::Environment;
use parakeet_rs::ort::session::Session;

use crate::BoxError;

static ENVIRONMENT: OnceLock<Result<Environment, String>> = OnceLock::new();

/// Whether [`Compute::Gpu`] can use a graphics card on this platform.
/// Windows only for now, through `DirectML`; Linux would use Vulkan.
pub const GPU_SUPPORTED: bool = cfg!(windows);

/// Where the big models (speech and diarization) run.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Compute {
    #[default]
    Cpu,
    /// The graphics card. If it cannot run a model (see [`gpu_ready`]),
    /// that model loads on the CPU instead, with a warning in the log.
    Gpu,
}

fn environment() -> Result<Environment, String> {
    ENVIRONMENT
        .get_or_init(|| {
            parakeet_rs::ort::init()
                .with_name("monday")
                .build()
                .map_err(|error| error.to_string())
        })
        .clone()
}

fn cpu_provider() -> parakeet_rs::ort::ep::ExecutionProviderDispatch {
    parakeet_rs::ort::ep::CPU::default()
        .with_arena_allocator(false)
        .build()
        .error_on_failure()
}

/// Session settings on the shared environment, with `threads` intra-op
/// threads, for variable-shape models (speech and diarization).
///
/// Disables the CPU memory arena and memory pattern: speech chunks vary from
/// under a second to 30 s, so the arena retains peak working memory forever
/// without helping steady-state latency (#78).
pub(crate) fn config(threads: usize, compute: Compute) -> Result<ExecutionConfig, BoxError> {
    let config = ExecutionConfig::new()
        .with_environment(environment()?)
        .with_intra_threads(threads);
    Ok(match compute {
        // `parakeet-rs`'s own `DirectML` provider takes the first adapter
        // Windows lists, often a laptop's integrated GPU. Its CPU provider
        // plus this hook registers `DirectML` ourselves, asking for the
        // high-performance adapter (see `directml`).
        #[cfg(windows)]
        Compute::Gpu => config.with_custom_configure(|builder| {
            builder
                .with_memory_pattern(false)?
                .with_execution_providers([directml().build(), cpu_provider()])
                .map_err(Into::into)
        }),
        #[cfg(windows)]
        Compute::Cpu => config.with_custom_configure(|builder| {
            builder
                .with_memory_pattern(false)?
                .with_execution_providers([cpu_provider()])
                .map_err(Into::into)
        }),
        #[cfg(not(windows))]
        Compute::Cpu | Compute::Gpu => config.with_custom_configure(|builder| {
            builder
                .with_memory_pattern(false)?
                .with_execution_providers([cpu_provider()])
                .map_err(Into::into)
        }),
    })
}

/// `DirectML` on the adapter Windows ranks fastest: a discrete or external
/// GPU before an integrated one, unless the user picked a GPU for Monday in
/// Settings > System > Display > Graphics.
#[cfg(windows)]
fn directml() -> parakeet_rs::ort::ep::DirectML {
    use parakeet_rs::ort::ep::directml::{DeviceFilter, DirectML, PerformancePreference};
    DirectML::default()
        .with_device_filter(DeviceFilter::Gpu)
        .with_performance_preference(PerformancePreference::HighPerformance)
}

/// Whether this machine's graphics card can run models, checked once.
///
/// ONNX Runtime skips a GPU provider that fails to start and quietly runs
/// on the CPU, so this starts the same `DirectML` provider the models use
/// on a throwaway session and keeps the error.
pub fn gpu_ready() -> Result<(), String> {
    static READY: OnceLock<Result<(), String>> = OnceLock::new();
    READY.get_or_init(check_gpu).clone()
}

#[cfg(windows)]
fn check_gpu() -> Result<(), String> {
    Session::builder(&environment()?)
        .map_err(|error| error.to_string())?
        .with_execution_providers([directml().build().error_on_failure()])
        .map(drop)
        .map_err(|error| format!("DirectML is unavailable: {error}"))
}

#[cfg(not(windows))]
fn check_gpu() -> Result<(), String> {
    Err("Monday has no GPU support on this platform yet".into())
}

/// Loads `what` on `compute`. A GPU that is not ready, or a model that
/// fails to load on it, falls back to the CPU with a warning, so turning
/// the GPU on never costs a transcript.
pub(crate) fn load<T>(
    what: &str,
    compute: Compute,
    load: impl Fn(Compute) -> Result<T, BoxError>,
) -> Result<T, BoxError> {
    if compute == Compute::Gpu {
        match gpu_ready()
            .map_err(BoxError::from)
            .and_then(|()| load(Compute::Gpu))
        {
            Ok(model) => {
                log::info!("{what} runs on the GPU");
                return Ok(model);
            }
            Err(error) => log::warn!("{what} cannot run on the GPU, using the CPU: {error}"),
        }
    }
    load(Compute::Cpu)
}

/// Loads a plain ONNX model, such as Silero. Always on the CPU: it is tiny
/// and runs on fixed 32 ms frames, where keeping ONNX Runtime's default arena
/// and memory pattern avoids per-frame allocation churn.
pub(crate) fn session(path: &Path, threads: usize) -> Result<Session, BoxError> {
    ExecutionConfig::new()
        .with_environment(environment()?)
        .with_intra_threads(threads)
        .build_session(path)
        .map_err(|error| format!("loading {}: {error}", path.display()).into())
}

/// Intra-op threads per big model. S3: 4 threads gives most of the speed,
/// and two tracks still run far faster than real time with fewer.
pub(crate) fn model_threads() -> usize {
    std::thread::available_parallelism().map_or(2, |n| n.get().clamp(1, 4))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gpu_failure_falls_back_to_cpu_and_cpu_is_tried_once() {
        let loaded = load("a model", Compute::Gpu, |compute| match compute {
            Compute::Gpu => Err("out of video memory".into()),
            Compute::Cpu => Ok(compute),
        });
        assert_eq!(loaded.unwrap(), Compute::Cpu);

        let mut tries = Vec::new();
        let tries_cell = std::cell::RefCell::new(&mut tries);
        let loaded: Result<(), _> = load("a model", Compute::Cpu, |compute| {
            tries_cell.borrow_mut().push(compute);
            Err("missing file".into())
        });
        assert_eq!(loaded.unwrap_err().to_string(), "missing file");
        assert_eq!(tries, [Compute::Cpu]);
    }
}
