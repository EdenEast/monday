//! Single-instance guard: an exclusive lock on a per-user lock file.
//!
//! Two engines on one data folder would interrupt each other's recordings, so
//! every app instance takes the same lock. The OS releases it when
//! the process exits or crashes, so a stale file never blocks a later start.
//! The locks of `std` work on every desktop platform, so this needs no
//! platform code beyond picking the directory.

use std::fs::{self, File, TryLockError};
use std::io;
use std::path::{Path, PathBuf};

/// Held until the app exits. A restart after an update releases it first,
/// so the new process can take it.
pub struct InstanceLock {
    file: File,
}

impl Drop for InstanceLock {
    fn drop(&mut self) {
        // Unlock explicitly before closing: on Unix, `flock` locks belong to
        // the open file description, so a child process briefly sharing the
        // descriptor between `fork` and `exec` would otherwise keep the lock
        // alive past `close`.
        let _ = self.file.unlock();
    }
}

/// Takes the lock on this user's meetings. Returns `None` if another instance
/// holds it.
pub fn acquire() -> io::Result<Option<InstanceLock>> {
    acquire_in(&state_dir()?)
}

/// As [`acquire`], for an app whose meetings are in another folder.
pub fn acquire_in(dir: &Path) -> io::Result<Option<InstanceLock>> {
    fs::create_dir_all(dir)?;
    let file = File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(dir.join("desktop.lock"))?;
    match file.try_lock() {
        Ok(()) => Ok(Some(InstanceLock { file })),
        Err(TryLockError::WouldBlock) => Ok(None),
        Err(TryLockError::Error(error)) => Err(error),
    }
}

/// On Windows and macOS the lock lives in the same folder as the meetings.
#[cfg(any(windows, target_os = "macos"))]
fn state_dir() -> io::Result<PathBuf> {
    stenna_core::data_dir::DataDir::default_root()
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "no per-user data folder"))
}

#[cfg(not(any(windows, target_os = "macos")))]
fn state_dir() -> io::Result<PathBuf> {
    std::env::var_os("XDG_STATE_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".local/state")))
        .map(|dir| dir.join("stenna"))
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "no per-user state directory"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_is_locked_once_until_released() {
        let dir = tempfile::tempdir().unwrap();
        let held = acquire_in(dir.path()).unwrap();
        assert!(held.is_some());
        assert!(acquire_in(dir.path()).unwrap().is_none());
        let other = tempfile::tempdir().unwrap();
        assert!(acquire_in(other.path()).unwrap().is_some());
        drop(held);
        assert!(acquire_in(dir.path()).unwrap().is_some());
    }
}
