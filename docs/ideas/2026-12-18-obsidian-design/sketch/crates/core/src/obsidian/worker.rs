//! The `monday-obsidian` thread: the single actor that talks to Obsidian and
//! the single writer of the `vault_notes` / `vault_blocks` tables.
//!
//! Requests arrive from the engine (commands, `RecordingStarted`), the
//! processor (`Ready`, `Redone`) and the notes thread (`NotesReady`), the
//! same way `run_notes` is fed today. Because one thread serialises them,
//! "Prep note clicked while auto-create runs for the same event" cannot make
//! two notes: the second request finds the first note in the store.
//!
//! Desired vs applied, by comparison: a block needs writing when
//! `hash(block::render(store now))` differs from `vault_blocks.sent_hash`.
//! Triggers are only hints to compare; the start-up pass compares every bound
//! block. So a lost hint, a crash at any point, or a duplicate hint costs at
//! most one idempotent upsert, and nothing but a hash is persisted.
//!
//! Note creation is crash-safe without a journal: the `vault_notes` row is
//! inserted first (`created = 0`), then one exclusive in-app create writes a
//! file that carries the hidden key from its first byte. A retry either finds
//! the keyed file or creates it; it can never make a second note.

use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::mpsc::{Receiver, Sender, SyncSender};
use std::time::{Duration, SystemTime};

use super::block::{self, BlockId, Payload, Properties};
use super::cli::{Cli, Loader};
use super::{ObsidianError, ObsidianEvent, ObsidianSetup, Subject, VaultName};
use crate::calendar::CalendarEvent;
use crate::data_dir::DataDir;
use crate::engine::{CalendarRequest, Event};
use crate::meeting::MeetingId;
use crate::store::{Store, VaultNote};

/// Work for the Obsidian thread.
pub(crate) enum ObsidianRequest {
    /// Settings changed (D17). `None`: off; nothing is lost, the start-up /
    /// next comparison catches up when it is back on.
    Use(Option<ObsidianSetup>),
    /// User clicked Prep note on a calendar event. Loud.
    Prep(String),
    /// User clicked Send to Obsidian on a meeting. Loud.
    Send(MeetingId),
    /// A recording started (engine thread, on `RecordingStarted`).
    /// Links it to its calendar event; auto-creates if the setting is on.
    Started(MeetingId),
    /// The meeting's content may have changed: `MeetingReady`, `NotesReady`,
    /// `Redone` (same triggers as the export folder, D20). A hint: compare
    /// and write if the meeting has a note. Quiet.
    Changed(MeetingId),
    /// Settings asks for the vault's templates.
    Templates(SyncSender<Result<Vec<String>, ObsidianError>>),
}

/// Loud: the user is waiting and wants to see the note. Opens Obsidian if
/// closed, reports failures as problems, opens the note when done.
/// Quiet: background. Never launches Obsidian, never names a vault that is
/// not active (spike: that opens a window), failures only mark the block
/// waiting.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mode {
    Loud,
    Quiet,
}

/// How often waiting blocks are retried while any exist. A probe costs
/// ~10 ms when Obsidian is closed.
const RETRY_EVERY: Duration = Duration::from_secs(30);
/// How long a loud action waits for Obsidian to start after launching it.
/// Spike: first good answer ~1.1 s after launch; allow slow machines.
const LAUNCH_WAIT: Duration = Duration::from_secs(20);

pub(crate) fn run_obsidian(
    data_dir: &DataDir,
    setup: Option<ObsidianSetup>,
    queue: &Receiver<ObsidianRequest>,
    events: &SyncSender<Event>,
    calendar: &Sender<CalendarRequest>,
    cancel: &AtomicBool,
) {
    // TODO:
    // let store = Store::open(data_dir) (log + return on error, like run_notes)
    // let mut w = Worker { setup, store, events, calendar, temp: data_dir.temp().join("obsidian") };
    // w.catch_up(Mode::Quiet);          // resume after restart: uncreated notes, then every bound block
    // loop {
    //     let wait = if w.setup.is_some() && !w.store.waiting_meetings()?.is_empty() { RETRY_EVERY } else { FOREVER };
    //     match queue.recv_timeout(wait) {
    //         Ok(request) if !cancel => w.handle(request),
    //         Err(Timeout) => w.retry_waiting(),
    //         Err(Disconnected) | cancelled => break,
    //     }
    // }
    todo!()
}

struct Worker<'a> {
    setup: Option<ObsidianSetup>,
    store: Store,
    events: &'a SyncSender<Event>,
    calendar: &'a Sender<CalendarRequest>,
    /// Where script + payload files go for `eval`. Inside Monday's data dir;
    /// Obsidian's renderer must be able to read it (see risks: Flatpak).
    temp: PathBuf,
}

impl Worker<'_> {
    fn handle(&mut self, request: ObsidianRequest) {
        // TODO dispatch; every Loud path ends in exactly one NoteOpened or Failed.
        // `Use(Some(_))` after `Use(None)` runs catch_up(Quiet).
        todo!()
    }

    /// Prep note. Idempotent: a second click opens the same note.
    fn prep(&mut self, setup: &ObsidianSetup, event_id: &str) -> Result<String, ObsidianError> {
        // TODO:
        // self.running(setup, None, Mode::Loud)?;                     // launch if closed
        // let note = match store.vault_note_for_event(event_id)? {
        //     Some(note) => self.ensure_created(setup, note)?,          // finishes an interrupted create
        //     None => { let event = self.calendar_event(event_id)?;      // CalendarRequest::Get, with attendees
        //               self.create_note(setup, NewNote::from_event(&event))? }
        // };
        // self.open(setup, &note)
        todo!()
    }

    /// Send to Obsidian. Creates the note if the meeting has none (using its
    /// event's note when it has one), binds the block, writes it loudly.
    fn send(&mut self, setup: &ObsidianSetup, meeting: MeetingId) -> Result<String, ObsidianError> {
        // TODO:
        // self.running(setup, None, Loud)?;
        // let note = match self.note_for(meeting)? { Some(n) => self.ensure_created(setup, n)?, None => self.create_note(setup, NewNote::from_meeting(..))? };
        // store.bind_block(meeting, note.id)?;
        // self.sync_block(setup, meeting, Mode::Loud, Force::Yes)?;   // Send always rewrites, even if the hash matches (the user may have deleted the block)
        // self.open(setup, &note)
        todo!()
    }

    /// A recording started.
    fn started(&mut self, meeting: MeetingId) {
        // TODO:
        // crate::engine::link_to_calendar(&self.store, self.calendar, meeting, started_at, None);
        //   (explicit event from StartRecordingForEvent wins; else the ONE event
        //    whose time contains the start instant, see calendar::sole_event_at)
        // if let Some(note) = self.note_for(meeting)? { store.bind_block(meeting, note.id)?; return }   // prepped event: no duplicate
        // let Some(setup) = self.setup.as_ref().filter(|s| s.create_on_record) else { return };
        // Loud (user chose: opens Obsidian so they can type during the meeting):
        // let note = self.create_note(setup, NewNote::from_meeting(..))?; store.bind_block(meeting, note.id)?; self.open(..)
        todo!()
    }

    /// Content may have changed. Quiet. No note → nothing (the export folder
    /// still covers unlinked meetings, unchanged).
    fn changed(&mut self, meeting: MeetingId) {
        // TODO:
        // let Some(note) = self.note_for(meeting)? else { return };
        // store.bind_block(meeting, note.id)?;      // a recording matched to a prepped event joins its note here
        // if let Some(setup) = &self.setup { let _ = self.sync_block(setup, meeting, Mode::Quiet, Force::No); }
        todo!()
    }

    /// Start-up and "turned back on": finish interrupted creates, then
    /// compare every bound block. Stops at the first transient error
    /// (Obsidian is closed; the rest would fail the same way) after marking
    /// the remaining differing blocks waiting, so the timer picks them up.
    fn catch_up(&mut self, mode: Mode) {
        // TODO: for note in store.uncreated_notes()? { ensure_created(.., Quiet) }
        //       for meeting in store.bound_meetings()? { sync_block(.., Quiet, Force::No) }
        todo!()
    }

    /// Timer: retry waiting blocks, quietly; stop at the first transient error.
    fn retry_waiting(&mut self) {
        todo!()
    }

    /// The meeting's note: its bound block's note, else the note prepped for
    /// its calendar event. This is the ONLY lookup; both "recording matched to
    /// an event uses that event's note" and "several recordings, one note"
    /// fall out of it.
    fn note_for(&self, meeting: MeetingId) -> Result<Option<VaultNote>, ObsidianError> {
        // TODO: store.vault_note_for_meeting(meeting) or else
        //       store.meeting(meeting).calendar_event.and_then(store.vault_note_for_event)
        todo!()
    }

    /// Render this meeting's block from the store; if its hash differs from
    /// `sent_hash` (or `force`), upsert it into the note.
    /// Meetings that are not `Ready` are skipped (nothing to show yet).
    fn sync_block(&mut self, setup: &ObsidianSetup, meeting: MeetingId, mode: Mode, force: Force) -> Result<(), ObsidianError> {
        // TODO:
        // let note = store.vault_note_for_meeting(meeting)?.expect("bound");
        // let loaded = Loaded::load(&store, meeting)?;  if !ready { return Ok(()) }
        // let attendees = event attendees if linked (calendar Get; empty on failure)
        // let block = block::render(&loaded, BlockId::new(&note.key, meeting));
        // let hash = block::hash(&block);
        // if force == Force::No && store.sent_hash(meeting)?.as_deref() == Some(&hash) { return Ok(()) }
        // let cli = match mode {
        //     Quiet => { if self.active_vault(setup)? != note.vault { return self.waiting(meeting, "Open the “{vault}” vault in Obsidian") } ;
        //                Cli::new(&setup.program, Some(&VaultName(note.vault))) }       // the note's own vault, never the setting
        //     Loud  => self.running(setup, Some(&VaultName(note.vault)), Loud)?,
        // };
        // let note = if note.created { note } else { self.ensure_created_with(&cli, note)? };
        // let payload = Payload::Upsert { key: note.key, path_hint: note.path,
        //     properties: Properties { day: block::day(meeting.started_at), people: block::people(Some(&loaded), &attendees), calendar_event },
        //     block };
        // match self.apply(&cli, &payload) {
        //     Ok(applied) => { store.block_sent(meeting, &hash, &applied.path)?; emit LinkChanged; Ok(()) }
        //     Err(NoteGone) => { store.forget_vault_note(note.id)?; emit LinkChanged; emit Failed (Loud) ; Err(NoteGone) }
        //     Err(e) if e.is_transient() => { store.block_waiting(meeting, &e.to_string())?; emit LinkChanged; Err(e) }
        //     Err(e) => { store.block_waiting(..)?; emit Failed{Meeting(meeting), e} even when Quiet
        //                 (markers damaged / vault gone need the user); Err(e) }
        // }
        todo!()
    }

    /// Make a new note. Order (graft from candidate B):
    /// 1. resolve the vault name (active vault if the setting is blank),
    /// 2. pick a path that `cli.exists` says is free (`create` would silently
    ///    write `Name 1.md` instead; spike),
    /// 3. insert the `vault_notes` row with a fresh random key, `created = 0`
    ///    (UNIQUE(calendar_event) refuses a second note for one event before
    ///    any file exists),
    /// 4. `ensure_created`.
    fn create_note(&mut self, setup: &ObsidianSetup, new: NewNote) -> Result<VaultNote, ObsidianError> {
        // TODO:
        // let cli = Cli::new(&setup.program, setup.vault.as_ref());
        // let vault = cli.vault_name()?;
        // let base = format!("{}/{}", setup.folder, setup.name.render(new.start, &new.title));
        // let path = first of "base.md", "base 2.md", ... where !cli.exists(p)?
        // let note = store.insert_vault_note(&new_key(), &vault, &path, new.event.as_deref())?;
        // self.ensure_created(setup, note)
        todo!()
    }

    /// Run the exclusive in-app create for a row with `created = 0`.
    /// Idempotent:
    /// - the file at `path` (or anywhere, by key) already carries the key →
    ///   it was created before a crash: mark created;
    /// - no file → template text (`template:read name=… title=<file base
    ///   name> resolve`; spike: resolves {{date}}/{{time}}/{{title}}) plus
    ///   Monday's frontmatter (key, date link, people, calendar event) and
    ///   `## Notes` when the template leaves no heading, written by ONE
    ///   `app.vault.create` (fails if the path exists);
    /// - `path-taken` (a keyless file appeared at `path`) → pick the next free
    ///   name, `move_uncreated_note`, try again (bounded).
    /// A row with `created = 1` is returned as is.
    fn ensure_created(&mut self, setup: &ObsidianSetup, note: VaultNote) -> Result<VaultNote, ObsidianError> {
        // TODO:
        // let cli = Cli::new(&setup.program, Some(&VaultName(note.vault.clone())));
        // let template = match &setup.template { Some(t) => Some(cli.template(t, base_name(&note.path))?), None => None };
        // match self.apply(&cli, &Payload::Create { key, path: note.path, template, properties }) {
        //     Ok(applied) => { store.note_created(note.id, &applied.path)?; Ok(note with created = true, path = applied.path) }
        //     Err(Refused("path-taken")) => next name …
        //     Err(e) => Err(e)
        // }
        todo!()
    }

    /// Write script + payload to temp files, run the loader through `eval`,
    /// parse note.js's JSON result into `Applied` or an `ObsidianError`
    /// (`note-gone` → NoteGone, `path-taken` / `markers-damaged` /
    /// `owned-by-other` → Refused with a plain message). Temp files are
    /// removed afterwards.
    fn apply(&self, cli: &Cli<'_>, payload: &Payload) -> Result<Applied, ObsidianError> {
        // TODO:
        // std::fs::write(temp/"note.js", include_str!("note.js"))  (once per process)
        // std::fs::write(temp/"payload-<n>.json", serde_json::to_vec(payload))
        // let loader = Loader::new(&script, &payload_path)?;
        // let json = cli.eval(&loader)?;              // "=> {...}" already stripped by cli
        // match serde_json::from_str::<Applied | Refusal>(&json) ...
        todo!()
    }

    /// A CLI for `vault`, with Obsidian up. Loud: if `version()` says
    /// NotRunning, open `obsidian://open?vault=<v>` (or `obsidian://open`)
    /// with the system opener (xdg-open / `cmd /c start ""`), then poll
    /// `version()` every 250 ms up to LAUNCH_WAIT. Also enforces TooOld.
    fn running<'s>(&self, setup: &'s ObsidianSetup, vault: Option<&'s VaultName>, mode: Mode) -> Result<Cli<'s>, ObsidianError> {
        todo!()
    }

    /// Name of the active vault, asked WITHOUT `vault=` so it never opens a
    /// window. Quiet writes go ahead only into this vault.
    fn active_vault(&self, setup: &ObsidianSetup) -> Result<String, ObsidianError> {
        todo!()
    }

    /// `open path=` the note in its own vault; returns its current path.
    fn open(&self, setup: &ObsidianSetup, note: &VaultNote) -> Result<String, ObsidianError> {
        todo!()
    }

    /// CalendarRequest::Get with a short timeout (like CALENDAR_MATCH_WAIT).
    fn calendar_event(&self, id: &str) -> Result<CalendarEvent, ObsidianError> {
        todo!()
    }
}

/// Whether to write even when the hash matches. Only Send forces: the user
/// asked, and may have deleted the block by hand.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Force {
    Yes,
    No,
}

/// What a new note is made from.
struct NewNote {
    title: String,
    start: SystemTime,
    event: Option<String>,
    attendees: Vec<String>,
}

/// note.js's success reply. `path` is where the note is NOW (after any
/// rename/move), stored back as the next hint.
#[derive(serde::Deserialize)]
struct Applied {
    path: String,
    vault: String,
}

/// Random hidden id, `mn-` + 16 hex digits. Random rather than derived from
/// the meeting id so a fresh database never collides with old notes.
fn new_key() -> String {
    todo!("two RandomState hashes of (SystemTime::now, counter) → 64 bits hex")
}
