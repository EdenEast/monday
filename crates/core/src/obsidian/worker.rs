//! The `monday-obsidian` thread: the one actor that talks to Obsidian, and
//! the one writer of the `vault_notes` and `vault_blocks` tables.
//!
//! One thread handles every request in turn, so "Prep note clicked while
//! auto-create runs for the same event" cannot make two notes: the second
//! request finds the first note in the store.
//!
//! Desired vs applied, by comparison: a block is written when the hash of
//! the block rendered from the store now differs from the hash last
//! confirmed. Requests are only hints to compare, and start-up compares
//! every bound block. So a lost hint, a crash or a duplicate hint costs at
//! most one more upsert, which changes nothing the second time.
//!
//! Note creation needs no journal: the `vault_notes` row is inserted first,
//! then one exclusive in-app create writes a file that carries the hidden
//! key from its first byte. A retry finds the keyed file or creates it; it
//! never makes a second note.
//!
//! Loud and quiet: a user action (Prep note, Send to Obsidian, auto-create
//! at recording start) is loud. It may start Obsidian, reports failures,
//! and opens the note. Background writes are quiet. They never start
//! Obsidian and never name a vault that is not the active one, since that
//! opens a window; they leave the block waiting and retry.

use std::collections::hash_map::RandomState;
use std::hash::{BuildHasher as _, Hasher as _};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, SyncSender};
use std::time::{Duration, Instant, SystemTime};

use serde::Deserialize;

use super::block::{self, Payload, Properties};
use super::cli::{Cli, Loader};
use super::{ObsidianError, ObsidianEvent, ObsidianSetup, Subject, VaultName};
use crate::calendar::Find;
use crate::data_dir::DataDir;
use crate::engine::{CalendarLookup, Event};
use crate::meeting::{MeetingId, MeetingState};
use crate::store::{Store, StoreError, VaultNote};
use crate::transcript::{Loaded, meeting_title};

/// Work for the Obsidian thread.
pub(crate) enum ObsidianRequest {
    /// Settings changed. `None` turns it off; nothing is lost, as turning
    /// it back on compares every block again.
    Use(Option<ObsidianSetup>),
    /// Prep note on a calendar event occurrence. Loud.
    Prep(String),
    /// Send to Obsidian on a meeting. Loud.
    Send(MeetingId),
    /// A recording started: link it to its calendar event, join the event's
    /// note, or make a note if the setting says so.
    Started(MeetingId),
    /// The meeting's content may have changed. A hint to compare. Quiet.
    Changed(MeetingId),
    /// The vault's templates, for Settings.
    Templates(SyncSender<Result<Vec<String>, ObsidianError>>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mode {
    Loud,
    Quiet,
}

/// How often waiting blocks are retried. A probe takes about 10 ms when
/// Obsidian is closed.
const RETRY_EVERY: Duration = Duration::from_secs(30);
/// How long to wait with nothing waiting: any request wakes the thread.
const IDLE: Duration = Duration::from_secs(3600);
/// How long a loud action waits for Obsidian to start. The spike's first
/// answer came about 1.1 s after launch.
const LAUNCH_WAIT: Duration = Duration::from_secs(20);
const LAUNCH_POLL: Duration = Duration::from_millis(250);
/// How many names to try when files already take the planned one.
const NAME_TRIES: u32 = 20;
/// The script `note.js`, written next to each payload.
const SCRIPT: &str = include_str!("note.js");

pub(crate) fn run_obsidian(
    data_dir: &DataDir,
    setup: Option<ObsidianSetup>,
    queue: &Receiver<ObsidianRequest>,
    events: &SyncSender<Event>,
    calendar: &CalendarLookup,
    cancel: &AtomicBool,
) {
    let store = match Store::open(data_dir) {
        Ok(store) => store,
        Err(error) => {
            log::error!("the Obsidian thread cannot open the store: {error}");
            for request in queue {
                if let ObsidianRequest::Templates(reply) = request {
                    let _ = reply.send(Err(ObsidianError::Refused(error.to_string())));
                }
            }
            return;
        }
    };
    let mut worker = Worker {
        setup,
        store,
        events,
        calendar,
        cancel,
        scratch: data_dir.root().join("obsidian"),
        payloads: 0,
    };
    worker.catch_up();
    loop {
        let wait = if worker.setup.is_some()
            && worker.store.waiting_meetings().is_ok_and(|w| !w.is_empty())
        {
            RETRY_EVERY
        } else {
            IDLE
        };
        match queue.recv_timeout(wait) {
            Ok(_) | Err(RecvTimeoutError::Timeout) if cancel.load(Ordering::Relaxed) => break,
            Ok(request) => worker.handle(request),
            Err(RecvTimeoutError::Timeout) => worker.retry_waiting(),
            Err(RecvTimeoutError::Disconnected) => break,
        }
    }
}

struct Worker<'a> {
    setup: Option<ObsidianSetup>,
    store: Store,
    events: &'a SyncSender<Event>,
    calendar: &'a CalendarLookup,
    cancel: &'a AtomicBool,
    /// Where script and payload files go for `eval`. Obsidian must be able
    /// to read them, so they are in Monday's data folder.
    scratch: PathBuf,
    payloads: u64,
}

impl From<StoreError> for ObsidianError {
    fn from(error: StoreError) -> Self {
        Self::Refused(format!("Monday's database: {error}"))
    }
}

impl Worker<'_> {
    fn emit(&self, event: ObsidianEvent) {
        let _ = self.events.send(Event::Obsidian(event));
    }

    fn handle(&mut self, request: ObsidianRequest) {
        match request {
            ObsidianRequest::Use(setup) => {
                // Turned on, or the transcript switched: existing blocks may
                // need a rewrite. The other settings are only for new notes.
                let compare = setup.as_ref().is_some_and(|new| {
                    self.setup
                        .as_ref()
                        .is_none_or(|old| old.include_transcript != new.include_transcript)
                });
                self.setup = setup;
                if compare {
                    self.catch_up();
                }
            }
            ObsidianRequest::Templates(reply) => {
                let _ = reply.send(self.templates());
            }
            ObsidianRequest::Prep(event) => {
                self.loud(Subject::Event(event.clone()), |w, setup| {
                    w.prep(setup, &event)
                });
            }
            ObsidianRequest::Send(meeting) => {
                self.loud(Subject::Meeting(meeting), |w, setup| w.send(setup, meeting));
            }
            ObsidianRequest::Started(meeting) => self.started(meeting),
            ObsidianRequest::Changed(meeting) => self.changed(meeting),
        }
    }

    /// Runs a user action: it ends in exactly one `NoteOpened` or `Failed`.
    fn loud(
        &mut self,
        subject: Subject,
        action: impl FnOnce(&mut Self, &ObsidianSetup) -> Result<String, ObsidianError>,
    ) {
        let result = match self.setup.clone() {
            None => Err(ObsidianError::Off),
            Some(setup) => action(self, &setup),
        };
        self.emit(match result {
            Ok(path) => ObsidianEvent::NoteOpened { subject, path },
            Err(error) => {
                log::warn!("Obsidian: {error}");
                ObsidianEvent::Failed { subject, error }
            }
        });
    }

    fn templates(&self) -> Result<Vec<String>, ObsidianError> {
        let setup = self.setup.as_ref().ok_or(ObsidianError::Off)?;
        let cli = Cli::new(&setup.program, setup.vault.as_ref());
        cli.version()?;
        cli.templates()
    }

    /// Prep note: makes the event's note, or opens it if it exists.
    fn prep(&mut self, setup: &ObsidianSetup, event_id: &str) -> Result<String, ObsidianError> {
        if let Some(note) = self.store.vault_note_for_event(event_id)? {
            match self.ready_note(setup, note, Mode::Loud) {
                Err(ObsidianError::NoteGone) => {}
                other => return other.and_then(|note| Self::open(setup, &note)),
            }
        }
        let event = self
            .calendar
            .find(Find::Id(event_id.to_owned()))
            .ok_or(ObsidianError::EventGone)?;
        let note = self.new_note(setup, &event.title, event.start, Some(&event.id))?;
        let note = self.ready_note(setup, note, Mode::Loud)?;
        Self::open(setup, &note)
    }

    /// Send to Obsidian: makes the meeting's note if it has none, writes
    /// its block even if Monday thinks it is there (the user may have
    /// deleted it), and opens the note.
    fn send(&mut self, setup: &ObsidianSetup, meeting: MeetingId) -> Result<String, ObsidianError> {
        for _ in 0..2 {
            let note = match self.note_for(meeting)? {
                Some(note) => note,
                None => self.note_for_meeting(setup, meeting)?,
            };
            self.store.bind_block(meeting, note.id)?;
            let note = match self.ready_note(setup, note, Mode::Loud) {
                // Deleted from the vault: forgotten, so the next try makes
                // a fresh note.
                Err(ObsidianError::NoteGone) => continue,
                other => other?,
            };
            match self.sync_block(setup, meeting, Mode::Loud, true) {
                Err(ObsidianError::NoteGone) => continue,
                Err(error) => return Err(error),
                Ok(()) => {}
            }
            let note = self.store.vault_note_for_meeting(meeting)?.unwrap_or(note);
            return Self::open(setup, &note);
        }
        Err(ObsidianError::NoteGone)
    }

    /// A recording started.
    fn started(&mut self, meeting: MeetingId) {
        if let Err(error) = self.started_inner(meeting) {
            log::warn!("Obsidian, meeting {meeting}: {error}");
        }
    }

    fn started_inner(&mut self, meeting: MeetingId) -> Result<(), ObsidianError> {
        let Some(row) = self.store.meeting(meeting)? else {
            return Ok(());
        };
        // Started from the calendar: already linked. Otherwise, the one
        // event on now. This runs whether or not Obsidian is set up, since
        // the schedule shows which events have recordings.
        if self.store.calendar_event(meeting)?.is_none()
            && let Some(event) = self.calendar.find(Find::At(row.started_at))
        {
            self.store.set_calendar_event_if_unset(meeting, &event.id)?;
        }
        if let Some(note) = self.note_for(meeting)? {
            self.store.bind_block(meeting, note.id)?;
            self.emit(ObsidianEvent::LinkChanged { meeting });
            return Ok(());
        }
        if self.setup.as_ref().is_some_and(|s| s.create_on_record) {
            self.loud(Subject::Meeting(meeting), |w, setup| {
                let note = w.note_for_meeting(setup, meeting)?;
                w.store.bind_block(meeting, note.id)?;
                w.emit(ObsidianEvent::LinkChanged { meeting });
                let note = w.ready_note(setup, note, Mode::Loud)?;
                Self::open(setup, &note)
            });
        }
        Ok(())
    }

    /// Content may have changed. No note: nothing to do.
    fn changed(&mut self, meeting: MeetingId) {
        let result = (|| {
            let Some(note) = self.note_for(meeting)? else {
                return Ok(());
            };
            // A recording linked to a prepped event joins its note here.
            self.store.bind_block(meeting, note.id)?;
            match self.setup.clone() {
                Some(setup) => self.sync_block(&setup, meeting, Mode::Quiet, false),
                None => Ok(()),
            }
        })();
        if let Err(error) = result {
            log::info!("Obsidian, meeting {meeting}: {error}");
        }
    }

    /// Start-up, "turned back on", and the transcript turned on or off:
    /// finish interrupted creates, then compare every bound block. Only
    /// differing blocks touch Obsidian.
    fn catch_up(&mut self) {
        let Some(setup) = self.setup.clone() else {
            return;
        };
        for note in self.store.uncreated_notes().unwrap_or_default() {
            if let Err(error) = self.ready_note(&setup, note, Mode::Quiet) {
                log::info!("Obsidian: an unfinished note waits: {error}");
            }
        }
        for meeting in self.store.bound_meetings().unwrap_or_default() {
            let _ = self.sync_block(&setup, meeting, Mode::Quiet, false);
        }
    }

    fn retry_waiting(&mut self) {
        let Some(setup) = self.setup.clone() else {
            return;
        };
        for meeting in self.store.waiting_meetings().unwrap_or_default() {
            if let Err(error) = self.sync_block(&setup, meeting, Mode::Quiet, false)
                && error.is_transient()
            {
                // The rest would fail the same way.
                break;
            }
        }
    }

    /// The meeting's note: its block's note, else its calendar event's.
    fn note_for(&self, meeting: MeetingId) -> Result<Option<VaultNote>, ObsidianError> {
        if let Some(note) = self.store.vault_note_for_meeting(meeting)? {
            return Ok(Some(note));
        }
        match self.store.calendar_event(meeting)? {
            Some(event) => Ok(self.store.vault_note_for_event(&event)?),
            None => Ok(None),
        }
    }

    /// A new note for a meeting, named from its title and start.
    fn note_for_meeting(
        &mut self,
        setup: &ObsidianSetup,
        meeting: MeetingId,
    ) -> Result<VaultNote, ObsidianError> {
        let row = self
            .store
            .meeting(meeting)?
            .ok_or_else(|| ObsidianError::Refused("That meeting was deleted.".into()))?;
        let event = self.store.calendar_event(meeting)?;
        self.new_note(
            setup,
            &meeting_title(&row),
            row.started_at,
            event.as_deref(),
        )
    }

    /// Inserts a new note's row, before any file exists. Loud: needs the
    /// vault's name, so it may start Obsidian.
    fn new_note(
        &mut self,
        setup: &ObsidianSetup,
        title: &str,
        start: SystemTime,
        event: Option<&str>,
    ) -> Result<VaultNote, ObsidianError> {
        self.ready(setup, setup.vault.as_ref(), Mode::Loud)?;
        let vault = Cli::new(&setup.program, setup.vault.as_ref()).vault_name()?;
        let name = setup.name.render(start, title);
        let path = match setup.folder.as_str() {
            "" => format!("{name}.md"),
            folder => format!("{folder}/{name}.md"),
        };
        Ok(self
            .store
            .insert_vault_note(&new_key(), &vault, &path, &block::day(start), event)?)
    }

    /// The note, created in the vault and at its current path. Creates it
    /// if its row is not marked created (idempotent), else locates it.
    /// `NoteGone`: the user deleted it, and Monday has forgotten it.
    fn ready_note(
        &mut self,
        setup: &ObsidianSetup,
        note: VaultNote,
        mode: Mode,
    ) -> Result<VaultNote, ObsidianError> {
        let vault = vault_of(&note)?;
        self.ready(setup, Some(&vault), mode)?;
        let cli = Cli::new(&setup.program, Some(&vault));
        if note.created {
            return match self.apply(
                &cli,
                &Payload::Locate {
                    key: &note.key,
                    path_hint: &note.path,
                },
            ) {
                Ok(Applied::At(path)) => Ok(VaultNote { path, ..note }),
                Ok(Applied::PathTaken) => Err(unexpected("path-taken")),
                Err(ObsidianError::NoteGone) => {
                    self.store.forget_vault_note(note.id)?;
                    Err(ObsidianError::NoteGone)
                }
                Err(error) => Err(error),
            };
        }
        let people = note
            .calendar_event
            .as_ref()
            .and_then(|event| self.calendar.find(Find::Id(event.clone())))
            .map(|event| event.attendees)
            .unwrap_or_default();
        let properties = Properties {
            day: note.day.clone(),
            people,
            calendar_event: note.calendar_event.clone(),
        };
        let stem = note
            .path
            .strip_suffix(".md")
            .unwrap_or(&note.path)
            .to_owned();
        let mut path = note.path.clone();
        for n in 2..NAME_TRIES + 2 {
            let template = match &setup.template {
                Some(name) => Some(cli.template(name, base_name(&path))?),
                None => None,
            };
            let payload = Payload::Create {
                key: &note.key,
                path: &path,
                template: template.as_deref(),
                properties: &properties,
            };
            match self.apply(&cli, &payload)? {
                Applied::At(at) => {
                    self.store.note_created(note.id, &at)?;
                    return Ok(VaultNote {
                        path: at,
                        created: true,
                        ..note
                    });
                }
                // A file of the user's has the name: never overwrite it.
                Applied::PathTaken => {
                    path = format!("{stem} {n}.md");
                    self.store.move_uncreated_note(note.id, &path)?;
                }
            }
        }
        Err(ObsidianError::Refused(format!(
            "Files already use the name “{}” and the next {NAME_TRIES}.",
            base_name(&note.path)
        )))
    }

    /// Renders the meeting's block and writes it if it differs from what
    /// Monday last wrote, or if `force`. Meetings still recording or
    /// processing are skipped: their block is written when they are ready.
    fn sync_block(
        &mut self,
        setup: &ObsidianSetup,
        meeting: MeetingId,
        mode: Mode,
        force: bool,
    ) -> Result<(), ObsidianError> {
        let Some(note) = self.store.vault_note_for_meeting(meeting)? else {
            return Ok(());
        };
        let loaded = Loaded::load(&self.store, meeting)?;
        if !matches!(loaded.meeting.state, MeetingState::Ready { .. }) {
            return Ok(());
        }
        let block = block::render(&loaded, &note.key, meeting, setup.include_transcript);
        let hash = block.hash();
        if !force && note.created && self.store.confirmed_hash(meeting)? == Some(hash.clone()) {
            return Ok(());
        }
        let before = self.store.note_link(meeting)?;
        match self.write_block(setup, note, &loaded, &block, mode) {
            Ok(path) => {
                self.store.block_sent(meeting, &hash, &path)?;
                self.emit(ObsidianEvent::LinkChanged { meeting });
                Ok(())
            }
            Err(ObsidianError::NoteGone) => {
                // `ready_note` forgot the note, or `note.js` found no note
                // with its key; either way the block has nowhere to go.
                if let Some(note) = self.store.vault_note_for_meeting(meeting)? {
                    self.store.forget_vault_note(note.id)?;
                }
                self.emit(ObsidianEvent::LinkChanged { meeting });
                if mode == Mode::Quiet {
                    self.emit(ObsidianEvent::Failed {
                        subject: Subject::Meeting(meeting),
                        error: ObsidianError::NoteGone,
                    });
                }
                Err(ObsidianError::NoteGone)
            }
            Err(error) => {
                let reason = error.to_string();
                self.store.block_waiting(meeting, &reason)?;
                self.emit(ObsidianEvent::LinkChanged { meeting });
                // Something only the user can fix: say so once, not on
                // every retry.
                let new_reason = !matches!(
                    &before,
                    Some(super::NoteLink::Waiting { reason: old, .. }) if *old == reason
                );
                if mode == Mode::Quiet && !error.is_transient() && new_reason {
                    self.emit(ObsidianEvent::Failed {
                        subject: Subject::Meeting(meeting),
                        error: error.clone(),
                    });
                }
                Err(error)
            }
        }
    }

    /// Writes one block into its note. Returns the note's path now.
    fn write_block(
        &mut self,
        setup: &ObsidianSetup,
        note: VaultNote,
        loaded: &Loaded,
        block: &block::Block,
        mode: Mode,
    ) -> Result<String, ObsidianError> {
        let meeting = loaded.meeting.id;
        let vault = vault_of(&note)?;
        // The upsert finds a created note by its key, wherever it is now.
        let note = if note.created {
            self.ready(setup, Some(&vault), mode)?;
            note
        } else {
            self.ready_note(setup, note, mode)?
        };
        let cli = Cli::new(&setup.program, Some(&vault));
        let properties = Properties {
            day: block::day(loaded.meeting.started_at),
            people: block::people(Some(loaded), &[]),
            calendar_event: self.store.calendar_event(meeting)?,
        };
        let payload = Payload::Upsert {
            key: &note.key,
            path_hint: &note.path,
            properties: &properties,
            block,
        };
        match self.apply(&cli, &payload)? {
            Applied::At(path) => Ok(path),
            Applied::PathTaken => Err(unexpected("path-taken")),
        }
    }

    /// Obsidian is up, and new enough, for `vault`. Loud: starts Obsidian
    /// if it is closed. Quiet: `vault` must be the active vault, checked
    /// without naming it, since naming a closed vault opens a window.
    fn ready(
        &self,
        setup: &ObsidianSetup,
        vault: Option<&VaultName>,
        mode: Mode,
    ) -> Result<(), ObsidianError> {
        match mode {
            Mode::Quiet => {
                let active = Cli::new(&setup.program, None);
                active.version()?;
                match vault {
                    Some(vault) if active.vault_name()? != vault.as_str() => {
                        Err(ObsidianError::VaultNotActive(vault.as_str().to_owned()))
                    }
                    _ => Ok(()),
                }
            }
            Mode::Loud => {
                let cli = Cli::new(&setup.program, vault);
                match cli.version() {
                    Err(ObsidianError::NotRunning) => {}
                    other => return other,
                }
                launch(vault);
                let deadline = Instant::now() + LAUNCH_WAIT;
                while Instant::now() < deadline && !self.cancel.load(Ordering::Relaxed) {
                    std::thread::sleep(LAUNCH_POLL);
                    match cli.version() {
                        Err(ObsidianError::NotRunning) => {}
                        other => return other,
                    }
                }
                Err(ObsidianError::NotRunning)
            }
        }
    }

    /// Opens the note in Obsidian. Returns its path.
    fn open(setup: &ObsidianSetup, note: &VaultNote) -> Result<String, ObsidianError> {
        let vault = vault_of(note)?;
        Cli::new(&setup.program, Some(&vault)).open(&note.path)?;
        Ok(note.path.clone())
    }

    /// Runs `note.js` on `payload` inside Obsidian.
    fn apply(&mut self, cli: &Cli<'_>, payload: &Payload<'_>) -> Result<Applied, ObsidianError> {
        let scratch_error = |error: std::io::Error| {
            ObsidianError::Refused(format!(
                "Monday could not write its temporary files: {error}"
            ))
        };
        std::fs::create_dir_all(&self.scratch).map_err(scratch_error)?;
        let script = self.scratch.join("note.js");
        std::fs::write(&script, SCRIPT).map_err(scratch_error)?;
        self.payloads += 1;
        let file = self.scratch.join(format!("payload-{}.json", self.payloads));
        let json = serde_json::to_vec(payload).map_err(|e| unexpected(&e.to_string()))?;
        std::fs::write(&file, json).map_err(scratch_error)?;
        let reply = Loader::new(&script, &file).and_then(|loader| cli.eval(&loader));
        let _ = std::fs::remove_file(&file);
        parse_reply(&reply?)
    }
}

/// What `note.js` did.
#[derive(Debug, PartialEq, Eq)]
enum Applied {
    /// Done; the note is at this path now.
    At(String),
    /// Create only: a file without the key has that path.
    PathTaken,
}

#[derive(Deserialize)]
struct Reply {
    ok: bool,
    path: Option<String>,
    error: Option<String>,
    detail: Option<String>,
}

fn parse_reply(json: &str) -> Result<Applied, ObsidianError> {
    let reply: Reply = serde_json::from_str(json).map_err(|_| {
        unexpected(&format!(
            "Obsidian answered “{}”",
            json.chars().take(200).collect::<String>()
        ))
    })?;
    let detail = reply.detail.unwrap_or_default();
    match (reply.ok, reply.path, reply.error.as_deref()) {
        (true, Some(path), _) => Ok(Applied::At(path)),
        (false, _, Some("path-taken")) => Ok(Applied::PathTaken),
        (false, _, Some("note-gone")) => Err(ObsidianError::NoteGone),
        (false, _, Some("markers-damaged")) => Err(ObsidianError::MarkersDamaged(detail)),
        (false, _, Some("owned-by-other")) => Err(ObsidianError::Refused(format!(
            "The note already belongs to another Monday note ({detail}), so Monday left it alone."
        ))),
        (_, _, error) => Err(unexpected(&format!(
            "{} {detail}",
            error.unwrap_or("no path")
        ))),
    }
}

fn unexpected(what: &str) -> ObsidianError {
    ObsidianError::Refused(format!("Monday's script in Obsidian failed: {what}"))
}

fn vault_of(note: &VaultNote) -> Result<VaultName, ObsidianError> {
    VaultName::new(&note.vault).ok_or_else(|| unexpected("a note with no vault"))
}

/// `calendar/meetings/2026-12-18 Standup.md` → `2026-12-18 Standup`.
fn base_name(path: &str) -> &str {
    let name = path.rsplit('/').next().unwrap_or(path);
    name.strip_suffix(".md").unwrap_or(name)
}

/// Asks the system to start Obsidian, through its `obsidian://` link. The
/// CLI does not start Obsidian itself (spike, Linux).
fn launch(vault: Option<&VaultName>) {
    let uri = match vault {
        Some(vault) => format!("obsidian://open?vault={}", percent_encode(vault.as_str())),
        None => "obsidian://open".to_owned(),
    };
    let (program, args): (&str, Vec<&str>) = if cfg!(windows) {
        ("cmd", vec!["/c", "start", "", &uri])
    } else if cfg!(target_os = "macos") {
        ("open", vec![&uri])
    } else {
        ("xdg-open", vec![&uri])
    };
    let never = AtomicBool::new(false);
    if let Err(error) =
        crate::process::run(program, &args, None, None, Duration::from_secs(10), &never)
    {
        log::warn!("could not start Obsidian with {program}: {error}");
    }
}

fn percent_encode(text: &str) -> String {
    text.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                (b as char).to_string()
            }
            _ => format!("%{b:02X}"),
        })
        .collect()
}

/// A random hidden id, `mn-` and 16 hex digits. Random rather than the
/// meeting id, so a fresh database never collides with old notes.
fn new_key() -> String {
    let mut hasher = RandomState::new().build_hasher();
    hasher.write_u128(
        SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos(),
    );
    format!("mn-{:016x}", hasher.finish())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn note_js_replies_are_read() {
        assert_eq!(
            parse_reply(r#"{"ok":true,"path":"a/b.md","vault":"Work"}"#),
            Ok(Applied::At("a/b.md".into()))
        );
        assert_eq!(
            parse_reply(r#"{"ok":false,"error":"path-taken","detail":"a.md"}"#),
            Ok(Applied::PathTaken)
        );
        assert_eq!(
            parse_reply(r#"{"ok":false,"error":"note-gone","detail":"mn-1"}"#),
            Err(ObsidianError::NoteGone)
        );
        assert_eq!(
            parse_reply(r#"{"ok":false,"error":"markers-damaged","detail":"a.md"}"#),
            Err(ObsidianError::MarkersDamaged("a.md".into()))
        );
        assert!(matches!(
            parse_reply("undefined"),
            Err(ObsidianError::Refused(_))
        ));
    }

    #[test]
    fn names_and_links_are_safe() {
        assert_eq!(
            base_name("calendar/meetings/2026-12-18 Standup.md"),
            "2026-12-18 Standup"
        );
        assert_eq!(base_name("Top.md"), "Top");
        assert_eq!(percent_encode("My Vault/é"), "My%20Vault%2F%C3%A9");
        let (a, b) = (new_key(), new_key());
        assert_ne!(a, b);
        assert!(a.starts_with("mn-") && a.len() == 19, "{a}");
    }
}
