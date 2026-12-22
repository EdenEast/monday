//! Where Monday keeps its files (D11): one per-user folder holding the
//! database, the models and one audio folder per meeting.
//!
//! ```text
//! <root>/monday.db
//! <root>/notes-prompt.md     the user's prompt for general notes (D4)
//! <root>/note-templates/     the user's other prompts for notes (#13)
//! <root>/themes/, snippets/  the user's CSS, which only the app reads
//! <root>/models/...          downloaded model files (D9)
//! <root>/audio/<meeting>/    mic.opus, system.opus (D10)
//! <root>/audio/import-*.opus.part  the track of a file being imported (#16)
//! ```

use std::io;
use std::path::{Path, PathBuf};

use crate::meeting::{MeetingId, Source};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DataDir {
    root: PathBuf,
}

impl DataDir {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    /// Resolves the per-user data folder (ARCHITECTURE D11). On Linux,
    /// moves the old capitalized folder into place if the new name is free.
    ///
    /// Local rather than roaming on Windows: models and audio are large and
    /// belong to this machine.
    pub fn default_root() -> io::Result<PathBuf> {
        let base = dirs::data_local_dir()
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "no per-user data folder"))?;
        #[cfg(target_os = "linux")]
        return linux_root(&base);
        #[cfg(windows)]
        return windows_root(&base);
        #[cfg(not(any(target_os = "linux", windows)))]
        Ok(base.join("Monday"))
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn database(&self) -> PathBuf {
        self.root.join("monday.db")
    }

    pub fn models(&self) -> PathBuf {
        self.root.join("models")
    }

    /// The user's prompt for general meeting notes, if they wrote one.
    pub fn notes_prompt(&self) -> PathBuf {
        self.root.join("notes-prompt.md")
    }

    /// The built-in templates they edited, and their own.
    pub fn note_templates(&self) -> PathBuf {
        self.root.join("note-templates")
    }

    /// The parent of every meeting's audio folder.
    pub fn audio(&self) -> PathBuf {
        self.root.join("audio")
    }

    pub fn meeting_audio(&self, meeting: MeetingId) -> PathBuf {
        self.audio().join(meeting.to_string())
    }

    /// A track's file, relative to the root. The store keeps relative paths
    /// so the whole folder can move.
    pub fn track_relative(meeting: MeetingId, source: Source) -> PathBuf {
        Path::new("audio")
            .join(meeting.to_string())
            .join(format!("{}.opus", source.name()))
    }
}

#[cfg(any(windows, test))]
fn windows_root(base: &Path) -> io::Result<PathBuf> {
    let root = base.join("monday");
    let legacy = base.join("Monday");
    // Usually both spellings resolve to the same folder. Keep the old
    // folder on a case-sensitive volume if there is no lowercase folder.
    if !root.try_exists()? && legacy.try_exists()? {
        return Ok(legacy);
    }
    Ok(root)
}

#[cfg(target_os = "linux")]
fn linux_root(base: &Path) -> io::Result<PathBuf> {
    use rustix::fs::{CWD, RenameFlags, renameat_with};
    use rustix::io::Errno;

    let root = base.join("monday");
    if root.symlink_metadata().is_ok() {
        return Ok(root);
    }

    let legacy = base.join("Monday");
    let move_legacy = || -> io::Result<()> {
        match std::fs::metadata(&legacy) {
            Ok(metadata) if metadata.is_dir() => {}
            Ok(_) => return Ok(()),
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(error) => return Err(error),
        }
        // Do not replace even an empty destination if another launch
        // creates it. A single rename moves the database and its sidecars
        // together, and there is no partial move to resume.
        match renameat_with(CWD, &legacy, CWD, &root, RenameFlags::NOREPLACE) {
            Ok(()) | Err(Errno::EXIST | Errno::NOENT) => Ok(()),
            Err(error) => Err(error.into()),
        }
    };
    move_legacy().map_err(|error| {
        io::Error::new(
            error.kind(),
            format!(
                "could not move {} to {}: {error}",
                legacy.display(),
                root.display()
            ),
        )
    })?;
    Ok(root)
}

#[cfg(test)]
mod windows_tests {
    use super::*;

    #[test]
    fn fresh_install_uses_lowercase_without_creating_the_folder() {
        let base = tempfile::tempdir().unwrap();
        let root = windows_root(base.path()).unwrap();
        assert_eq!(root.as_os_str(), base.path().join("monday").as_os_str());
        assert!(!root.exists());
    }

    #[test]
    fn existing_data_is_still_accessible() {
        let base = tempfile::tempdir().unwrap();
        let legacy = base.path().join("Monday");
        std::fs::create_dir(&legacy).unwrap();
        std::fs::write(legacy.join("monday.db"), b"meetings").unwrap();

        let root = windows_root(base.path()).unwrap();
        assert_eq!(std::fs::read(root.join("monday.db")).unwrap(), b"meetings");
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn fresh_install_uses_lowercase_without_creating_the_folder() {
        let base = tempfile::tempdir().unwrap();
        let root = linux_root(base.path()).unwrap();
        assert_eq!(root, base.path().join("monday"));
        assert!(!root.exists());
    }

    #[test]
    fn moves_existing_data_and_reuses_it_next_time() {
        let base = tempfile::tempdir().unwrap();
        let legacy = base.path().join("Monday");
        fs::create_dir_all(legacy.join("audio/1")).unwrap();
        fs::write(legacy.join("monday.db"), b"meetings").unwrap();
        fs::write(legacy.join("audio/1/mic.opus"), b"recording").unwrap();

        let root = linux_root(base.path()).unwrap();
        assert_eq!(root, base.path().join("monday"));
        assert!(!legacy.exists());
        assert_eq!(linux_root(base.path()).unwrap(), root);
        assert_eq!(fs::read(root.join("monday.db")).unwrap(), b"meetings");
        assert_eq!(
            fs::read(root.join("audio/1/mic.opus")).unwrap(),
            b"recording"
        );
    }

    #[test]
    fn does_not_replace_an_existing_lowercase_folder() {
        let base = tempfile::tempdir().unwrap();
        let legacy = base.path().join("Monday");
        let root = base.path().join("monday");
        fs::create_dir(&legacy).unwrap();
        fs::create_dir(&root).unwrap();
        fs::write(legacy.join("settings.json"), b"old settings").unwrap();

        assert_eq!(linux_root(base.path()).unwrap(), root);
        assert_eq!(fs::read_dir(root).unwrap().count(), 0);
        assert_eq!(
            fs::read(legacy.join("settings.json")).unwrap(),
            b"old settings"
        );
    }
}
