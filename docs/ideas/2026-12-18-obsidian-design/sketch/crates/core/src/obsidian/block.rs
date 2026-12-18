//! What Monday puts in a note: the payload `note.js` applies. Pure: store
//! data in, JSON-ready structs out. Unit-tested with `Loaded` fixtures.
//!
//! The block for one recording (markers carry the block id; see `BlockId`):
//!
//! ```text
//! <!-- monday:begin mn-3f9c0a7e1b2d4c58/42 -->
//! ## Monday · recording at 14:02
//! *Monday writes this block and rewrites it when notes change. Write your notes above it.*
//!
//! People: [[Ada Lovelace]], [[Bob]]
//!
//! ### Summary
//! - …
//! ### Decisions
//! - …
//! ### Action items
//! - [ ] Send Bob the draft
//!
//! > [!quote]- Transcript
//! > **[0:00] Ada Lovelace:** Shall we start?
//! > *Pause, 2:10*
//! <!-- monday:end mn-3f9c0a7e1b2d4c58/42 -->
//! ```
//!
//! Text rules (this module's own, not `transcript::escape`, which forbids
//! `[[links]]` and `- [ ]`):
//! - Every line of meeting text is folded to one line (newlines → space), so
//!   a note can never open a new list item, heading or callout line.
//! - `<!--` and `-->` inside meeting text become `<!‐‐` / `‐‐>` (U+2010), so
//!   meeting text can never fake or close a marker.
//! - Task text is the note's text exactly as folded; `note.js` matches ticks
//!   on it (trimmed, whitespace collapsed), so the fold is the match key too.

use std::time::SystemTime;

use serde::Serialize;

use crate::transcript::Loaded;

/// The id inside a block's markers: `<note key>/<meeting id>`. Derived, not
/// stored: the note key is random per note and the meeting id is unique per
/// database, so the pair is unique within the note. One recording, one block.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(super) struct BlockId(String);

impl BlockId {
    pub(super) fn new(note_key: &str, meeting: crate::meeting::MeetingId) -> Self {
        todo!("format!(\"{note_key}/{meeting}\")")
    }
}

/// What `note.js` receives (serialised to the temp payload file). Two
/// operations, both idempotent (see note.js).
#[derive(Debug, Serialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub(super) enum Payload {
    /// Exclusive create: the whole first text in one `app.vault.create`.
    /// Already-created (a file anywhere carries `key`) → success, unchanged.
    /// A keyless file at `path` → `path-taken`.
    Create {
        key: String,
        path: String,
        /// Resolved template text (`template:read … resolve`), or `None`.
        template: Option<String>,
        properties: Properties,
    },
    /// Merge frontmatter, then replace this recording's block or append it.
    Upsert {
        /// The note's hidden id, frontmatter `monday-note`.
        key: String,
        /// Last known path: tried first, then a frontmatter scan for `key`.
        path_hint: String,
        properties: Properties,
        block: Block,
    },
}

/// Frontmatter Monday sets. `note.js` merges: it never removes or rewrites a
/// value the user set, except unioning `people`.
#[derive(Debug, Serialize)]
pub(super) struct Properties {
    /// Local calendar day, `YYYY-MM-DD`. note.js turns it into the daily-note
    /// link with the vault's own daily-notes format (moment.js in-app), so
    /// Monday never re-implements moment formats.
    pub day: String,
    /// Plain names; note.js writes them as a JSON list of `[[Name]]`.
    /// Named speakers of every recording + calendar attendees, deduped
    /// without case. "Speaker N" placeholders are left out.
    pub people: Vec<String>,
    pub calendar_event: Option<String>,
}

/// Markers are built here and only here; `note.js` receives them as strings
/// and only searches for them.
#[derive(Debug, Serialize)]
pub(super) struct Block {
    /// `<!-- monday:begin {id} -->`
    pub begin: String,
    /// `<!-- monday:end {id} -->`
    pub end: String,
    /// Whole block: `begin`, body, `end`, ending without a newline.
    pub text: String,
}

/// The block for one recording, from what the store has now. Re-rendered on
/// every comparison (never stored), so a retry after a restart sends the
/// latest notes and transcript, not a stale copy.
pub(super) fn render(loaded: &Loaded, id: BlockId) -> Block {
    // TODO:
    // - heading: "## Monday · recording at {local HH:MM of meeting.started_at}"
    // - the ownership line (one short sentence, brief "my call")
    // - "People: " + named speakers as [[Name]] (transcript::speaker_name)
    // - notes: Summary / Decisions as "- text", Actions as "- [ ] text";
    //   sections without items are left out; no notes → "*Notes not written yet.*"
    // - transcript: "> [!quote]- Transcript", then each transcript::rows row
    //   as "> **[{clock}] {voice_name}:** {folded text}" or "> *Pause, m:ss*";
    //   dictation lines skipped (same rule as the Markdown export)
    // - wrap in begin/end markers with `id`
    todo!()
}

/// The comparison key stored as `vault_blocks.sent_hash`: a stable hash of
/// `block.text` (e.g. SHA-256 hex, already a dependency for model downloads).
/// Must not depend on process state (no `RandomState`).
pub(super) fn hash(block: &Block) -> String {
    todo!()
}

/// People for the note: named speakers of `loaded` + attendee names.
pub(super) fn people(loaded: Option<&Loaded>, attendees: &[String]) -> Vec<String> {
    todo!("dedupe case-insensitively, keep first spelling, drop blanks and 'Speaker N'")
}

/// `YYYY-MM-DD` of `at` in local time.
pub(super) fn day(at: SystemTime) -> String {
    todo!("chrono::Local")
}

/// One line of meeting text, safe inside the block (rules above).
fn fold(text: &str) -> String {
    todo!()
}
