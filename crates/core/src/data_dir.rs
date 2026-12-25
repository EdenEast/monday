//! Where Stenna keeps its files (D11): one per-user folder holding the
//! database, the models and one audio folder per meeting.
//!
//! ```text
//! <root>/stenna.db
//! <root>/notes-prompt.md     the user's prompt for general notes (D4)
//! <root>/note-templates/     the user's other prompts for notes (#13)
//! <root>/themes/, snippets/  the user's CSS, which only the app reads
//! <root>/models/...          downloaded model files (D9)
//! <root>/audio/<meeting>/    mic.opus, system.opus (D10)
//! <root>/audio/import-*.opus.part  the track of a file being imported (#16)
//! ```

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

    /// The per-user data folder (ARCHITECTURE D11), if the OS supplies one:
    /// `%LOCALAPPDATA%\stenna` on Windows, `~/Library/Application
    /// Support/stenna` on macOS, the XDG data folder on Linux. On Windows,
    /// keep large models and audio local rather than roaming.
    pub fn default_root() -> Option<PathBuf> {
        dirs::data_local_dir().map(|dir| dir.join("stenna"))
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn database(&self) -> PathBuf {
        self.root.join("stenna.db")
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
