//! SKETCH OF CHANGES to the Tauri shell. The shell stays thin (D6): it
//! forwards settings and two button commands, and shows what the core
//! reports. It never runs `obsidian` and holds no Obsidian state.

// ======================= settings.rs =======================

/// Obsidian section of Settings. Desktop only (`settings.mobile` hides it;
/// Android sends `UseObsidian(None)`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(default)]
pub struct ObsidianSettings {
    /// Empty: the active vault.
    pub vault: String,
    /// Default `calendar/meetings`.
    pub folder: String,
    /// Default `{date} {time} {title}`.
    pub name: String,
    pub template: Option<String>,
    pub create_on_record: bool,
}

impl ObsidianSettings {
    /// The boundary: strings → validated core types. An invalid folder or
    /// pattern is refused in `SettingsChange` (the dialog shows why) and never
    /// reaches the engine.
    pub fn setup(&self) -> Result<ObsidianSetup, String> {
        // TODO: VaultName::new, VaultFolder::parse, NamePattern::parse,
        //       program: PathBuf::from("obsidian")
        todo!()
    }
}

// Settings gains: `pub obsidian: ObsidianSettings,`
// SettingsChange gains: `Obsidian(ObsidianSettings)`; apply_settings arm:
//     state.settings.obsidian = s.clone(); send(Command::UseObsidian(Some(s.setup()?)))
// Shell::new: `config.with_obsidian(cfg!(desktop).then(|| settings.obsidian.setup().ok()).flatten())`
// export_folder: unchanged (brief).

// ======================= shell.rs =======================

impl Shell {
    /// Was: set `calendar.pending_event`, then send `StartRecordingTitled`.
    /// Now the event travels in the command and is stored on the meeting.
    pub fn start_recording_for_event(&self, title: String, event_id: Option<String>) {
        // TODO: start_recording_inner(Some(title), event_id) unchanged up to
        //       start_capture(title, event) which sends
        //       Command::StartRecordingForEvent { title, event } when event is Some.
        todo!()
    }
}

// on_engine_event: no Obsidian glue at all. The engine routes
// Ready/NotesReady/Redone to its own Obsidian thread. `export_ready` stays.

// ======================= state.rs =======================

// CalendarState loses `pending_event`, `recording_event`, `event_meetings`
// (and their tests move to the store: meetings_for_events).
//
// AppState::apply gains:
// Event::Obsidian(ObsidianEvent::Failed { subject, error }) =>
//     self.problem(obsidian_problem(&subject, &error))      // banner, D-problems
// Event::Obsidian(ObsidianEvent::LinkChanged { meeting }) =>
//     Reaction { reload: self.shown() == Some(meeting), .. }
// Event::Obsidian(ObsidianEvent::NoteOpened { .. }) => {}    // Obsidian is in front now

/// Problem text: what happened, then how to fix it, in plain words.
/// CliOff / NotInstalled say "In Obsidian, turn on Settings → General →
/// Command line interface, and make sure `obsidian` is on your PATH."
fn obsidian_problem(subject: &Subject, error: &ObsidianError) -> String {
    todo!()
}

// ======================= commands.rs (+ lib.rs generate_handler!) =======================

/// Prep note on a calendar event. Ids only (D21): the core resolves the
/// event, vault and path. Returns at once; the outcome is an event.
#[tauri::command(async)]
pub fn prep_obsidian_note(shell: State<'_, Shell>, event_id: String) {
    shell.send(Command::PrepNote(event_id));
}

/// Send to Obsidian on a meeting.
#[tauri::command(async)]
pub fn send_to_obsidian(shell: State<'_, Shell>, meeting: u64) {
    shell.send(Command::SendToObsidian(MeetingId::from(meeting)));
}

/// Templates for the Settings picker. Blocks this command's thread (async
/// command), never the UI mutex.
#[tauri::command(async)]
pub fn obsidian_templates(shell: State<'_, Shell>) -> Answer<Vec<String>> {
    // TODO: shell.engine(|e| e.obsidian_templates()).recv_timeout(5 s) → Answer
    todo!()
}

// ======================= views.rs =======================

// MeetingDetail gains `obsidian: Option<views::NoteLink>` from
// `store.note_link(meeting)` (read when the detail is loaded, like notes).
//
// CalendarListing: `event_meetings: BTreeMap<String, Vec<u64>>` from
// `store.meetings_for_events(ids)` (was one u64 from memory), and
// `event_notes: BTreeMap<String, String>` from `store.notes_for_events(ids)`.
// The recording view's `calendar_event_id` comes from `Meeting.calendar_event`.

#[derive(Debug, Clone, Serialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum NoteLink {
    Sent { vault: String, path: String },
    Waiting { vault: String, path: String, reason: String },
}
