//! SKETCH OF CHANGES to crates/core/src/engine.rs (not the whole file).

// ---- Command: new variants ----
pub enum Command {
    // ...existing...

    /// Starts recording for a calendar event (#33): the title, and the
    /// event's occurrence id, which is stored on the meeting when it is
    /// created (`meetings.calendar_event`). Replaces the shell's
    /// `pending_event` / `recording_event` / `event_meetings` juggling.
    StartRecordingForEvent { title: String, event: String },

    /// Writes to Obsidian this way from now on (D17). `None` turns it off;
    /// nothing is lost: turning it back on compares every linked block.
    UseObsidian(Option<ObsidianSetup>),
    /// Creates (or opens) the note for a calendar event. Outcome:
    /// `Event::Obsidian(NoteOpened | Failed)`.
    PrepNote(String),
    /// Creates or updates the meeting's note and opens it. Same outcome.
    SendToObsidian(MeetingId),
}

// ---- Event: one new variant ----
pub enum Event {
    // ...existing...
    /// The Obsidian thread's news (see `obsidian::ObsidianEvent`).
    Obsidian(ObsidianEvent),
}

// ---- Config ----
impl Config {
    /// Starts with Obsidian on (desktop shells pass the setup from settings).
    pub fn with_obsidian(mut self, setup: Option<ObsidianSetup>) -> Self {
        todo!()
    }
}

// ---- Engine: one read-reply method, like request_calendar_events ----
impl Engine {
    /// The vault's templates for Settings. Run off the UI lock by the caller.
    pub fn obsidian_templates(&self) -> Receiver<Result<Vec<String>, ObsidianError>> {
        todo!("send ObsidianRequest::Templates(reply)")
    }
}

// ---- CalendarRequest: Match returns the event; new Get ----
enum CalendarRequest {
    // ...
    /// Unchanged: best-matching TITLE for a span (auto-titling).
    Match { /* as today */ },
    /// The one event occurrence for a start instant or a span
    /// (`calendar::sole_event_at` / `sole_event_over`), for linking.
    Sole {
        start: SystemTime,
        end: Option<SystemTime>,
        reply: SyncSender<Result<Option<CalendarEvent>, CalendarError>>,
    },
    /// One event occurrence by id, with attendees (Prep note).
    Get {
        id: String,
        reply: SyncSender<Result<Option<CalendarEvent>, CalendarError>>,
    },
}

// ---- EngineThread::new: spawn the Obsidian thread next to notes/calendar ----
// let (obsidian, obsidian_queue) = mpsc::channel();
// thread "monday-obsidian": run_obsidian(&config.data_dir, config.obsidian.clone(),
//                                        &obsidian_queue, &events, &calendar, &cancel)
// `obsidian: Sender<ObsidianRequest>` is cloned into:
//   - the engine thread: on RecordingStarted → Started(id); on UseObsidian/PrepNote/SendToObsidian → Use/Prep/Send
//   - the processor: on MeetingReady and Redone → Changed(id)   (beside NotesRequest::Ready)
//   - the notes thread: after NotesReady → Changed(id)
// Sending to a dead thread is ignored, as for notes.

// ---- start: StartRecordingForEvent creates the meeting with its event ----
// store.create_meeting(started_at, Some(&event))   // create_meeting gains `calendar_event: Option<&str>`

/// Links a meeting to its calendar event unless it has one. Two callers:
/// the Obsidian worker at recording start (`end = None`: the start instant,
/// so a prepped event is found BEFORE auto-create decides) and
/// `auto_title_from_calendar` after processing (`end = Some(ended_at)`).
/// Uses `CalendarRequest::Sole`: no link unless exactly one occurrence fits.
/// Limitation (kept visible, all candidates agree): an occurrence moved after
/// prepping gets a new id, so its recording does not find the old prep note;
/// the user can Send to Obsidian. No guessing by title.
pub(crate) fn link_to_calendar(
    store: &Store,
    calendar: &Sender<CalendarRequest>,
    meeting: MeetingId,
    start: SystemTime,
    end: Option<SystemTime>,
) -> Option<CalendarEvent> {
    // TODO: if store.meeting(meeting).calendar_event is set → return (explicit wins)
    //       Sole{start,end} with CALENDAR_MATCH_WAIT; Some(event) → store.set_calendar_event_if_unset
    todo!()
}

// auto_title_from_calendar: titling keeps `Match` and its title-ambiguity
// rule, unchanged; then, separately, `link_to_calendar(.., Some(ended_at))`.
