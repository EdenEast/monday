//! Process memory snapshots for measuring model load, inference and unload
//! footprints (#78).
//!
//! On Linux this reads `/proc/self/status`, which is fast, O(1) and requires
//! no `unsafe` code:
//! - `private_bytes` (`RssAnon`): resident anonymous private memory (heap,
//!   ONNX arenas, repacked weights, KV cache). Closest Linux counterpart to
//!   Windows' Private Working Set.
//! - `file_bytes` (`RssFile`): resident file-backed pages (such as mmap'd
//!   GGUF weights and shared libraries), which the OS can drop under pressure.
//! - `rss_bytes` (`VmRSS`): total resident memory in RAM.
//! - `peak_rss_bytes` (`VmHWM`): high-water mark of resident memory.
//!
//! On Windows this calls `K32GetProcessMemoryInfo` with
//! `PROCESS_MEMORY_COUNTERS_EX2` (falling back to `PROCESS_MEMORY_COUNTERS_EX`
//! on older Windows 10 builds):
//! - `private_bytes`: `PrivateWorkingSetSize` (or `PrivateUsage.min(rss)` on
//!   fallback).
//! - `file_bytes`: `WorkingSetSize - private_bytes` (shareable and file-backed
//!   working set, including mmap'd models and DLLs).
//! - `rss_bytes`: `WorkingSetSize`.
//! - `peak_rss_bytes`: `PeakWorkingSetSize`.

use std::fmt;
use std::ops::{Deref, DerefMut};

/// A point-in-time snapshot of this process's resident memory, in bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProcessMemory {
    /// Resident private anonymous memory (heap, arenas, KV cache, repacked weights).
    pub private_bytes: u64,
    /// Resident file-backed pages (mmap'd models, shared libraries).
    pub file_bytes: u64,
    /// Total resident set size in RAM.
    pub rss_bytes: u64,
    /// Peak resident set size observed so far by the OS.
    pub peak_rss_bytes: u64,
}

impl ProcessMemory {
    /// Captures the current process's memory usage, or `None` on platforms
    /// without an implementation yet.
    pub fn snapshot() -> Option<Self> {
        platform::snapshot()
    }
}

/// Asks the allocator to return freed heap pages to the operating system.
///
/// On glibc Linux, ONNX Runtime's protobuf parsing and model unloads leave
/// hundreds of megabytes in malloc arenas unless `malloc_trim(0)` is called.
/// On Windows, `HeapCompact(GetProcessHeap(), 0)` coalesces free blocks and
/// decommits unused pages in the default process heap. No-op on other
/// platforms.
pub fn reclaim() {
    platform::reclaim();
}

const MIB: f64 = 1024.0 * 1024.0;

#[expect(clippy::cast_precision_loss, reason = "displaying megabytes")]
fn mib(bytes: u64) -> f64 {
    bytes as f64 / MIB
}

#[expect(clippy::cast_precision_loss, reason = "displaying megabyte deltas")]
fn delta_mib(before: u64, after: u64) -> f64 {
    (after as f64 - before as f64) / MIB
}

impl fmt::Display for ProcessMemory {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "private {:.1} MB, rss {:.1} MB, file {:.1} MB (peak {:.1} MB)",
            mib(self.private_bytes),
            mib(self.rss_bytes),
            mib(self.file_bytes),
            mib(self.peak_rss_bytes),
        )
    }
}

/// Captures a snapshot only when logging is enabled at `level`.
pub(crate) fn snapshot_if(level: log::Level) -> Option<ProcessMemory> {
    log::log_enabled!(level)
        .then(ProcessMemory::snapshot)
        .flatten()
}

/// Wraps a loaded model so its load and unload both reclaim freed heap pages
/// and log memory deltas in one place, without scattering `Option` or custom
/// `Drop` impls across model types.
pub(crate) struct Tracked<T> {
    value: Option<T>,
    unload_label: &'static str,
}

impl<T> Tracked<T> {
    pub(crate) fn load<E>(
        load_label: &'static str,
        unload_label: &'static str,
        load: impl FnOnce() -> Result<T, E>,
    ) -> Result<Self, E> {
        let before = snapshot_if(log::Level::Info);
        let value = load()?;
        reclaim();
        log_delta(log::Level::Info, load_label, before);
        Ok(Self {
            value: Some(value),
            unload_label,
        })
    }
}

impl<T> Deref for Tracked<T> {
    type Target = T;

    fn deref(&self) -> &Self::Target {
        self.value
            .as_ref()
            .expect("tracked value is present until drop")
    }
}

impl<T> DerefMut for Tracked<T> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        self.value
            .as_mut()
            .expect("tracked value is present until drop")
    }
}

impl<T> Drop for Tracked<T> {
    fn drop(&mut self) {
        let before = snapshot_if(log::Level::Info);
        self.value = None;
        reclaim();
        log_delta(log::Level::Info, self.unload_label, before);
    }
}

/// Logs the memory change for `label` at `level`. Does nothing when logging
/// is disabled at `level` or memory snapshots are unavailable on this OS.
pub(crate) fn log_delta(level: log::Level, label: &str, before: Option<ProcessMemory>) {
    if !log::log_enabled!(level) {
        return;
    }
    let Some(after) = ProcessMemory::snapshot() else {
        return;
    };
    match before {
        Some(before) => {
            log::log!(
                level,
                "memory ({label}): private {:.1} -> {:.1} MB ({:+.1} MB), rss {:.1} -> {:.1} MB ({:+.1} MB), file {:.1} -> {:.1} MB",
                mib(before.private_bytes),
                mib(after.private_bytes),
                delta_mib(before.private_bytes, after.private_bytes),
                mib(before.rss_bytes),
                mib(after.rss_bytes),
                delta_mib(before.rss_bytes, after.rss_bytes),
                mib(before.file_bytes),
                mib(after.file_bytes),
            );
        }
        None => {
            log::log!(level, "memory ({label}): {after}");
        }
    }
}

#[cfg(target_os = "linux")]
mod platform {
    use std::fs;

    use super::ProcessMemory;

    pub fn snapshot() -> Option<ProcessMemory> {
        let status = fs::read_to_string("/proc/self/status").ok()?;
        parse_proc_status(&status)
    }

    #[cfg(target_env = "gnu")]
    #[allow(
        unsafe_code,
        reason = "glibc malloc_trim returns freed model arenas to the OS"
    )]
    pub fn reclaim() {
        unsafe extern "C" {
            fn malloc_trim(pad: usize) -> std::ffi::c_int;
        }
        // SAFETY: `malloc_trim(0)` is a thread-safe glibc call with no pointer
        // arguments; it releases free top/arena pages back to the kernel.
        unsafe {
            let _ = malloc_trim(0);
        }
    }

    #[cfg(not(target_env = "gnu"))]
    pub fn reclaim() {}

    pub(super) fn parse_proc_status(status: &str) -> Option<ProcessMemory> {
        let mut rss = None;
        let mut anon = None;
        let mut file = None;
        let mut hwm = None;
        for line in status.lines() {
            if let Some(rest) = line.strip_prefix("VmRSS:") {
                rss = parse_kib(rest);
            } else if let Some(rest) = line.strip_prefix("RssAnon:") {
                anon = parse_kib(rest);
            } else if let Some(rest) = line.strip_prefix("RssFile:") {
                file = parse_kib(rest);
            } else if let Some(rest) = line.strip_prefix("VmHWM:") {
                hwm = parse_kib(rest);
            }
        }
        Some(ProcessMemory {
            private_bytes: anon.unwrap_or(0),
            file_bytes: file.unwrap_or(0),
            rss_bytes: rss?,
            peak_rss_bytes: hwm.unwrap_or_else(|| rss.unwrap_or(0)),
        })
    }

    fn parse_kib(value: &str) -> Option<u64> {
        value
            .split_whitespace()
            .next()?
            .parse::<u64>()
            .ok()
            .map(|k| k * 1024)
    }
}

#[cfg(windows)]
#[allow(
    unsafe_code,
    reason = "Windows exposes process memory counters and heap compaction via Win32 APIs"
)]
mod platform {
    use std::mem::{size_of, zeroed};

    use windows_sys::Win32::System::Memory::{GetProcessHeap, HeapCompact};
    use windows_sys::Win32::System::ProcessStatus::{
        K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX,
        PROCESS_MEMORY_COUNTERS_EX2,
    };
    use windows_sys::Win32::System::Threading::GetCurrentProcess;

    use super::ProcessMemory;

    pub fn snapshot() -> Option<ProcessMemory> {
        let process = unsafe { GetCurrentProcess() };
        let mut counters: PROCESS_MEMORY_COUNTERS_EX2 = unsafe { zeroed() };
        let size = u32::try_from(size_of::<PROCESS_MEMORY_COUNTERS_EX2>()).ok()?;
        counters.cb = size;
        // SAFETY: `counters` is zero-initialised with `cb` set to its byte size, as
        // required by `K32GetProcessMemoryInfo`. `PROCESS_MEMORY_COUNTERS_EX2`
        // shares the prefix layout of `PROCESS_MEMORY_COUNTERS`.
        let ok = unsafe {
            K32GetProcessMemoryInfo(
                process,
                (&raw mut counters).cast::<PROCESS_MEMORY_COUNTERS>(),
                size,
            )
        };
        if ok != 0 {
            let rss = counters.WorkingSetSize as u64;
            let private = counters.PrivateWorkingSetSize as u64;
            return Some(ProcessMemory {
                private_bytes: private,
                file_bytes: rss.saturating_sub(private),
                rss_bytes: rss,
                peak_rss_bytes: counters.PeakWorkingSetSize as u64,
            });
        }

        // Older Windows builds (before Windows 10 22H2) do not accept
        // `PROCESS_MEMORY_COUNTERS_EX2`; fall back to `PROCESS_MEMORY_COUNTERS_EX`.
        let mut fallback: PROCESS_MEMORY_COUNTERS_EX = unsafe { zeroed() };
        let fallback_size = u32::try_from(size_of::<PROCESS_MEMORY_COUNTERS_EX>()).ok()?;
        fallback.cb = fallback_size;
        // SAFETY: `fallback` is zero-initialised with `cb` set to its byte size and
        // shares the prefix layout of `PROCESS_MEMORY_COUNTERS`.
        let ok = unsafe {
            K32GetProcessMemoryInfo(
                process,
                (&raw mut fallback).cast::<PROCESS_MEMORY_COUNTERS>(),
                fallback_size,
            )
        };
        if ok == 0 {
            return None;
        }
        let rss = fallback.WorkingSetSize as u64;
        // `PrivateUsage` is private commit rather than resident private working
        // set, so clamp to `rss` for the fallback estimate.
        let private = (fallback.PrivateUsage as u64).min(rss);
        Some(ProcessMemory {
            private_bytes: private,
            file_bytes: rss.saturating_sub(private),
            rss_bytes: rss,
            peak_rss_bytes: fallback.PeakWorkingSetSize as u64,
        })
    }

    pub fn reclaim() {
        // SAFETY: `GetProcessHeap()` returns the default process heap handle,
        // which is always serialized (thread-safe). `HeapCompact(..., 0)`
        // coalesces adjacent free blocks and decommits unused pages; a 0 return
        // value simply means no space was available to compact.
        unsafe {
            let heap = GetProcessHeap();
            if !heap.is_null() {
                let _ = HeapCompact(heap, 0);
            }
        }
    }
}

#[cfg(not(any(target_os = "linux", windows)))]
mod platform {
    use super::ProcessMemory;

    pub fn snapshot() -> Option<ProcessMemory> {
        None
    }

    pub fn reclaim() {}
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(target_os = "linux")]
    #[test]
    fn parses_linux_proc_status_and_reads_live_snapshot() {
        let sample = "\
Name:\tmonday
VmHWM:\t  102400 kB
VmRSS:\t   51200 kB
RssAnon:\t   30720 kB
RssFile:\t   20480 kB
";
        let parsed = platform::parse_proc_status(sample).unwrap();
        assert_eq!(parsed.peak_rss_bytes, 100 * 1024 * 1024);
        assert_eq!(parsed.rss_bytes, 50 * 1024 * 1024);
        assert_eq!(parsed.private_bytes, 30 * 1024 * 1024);
        assert_eq!(parsed.file_bytes, 20 * 1024 * 1024);

        let live = ProcessMemory::snapshot().expect("Linux /proc/self/status is readable");
        assert!(live.rss_bytes > 0);
        assert!(live.peak_rss_bytes >= live.rss_bytes);
    }

    #[cfg(windows)]
    #[test]
    fn reads_windows_live_snapshot() {
        let live = ProcessMemory::snapshot().expect("Windows process memory info is readable");
        assert!(live.rss_bytes > 0);
        assert!(live.private_bytes > 0);
        assert!(live.peak_rss_bytes >= live.rss_bytes);
        assert!(live.private_bytes <= live.rss_bytes);
    }

    #[test]
    fn reclaim_runs_cleanly_after_heap_allocations() {
        let mut blocks: Vec<Vec<u8>> = (0..128).map(|_| vec![0xA5u8; 64 * 1024]).collect();
        assert_eq!(blocks.len(), 128);
        blocks.clear();
        reclaim();

        // Heap remains usable after compaction, and tracked loads/drops also
        // invoke `reclaim()` cleanly.
        let tracked = Tracked::load("test load", "test unload", || -> Result<Vec<u8>, ()> {
            Ok(vec![0x5Au8; 64 * 1024])
        })
        .unwrap();
        assert_eq!(tracked[0], 0x5A);
        drop(tracked);

        if let Some(after) = ProcessMemory::snapshot() {
            assert!(after.rss_bytes > 0);
        }
    }
}
