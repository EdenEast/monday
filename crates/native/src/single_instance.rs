//! Single-instance guard: an exclusive lock on a per-user lock file.
//!
//! A second copy cannot register the global hotkeys, so it must not run (on
//! Linux it passes its request to the running copy instead). The
//! OS releases the lock when the process exits or crashes, so a stale file
//! never blocks a later start. `std`'s file locks work on every desktop
//! platform, so this needs no platform code beyond picking the directory.

use std::fs::{self, File, TryLockError};
use std::io;
use std::path::PathBuf;

/// Held for the life of the process.
pub struct InstanceLock {
    _file: File,
}

/// Returns `None` if another instance holds the lock.
pub fn acquire() -> io::Result<Option<InstanceLock>> {
    let dir = state_dir()?;
    fs::create_dir_all(&dir)?;
    let file = File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(dir.join("desktop.lock"))?;
    match file.try_lock() {
        Ok(()) => Ok(Some(InstanceLock { _file: file })),
        Err(TryLockError::WouldBlock) => Ok(None),
        Err(TryLockError::Error(error)) => Err(error),
    }
}

/// Per-user directory for Monday's local state.
pub fn state_dir() -> io::Result<PathBuf> {
    let base = if cfg!(windows) {
        std::env::var_os("LOCALAPPDATA").map(PathBuf::from)
    } else {
        std::env::var_os("XDG_STATE_HOME")
            .map(PathBuf::from)
            .or_else(|| {
                std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".local/state"))
            })
    };
    base.map(|dir| dir.join("Monday"))
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "no per-user state directory"))
}
