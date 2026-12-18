//! Which vault note each meeting's block lives in, and what Monday last
//! wrote there. Split out like `store/people.rs`.
//!
//! Desired vs applied, by comparison (graft from candidate B): nothing says
//! "owed". A block needs writing when the hash of the block rendered from
//! the store now differs from `sent_hash`, the hash of the block `note.js`
//! last confirmed. So a lost trigger, a crash between "notes written" and
//! "worker told", or a duplicate trigger cannot lose or repeat a write: the
//! worker compares on start and on every trigger.
//!
//! Single writer: every method that writes is `pub(crate)` and called only
//! from the Obsidian worker thread. The shell can only read (`note_link`,
//! `meetings_for_events`, `notes_for_events`), so no other actor can race
//! the worker's state.

use std::collections::BTreeMap;

use super::{Result, Store};
use crate::meeting::MeetingId;
use crate::obsidian::NoteLink;

/// Migration appended to `schema::MIGRATIONS` (append-only, user_version).
pub(super) const MIGRATION: &str = r"
-- The calendar event occurrence a meeting was recorded for (#33, Obsidian
-- notes). Set when the recording is started from the calendar, or matched to
-- one afterwards. Many meetings may share an event (stop and start again).
ALTER TABLE meetings ADD COLUMN calendar_event TEXT;
CREATE INDEX meetings_calendar_event ON meetings(calendar_event)
    WHERE calendar_event IS NOT NULL;

-- A note in an Obsidian vault that Monday made.
-- `key` is the hidden id written to the note's `monday-note` property; it
-- finds the note after renames and moves. `path` is only the last place
-- Monday saw it. `vault` is the vault's name, resolved when the note was
-- made, and used for every later write (brief: a note stays in its vault).
-- At most one note per calendar event: the anti-duplicate rule, by schema.
-- The row is inserted BEFORE the file is created (graft from candidate B), so
-- the rule holds before any external effect. `created` = 0 means "the file
-- may not exist yet": the worker (re)runs the exclusive create, which is
-- idempotent because the file carries `key` from its first byte.
-- `created` = 1 and the key cannot be found means the user deleted the note.
CREATE TABLE vault_notes (
    id             INTEGER PRIMARY KEY,
    key            TEXT NOT NULL UNIQUE CHECK (key <> ''),
    vault          TEXT NOT NULL CHECK (vault <> ''),
    path           TEXT NOT NULL CHECK (path <> ''),
    calendar_event TEXT UNIQUE,
    created        INTEGER NOT NULL DEFAULT 0 CHECK (created IN (0, 1))
) STRICT;

-- One block per recording. `sent_hash`: hash of the block text note.js last
-- confirmed (NULL: never written). `waiting`: the last reason a write did
-- not happen, shown on the meeting; NULL once a write succeeds.
-- Deleting the meeting drops its row; the note and its text stay in the vault.
CREATE TABLE vault_blocks (
    meeting_id INTEGER PRIMARY KEY REFERENCES meetings(id) ON DELETE CASCADE,
    note_id    INTEGER NOT NULL REFERENCES vault_notes(id) ON DELETE CASCADE,
    sent_hash  TEXT,
    waiting    TEXT
) STRICT;
CREATE INDEX vault_blocks_waiting ON vault_blocks(meeting_id) WHERE waiting IS NOT NULL;
";

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct VaultNoteId(pub(crate) i64);

/// A row of `vault_notes`. Crate-private fields: only the worker interprets
/// it; the shell sees `NoteLink`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VaultNote {
    pub(crate) id: VaultNoteId,
    pub(crate) key: String,
    pub(crate) vault: String,
    pub(crate) path: String,
    pub(crate) calendar_event: Option<String>,
    /// The file exists with `key` in it (see the migration).
    pub(crate) created: bool,
}

impl Store {
    // ---- reads for the shell ----

    /// What the meeting page shows. `None`: the meeting has no note.
    pub fn note_link(&self, meeting: MeetingId) -> Result<Option<NoteLink>> {
        todo!("join vault_blocks/vault_notes; waiting → Waiting{{reason}}, sent_hash NULL → Waiting{{\"Sending…\"}}, else Sent")
    }

    /// Recordings per calendar event, for today's schedule. Replaces the
    /// shell's in-memory `event_meetings` (lost on restart, one per event).
    pub fn meetings_for_events(&self, events: &[String]) -> Result<BTreeMap<String, Vec<MeetingId>>> {
        todo!()
    }

    /// Prepped notes per event (path), so the schedule can say "Open note"
    /// instead of "Prep note".
    pub fn notes_for_events(&self, events: &[String]) -> Result<BTreeMap<String, String>> {
        todo!()
    }

    // ---- worker only ----

    pub(crate) fn vault_note_for_event(&self, event: &str) -> Result<Option<VaultNote>> {
        todo!()
    }

    pub(crate) fn vault_note_for_meeting(&self, meeting: MeetingId) -> Result<Option<VaultNote>> {
        todo!()
    }

    /// Inserted with `created = 0`, before the file exists. Fails with a
    /// constraint error if `event` already has a note; the worker looked
    /// first, so that means a bug, not a user situation.
    pub(crate) fn insert_vault_note(&self, key: &str, vault: &str, path: &str, event: Option<&str>) -> Result<VaultNote> {
        todo!()
    }

    /// The exclusive create succeeded (or found the file already carrying
    /// `key`): set `created = 1` and the confirmed path.
    pub(crate) fn note_created(&self, note: VaultNoteId, path: &str) -> Result<()> {
        todo!()
    }

    /// Picked another path after `path-taken` (the user made a file with that
    /// name between Monday's check and the create). Only while `created = 0`.
    pub(crate) fn move_uncreated_note(&self, note: VaultNoteId, path: &str) -> Result<()> {
        todo!()
    }

    /// Notes whose create has not been confirmed: resumed on start.
    pub(crate) fn uncreated_notes(&self) -> Result<Vec<VaultNote>> {
        todo!()
    }

    /// Bind a meeting to a note. Idempotent; never moves a bound block to
    /// another note. Binding alone writes nothing: the worker compares hashes.
    pub(crate) fn bind_block(&self, meeting: MeetingId, note: VaultNoteId) -> Result<()> {
        todo!("INSERT ... ON CONFLICT(meeting_id) DO NOTHING")
    }

    /// `sent_hash` for a bound meeting (`None` if unbound or never written).
    pub(crate) fn sent_hash(&self, meeting: MeetingId) -> Result<Option<String>> {
        todo!()
    }

    /// Written: set `sent_hash`, clear `waiting`, and store the note's current
    /// path (after any rename or move) as the next hint.
    pub(crate) fn block_sent(&self, meeting: MeetingId, hash: &str, path: &str) -> Result<()> {
        todo!()
    }

    pub(crate) fn block_waiting(&self, meeting: MeetingId, reason: &str) -> Result<()> {
        todo!()
    }

    /// Every bound meeting, for the start-up comparison.
    pub(crate) fn bound_meetings(&self) -> Result<Vec<MeetingId>> {
        todo!("ORDER BY meeting_id: older recordings first, so blocks land in order")
    }

    /// Bound meetings whose last write did not happen: the retry timer's list.
    pub(crate) fn waiting_meetings(&self) -> Result<Vec<MeetingId>> {
        todo!("ORDER BY meeting_id")
    }

    /// The note was deleted from the vault: drop it and its block rows (the
    /// next Send makes a fresh note).
    pub(crate) fn forget_vault_note(&self, note: VaultNoteId) -> Result<()> {
        todo!()
    }

    /// Links a meeting to a calendar event unless it already has one.
    /// Returns whether it changed. Called by `engine::link_to_calendar`.
    pub(crate) fn set_calendar_event_if_unset(&self, meeting: MeetingId, event: &str) -> Result<bool> {
        todo!()
    }
}
