//! Meeting notes in the user's Obsidian vault (brief 2026-12-18).
//!
//! One note per meeting (or per calendar event). Monday owns one marked
//! block per recording at the bottom of that note and never touches anything
//! outside its blocks, except its own frontmatter properties.
//!
//! The whole integration is one engine thread, `monday-obsidian`, like the
//! notes and calendar threads. Callers see four things:
//! - [`ObsidianSetup`], sent with `Command::UseObsidian` (settings, D17).
//! - `Command::PrepNote(event)` and `Command::SendToObsidian(meeting)`.
//! - [`ObsidianEvent`], arriving as `Event::Obsidian`.
//! - [`NoteLink`], read from the store per meeting (what the page shows).
//!
//! Everything else is private: the CLI runner and its output parsing
//! (`cli`), the in-app script (`note.js`), block rendering (`block`), and the
//! pending-write loop (`worker`). The store tables are written only by the
//! worker (single writer; see `store/vault.rs`).
//!
//! Invariants this module owns:
//! - Every write that touches note text goes through `note.js`, run by CLI
//!   `eval` inside Obsidian. Two idempotent operations: an exclusive create
//!   whose first text already carries the hidden key, and an upsert inside
//!   `app.vault.process` (replace this recording's block if its markers
//!   exist, otherwise append it at the end). Running either twice changes
//!   nothing; a crash between "written" and "recorded" is healed by retry.
//! - Whether a block needs writing is decided by comparing the hash of the
//!   block rendered now with the hash last confirmed. No "owed" flag.
//! - Content never travels in argv. The payload (block text, properties) and
//!   the script go in a temp file; argv carries only a short loader with no
//!   backslashes (the CLI rewrites `\n`/`\t` in every argument).
//! - `vault=` is always the first CLI parameter (`cli::Cli` builds argv; no
//!   other code builds argv).
//! - Success is decided by parsing stdout, never by exit code alone.
//! - Background writes never launch Obsidian or name a vault that is not the
//!   active one (naming a closed vault opens a window). User actions may.

mod block;
mod cli;
mod worker;

pub(crate) use worker::{run_obsidian, ObsidianRequest};

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::meeting::MeetingId;

/// How Monday writes to Obsidian. `None` in `Command::UseObsidian` turns the
/// integration off (and is what Android sends: the CLI is desktop only).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ObsidianSetup {
    /// The CLI program. `obsidian` on PATH by default; tests point it at a
    /// fake. Windows resolves `obsidian` to the `Obsidian.com` redirector.
    pub program: PathBuf,
    /// Vault for NEW notes. `None` uses the active vault. Existing notes keep
    /// the vault they were created in (stored per note).
    pub vault: Option<VaultName>,
    /// Folder inside the vault, `/`-separated, no leading `/`, no `..`.
    pub folder: VaultFolder,
    pub name: NamePattern,
    /// A template name from `Engine::obsidian_templates`. `None`: no template.
    pub template: Option<String>,
    /// Create the note when a recording starts, if it has none yet.
    pub create_on_record: bool,
}

/// A vault's name as the CLI accepts it after `vault=`. Never blank.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VaultName(String);

impl VaultName {
    /// `None` for blank input: blank means "the active vault".
    pub fn new(name: &str) -> Option<Self> {
        todo!("trim; None when empty")
    }
}

/// A folder inside a vault. Validated once at the settings boundary:
/// `/`-separated, relative, no `..`, no characters Obsidian refuses
/// (`\ : * ? " < > |`). Empty means the vault root.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VaultFolder(String);

impl VaultFolder {
    pub const DEFAULT: &str = "calendar/meetings";

    pub fn parse(folder: &str) -> Result<Self, String> {
        todo!("normalise separators, refuse absolute paths, `..`, bad chars")
    }
}

/// The note's file name, from tokens: `{date}` (YYYY-MM-DD), `{time}`
/// (HHmm), `{title}`. Rendered in LOCAL time (the user reads it), then
/// sanitised for Obsidian (`\ / : # ^ [ ] |` → `-`). Unknown tokens are
/// refused at parse time, so rendering cannot fail.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NamePattern(String);

impl NamePattern {
    /// Same shape as **Save…** (`2026-12-18 1400 Standup`), but local time.
    pub const DEFAULT: &str = "{date} {time} {title}";

    pub fn parse(pattern: &str) -> Result<Self, String> {
        todo!("refuse unknown `{{...}}` tokens and patterns with no token")
    }

    pub(crate) fn render(&self, start: std::time::SystemTime, title: &str) -> String {
        todo!("chrono::Local; then sanitise; never empty")
    }
}

/// Where a meeting's block stands, read from the store for the page.
/// Derived from the worker's tables; nothing else keeps a copy.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub enum NoteLink {
    /// The block in the note matches what Monday has.
    Sent { vault: String, path: String },
    /// The last write did not happen and will be retried (Obsidian closed,
    /// CLI off, the note's vault not active, ...), or it was never written.
    /// `reason` is the last failure, for the meeting's status line.
    Waiting { vault: String, path: String, reason: String },
}

/// What the worker reports. Every `PrepNote` / `SendToObsidian` ends in
/// exactly one `NoteOpened` or `Failed`.
#[derive(Debug, Clone, PartialEq)]
pub enum ObsidianEvent {
    /// A user action finished and the note is open in Obsidian.
    NoteOpened { subject: Subject, path: String },
    /// A meeting's [`NoteLink`] changed; re-read it.
    LinkChanged { meeting: MeetingId },
    /// Something the user must fix. Shown as a problem (banner) for user
    /// actions and for setup errors; background retries stay quiet and only
    /// change the meeting's `NoteLink::Waiting`.
    Failed { subject: Subject, error: ObsidianError },
}

/// What a user action was about.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Subject {
    Event(String),
    Meeting(MeetingId),
    /// Setup itself (version check, templates listing).
    Setup,
}

/// Failures, parsed from the CLI's exit code AND stdout (see `cli`).
/// `Display` says what to do, in plain language.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ObsidianError {
    /// `obsidian` is not on PATH (spawn `NotFound` / exit 127).
    NotInstalled,
    /// "Command line interface is not enabled…".
    CliOff,
    /// Exit 1 "unable to find Obsidian", and launching did not help in time.
    NotRunning,
    /// "Vault not found." The note's own vault is gone: no duplicate is made.
    VaultMissing(String),
    /// Older than the version Monday needs (`eval` with await: 1.15.1).
    TooOld(String),
    /// The note was deleted from the vault (hint path and key search both
    /// missed). The link is dropped; the next Send makes a new note.
    NoteGone,
    /// Any other `Error: …` line, or a reply that is not the expected one.
    Refused(String),
    /// Monday's own fault (temp file, store). Logged with detail.
    Internal(String),
}

impl ObsidianError {
    /// The block is retried quietly (`NoteLink::Waiting`). Each costs ~10 ms
    /// to re-check, so retrying is free. The rest raise a problem: retrying
    /// cannot fix them (the block still waits, for after the user fixes it).
    pub fn is_transient(&self) -> bool {
        matches!(
            self,
            Self::NotRunning | Self::CliOff | Self::NotInstalled | Self::TooOld(_)
        )
    }
}
