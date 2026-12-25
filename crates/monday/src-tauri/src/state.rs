//! What the UI knows, built from engine events and store reads. No Tauri
//! types, so its rules are unit-tested; the window renders it.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use monday_core::capture::Notice;
use monday_core::dictation::{DictationError, DictationEvent};
use monday_core::meeting::{MeetingId, SegmentId, SpeakerId, Voice};
use monday_core::models::{Pack, Progress, SpeechModel};
use monday_core::notes::templates::Template;
use monday_core::obsidian::{ObsidianError, ObsidianEvent, Subject};
use monday_core::redo::Redo;
use monday_core::{Command, EngineError, Event};

use crate::chime::Chime;
use crate::dictation::{Again, Dictation, Next};

use crate::hotkeys::{PortalState, PortalTriggers, Shortcuts, ShortcutsMode};
use crate::library::{Library, Selection};
use crate::look::Look;
use crate::modes::Modes;
use crate::settings::{
    CalendarLinks, MOBILE, OWN_SHORTCUT, PerShortcut, Settings, SettingsChange, Shortcut,
    calendar_links_path, normalize_ollama_url, validate_shortcut,
};
use crate::settings_bundle::{ImportStrategy, ImportedModes, SettingsBundle, import_modes};
use crate::updates::UpdateState;

/// Problems kept for the user, newest first.
const MAX_PROBLEMS: usize = 5;

/// The models, as far as the UI knows.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ModelState {
    /// The packs whose files are all installed. A speech model's pack
    /// includes the files every speech model shares.
    pub installed: Vec<Pack>,
    /// The download running. One runs at a time.
    pub download: Option<(Pack, Progress)>,
    /// Additional packs waiting to download once the active one finishes.
    pub queued: Vec<Pack>,
    /// Speech model to activate automatically once its download finishes.
    pub pending_speech_switch: Option<SpeechModel>,
    /// The last download that failed, and why, until that pack downloads
    /// again.
    pub failed: Option<(Pack, String)>,
}

/// The recording in progress.
#[derive(Debug, Clone, PartialEq)]
pub struct Live {
    pub meeting: MeetingId,
    since: Instant,
    /// How long the pauses so far lasted.
    paused_for: Duration,
    /// Where on the meeting clock it is paused; `None` while capturing.
    paused_at: Option<Duration>,
    /// The user has seen the consent reminder and closed it (#18).
    pub reminder_dismissed: bool,
}

impl Live {
    fn new(meeting: MeetingId) -> Self {
        Self {
            meeting,
            since: Instant::now(),
            paused_for: Duration::ZERO,
            paused_at: None,
            reminder_dismissed: false,
        }
    }

    pub fn is_paused(&self) -> bool {
        self.paused_at.is_some()
    }

    /// Time recorded so far, on the meeting clock that the transcript
    /// times use: where it stopped while paused, otherwise the time since
    /// the start less the pauses.
    pub fn recorded(&self) -> Duration {
        self.paused_at
            .unwrap_or_else(|| self.since.elapsed().saturating_sub(self.paused_for))
    }
}

/// Where the player is in a meeting.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Playhead {
    pub meeting: MeetingId,
    /// On the meeting clock.
    pub at: Duration,
    /// False while paused.
    pub playing: bool,
    /// Explicit preview mode, including where to return in this meeting.
    pub example: Option<SpeakerPreview>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SpeakerPreview {
    pub speaker: SpeakerId,
    pub clip: crate::examples::Example,
    pub return_to: Option<Duration>,
}

impl Playhead {
    /// Ending a preview restores the previous meeting position, paused.
    pub fn after_example(self) -> Option<Self> {
        self.example?.return_to.map(|at| Self {
            at,
            playing: false,
            example: None,
            ..self
        })
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Processing {
    pub meeting: MeetingId,
    pub progress: f32,
}

/// A ready meeting having part of its processing done again.
#[derive(Debug, Clone, PartialEq)]
pub struct Redoing {
    pub meeting: MeetingId,
    pub redo: Redo,
    pub progress: f32,
}

/// The file being imported (#16).
#[derive(Debug, Clone, PartialEq)]
pub struct Import {
    /// Kept in Rust so retry can reopen the original audio file.
    pub file: PathBuf,
    /// The file name, for display.
    pub name: String,
    /// Transcription progress, from 0 to 1.
    pub progress: f32,
    /// Set once the file is a meeting; its speakers are then separated,
    /// with progress in [`AppState::processing`].
    pub meeting: Option<MeetingId>,
    pub cancelling: bool,
}

/// An import's final outcome, retained until dismissed or another import starts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ImportOutcome {
    Ready(MeetingId),
    Failed(String),
    Cancelled,
}

impl Import {
    /// One line on how the import is going.
    pub fn status(&self, processing: &[Processing]) -> String {
        if self.cancelling {
            return format!("Cancelling import of {}", self.name);
        }
        match self.meeting {
            None => format!("Importing {} · {:.0}%", self.name, self.progress * 100.0),
            Some(meeting) => {
                let progress = processing
                    .iter()
                    .find(|p| p.meeting == meeting)
                    .map_or(0.0, |p| p.progress);
                format!(
                    "Importing {} · separating speakers · {:.0}%",
                    self.name,
                    progress * 100.0
                )
            }
        }
    }
}

/// How a recording starts (#18).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Start {
    /// Play the start chime to its end, then start capture.
    AfterChime,
    /// Start capture at once.
    Now,
}

/// In-memory calendar feed state and session occurrence links (#33).
#[derive(Debug, Default)]
pub struct CalendarState {
    /// Temporary store for calendar subscription links, kept out of `settings.json`.
    pub links: CalendarLinks,
    /// Incremented whenever the active `CalendarSource` changes, so the UI
    /// refetches even when replacing one subscription link with another.
    pub source_seq: u64,
    /// Last successful calendar refresh summary, shown in Settings.
    pub status: Option<String>,
    /// When the calendar feed was last refreshed in this session.
    pub updated_at: Option<SystemTime>,
    /// Last feed read/fetch/parse error (never includes the URL).
    pub feed_error: Option<String>,
    /// Last URL input validation or link-save error, shown beside the URL field.
    pub url_error: Option<String>,
    /// Calendar event id for a recording that is currently starting up.
    pub pending_event: Option<String>,
    /// Calendar event id linked to the active recording, if started from the calendar.
    pub recording_event: Option<String>,
    /// Grows when a recording or an Obsidian note may have joined an event,
    /// so the schedule reads which ones did again.
    pub links_seq: u64,
}

impl CalendarState {
    fn clear_source_status(&mut self) {
        self.status = None;
        self.updated_at = None;
        self.feed_error = None;
    }
}

/// How the first-run welcome guide was requested at launch.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum WelcomeLaunch {
    /// Show only on a brand-new install (`!settings.setup_completed`).
    #[default]
    Auto,
    /// Force open on launch (`--welcome` / `MONDAY_WELCOME=1`) and save choices.
    Force,
    /// Force open on launch (`--welcome-preview` / `MONDAY_WELCOME=preview`)
    /// without overwriting saved settings.
    Preview,
}

#[derive(Debug)]
pub struct AppState {
    pub models: ModelState,
    /// A start is on its way: the chime is playing, or the engine is
    /// opening the devices. Ends when the recording starts or fails.
    pub starting: bool,
    pub recording: Option<Live>,
    /// The last meeting recorded in this session, kept on screen while it
    /// processes.
    pub last: Option<MeetingId>,
    pub processing: Vec<Processing>,
    /// Ready meetings being transcribed or having speakers found again.
    /// They stay ready meanwhile.
    pub redoing: Vec<Redoing>,
    /// The import in progress, from the moment it is asked for until its
    /// meeting is ready, it fails or it is cancelled.
    pub import: Option<Import>,
    pub import_result: Option<(Import, ImportOutcome)>,
    /// Every note template. Only the shell changes them.
    pub templates: Vec<Template>,
    /// Meetings whose notes are being written.
    pub writing_notes: Vec<MeetingId>,
    /// The last notes error, shown with its meeting until retry.
    pub notes_failure: Option<(MeetingId, String)>,
    /// Newest first.
    pub problems: Vec<String>,
    /// The latest capture notice, such as a device switch.
    pub notice: Option<String>,
    /// `None` while no meeting is being listened to.
    pub playhead: Option<Playhead>,
    pub library: Library,
    /// The settings in effect. Only the shell changes them.
    pub settings: Settings,
    /// In-memory calendar state and session occurrence links (#33).
    pub calendar: CalendarState,
    /// Why the last Obsidian settings were refused, shown beside them.
    pub obsidian_error: Option<String>,
    /// Why the system last refused each shortcut, if it did.
    pub hotkey_errors: PerShortcut<Option<String>>,
    /// The settings window is waiting for new keys for this shortcut, so
    /// no shortcut may act meanwhile.
    pub capturing_shortcut: Option<Shortcut>,
    /// How global shortcuts work on this machine.
    pub shortcuts_mode: ShortcutsMode,
    /// Whether the desktop portal can open a shortcut configuration dialog.
    pub can_configure_shortcuts: bool,
    /// Trigger descriptions currently bound in the XDG `GlobalShortcuts` portal.
    pub portal_triggers: PortalTriggers,
    /// Last portal-level shortcut error (e.g. initial binding dismissed).
    pub portal_error: Option<String>,
    /// Dictation into other apps.
    pub dictation: Dictation,
    /// Whether the launch flags forced the welcome guide open.
    pub welcome_launch: WelcomeLaunch,
    /// Dismissed for this session (e.g. closing preview on a fresh profile).
    pub welcome_dismissed: bool,
    /// A newer version of Monday, if one is found (ARCHITECTURE D28).
    pub update: UpdateState,
}

/// What the shell should do after an event, beyond re-rendering.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Reaction {
    /// Something went wrong that the user should see.
    pub show_window: bool,
    /// Meetings changed in the store and were re-read.
    pub reload: bool,
    /// A chime to play. Capture has already stopped (#18).
    pub chime: Option<Chime>,
    /// Dictated text to paste, or a command's rewrite to ask for.
    pub dictation: Option<Next>,
    /// Next queued model pack to start downloading once the previous one finishes.
    pub next_download: Option<Pack>,
    /// Speech model to switch to now that its download finished.
    pub activate_speech: Option<SpeechModel>,
}

impl AppState {
    pub fn new(
        installed: Vec<Pack>,
        library: Library,
        settings: Settings,
        templates: Vec<Template>,
    ) -> Self {
        Self {
            models: ModelState {
                installed,
                ..ModelState::default()
            },
            starting: false,
            recording: None,
            last: None,
            processing: Vec::new(),
            redoing: Vec::new(),
            import: None,
            import_result: None,
            templates,
            writing_notes: Vec::new(),
            notes_failure: None,
            problems: Vec::new(),
            notice: None,
            playhead: None,
            library,
            settings,
            calendar: CalendarState::default(),
            obsidian_error: None,
            hotkey_errors: PerShortcut::default(),
            capturing_shortcut: None,
            shortcuts_mode: ShortcutsMode::initial(),
            can_configure_shortcuts: false,
            portal_triggers: PortalTriggers::default(),
            portal_error: None,
            dictation: Dictation::default(),
            welcome_launch: WelcomeLaunch::Auto,
            welcome_dismissed: false,
            update: UpdateState::default(),
        }
    }

    /// Whether the first-run setup guide should show now.
    pub fn show_welcome(&self) -> bool {
        matches!(
            self.welcome_launch,
            WelcomeLaunch::Force | WelcomeLaunch::Preview
        ) || (!self.settings.setup_completed && !self.welcome_dismissed)
    }

    /// Whether the setup guide is open in non-destructive preview mode.
    pub fn welcome_preview(&self) -> bool {
        self.welcome_launch == WelcomeLaunch::Preview
    }

    /// Requests a model download, queueing it if another download is active.
    /// Returns `Some(pack)` when the engine should start downloading it now.
    pub fn request_download(&mut self, pack: Pack) -> Option<Pack> {
        if self.models.installed.contains(&pack) {
            return None;
        }
        if self
            .models
            .download
            .is_some_and(|(active, _)| active == pack)
        {
            return None;
        }
        if self.models.download.is_some() {
            if !self.models.queued.contains(&pack) {
                self.models.queued.push(pack);
            }
            return None;
        }
        self.models.queued.retain(|queued| *queued != pack);
        if self.models.failed.as_ref().is_some_and(|(m, _)| *m == pack) {
            self.models.failed = None;
        }
        // Mark the slot active right away so a second immediate request queues
        // behind this one instead of racing the engine's first progress event.
        self.models.download = Some((
            pack,
            Progress {
                done: 0,
                total: pack.files().iter().map(|f| f.size).sum(),
            },
        ));
        Some(pack)
    }

    /// Drops any queued follow-up downloads (for example when the user cancels).
    pub fn clear_download_queue(&mut self) {
        self.models.queued.clear();
    }

    /// Pops the next queued pack that is not already installed.
    fn take_next_download(&mut self) -> Option<Pack> {
        while !self.models.queued.is_empty() {
            let next = self.models.queued.remove(0);
            if let Some(pack) = self.request_download(next) {
                return Some(pack);
            }
        }
        None
    }

    /// The meeting on screen: none when explicitly closed, otherwise the one
    /// selected, or else the live one, the last one recorded, or the newest.
    pub fn shown(&self) -> Option<MeetingId> {
        match self.library.selection {
            Selection::None => None,
            Selection::Meeting(id) if self.library.contains(id) => Some(id),
            Selection::Meeting(_) | Selection::Auto => {
                [self.recording.as_ref().map(|live| live.meeting), self.last]
                    .into_iter()
                    .flatten()
                    .find(|&id| self.library.contains(id))
                    .or_else(|| Some(self.library.meetings.first()?.id))
            }
        }
    }

    /// Puts the player at a point in a meeting. False, and nothing changes,
    /// unless it is on screen: only that meeting has controls to stop it.
    pub fn place_player(&mut self, playhead: Playhead) -> bool {
        let shown = self.shown() == Some(playhead.meeting);
        if shown {
            self.playhead = Some(playhead);
        }
        shown
    }

    /// Resolve an example from stored speech, never from client-supplied bounds.
    pub fn example_player(
        &self,
        meeting: MeetingId,
        segment: SegmentId,
        at: Option<Duration>,
        playing: bool,
    ) -> Result<Playhead, String> {
        if self.shown() != Some(meeting)
            || self
                .recording
                .as_ref()
                .is_some_and(|live| live.meeting == meeting)
        {
            return Err("examples are available in the recorded meeting on screen".into());
        }
        let detail = self
            .library
            .load(meeting)
            .map_err(|e| e.to_string())?
            .ok_or("this meeting no longer exists")?;
        let speaker = detail
            .segments
            .iter()
            .find_map(|line| match line.voice {
                Voice::Remote(Some(speaker)) if line.id == segment => Some(speaker),
                _ => None,
            })
            .ok_or("this speaker example no longer exists")?;
        let clip = crate::examples::for_speaker(&detail.segments, &detail.pauses, speaker)
            .into_iter()
            .find(|clip| clip.segment == segment)
            .ok_or("this line has no speech example")?;
        let return_to = self
            .playhead
            .filter(|p| p.meeting == meeting)
            .and_then(|p| p.example.map_or(Some(p.at), |example| example.return_to));
        Ok(Playhead {
            meeting,
            at: at
                .unwrap_or(clip.span.start)
                .clamp(clip.span.start, clip.span.end()),
            playing,
            example: Some(SpeakerPreview {
                speaker,
                clip,
                return_to,
            }),
        })
    }

    pub fn is_recording(&self) -> bool {
        self.recording.is_some()
    }

    pub fn is_paused(&self) -> bool {
        self.recording.as_ref().is_some_and(Live::is_paused)
    }

    pub fn problem(&mut self, text: String) {
        self.problems.insert(0, text);
        self.problems.truncate(MAX_PROBLEMS);
    }

    /// What went wrong with Obsidian, and about what, in plain words.
    fn obsidian_problem(&self, subject: &Subject, error: &ObsidianError) -> String {
        match subject {
            Subject::Event(_) => format!("Could not prepare the meeting note. {error}"),
            Subject::Meeting(meeting) => {
                let title = self
                    .library
                    .meetings
                    .iter()
                    .find(|m| m.id == *meeting)
                    .map_or_else(
                        || format!("Meeting {meeting}"),
                        monday_core::transcript::meeting_title,
                    );
                format!("Could not send “{title}” to Obsidian. {error}")
            }
            Subject::Setup => format!("Obsidian: {error}"),
        }
    }

    #[expect(clippy::too_many_lines, reason = "one match over every event")]
    pub fn apply(&mut self, event: &Event) -> Reaction {
        let mut reaction = Reaction::default();
        if matches!(
            event,
            Event::RecordingStarted { .. }
                | Event::MeetingReady { .. }
                | Event::MeetingDeleted { .. }
                | Event::Obsidian(ObsidianEvent::NoteOpened { .. })
        ) {
            self.calendar.links_seq = self.calendar.links_seq.wrapping_add(1);
        }
        // A start that failed comes back as an error.
        if matches!(event, Event::RecordingStarted { .. } | Event::Error(_)) {
            self.starting = false;
            if matches!(event, Event::Error(_)) {
                self.calendar.pending_event = None;
            }
        }
        match event {
            Event::RecordingStarted { meeting } => {
                self.recording = Some(Live::new(*meeting));
                self.calendar.recording_event = self.calendar.pending_event.take();
                self.notice = None;
                // Show the live transcript.
                self.library.selection = Selection::Auto;
                reaction.reload = true;
            }
            // Already stored; the window reads it from there. A meeting's
            // Obsidian status and an event's note are re-read the same way,
            // and Obsidian itself is in front with the note.
            Event::Segment(_)
            | Event::Obsidian(
                ObsidianEvent::LinkChanged { .. } | ObsidianEvent::NoteOpened { .. },
            ) => {}
            Event::Notice(notice) => {
                if matches!(notice, Notice::NoDevice { .. } | Notice::Dropped { .. }) {
                    self.problem(notice.to_string());
                    reaction.show_window = true;
                }
                self.notice = Some(notice.to_string());
            }
            Event::RecordingPaused { meeting, at } => {
                if let Some(live) = self.live_mut(*meeting) {
                    live.paused_at = Some(*at);
                }
            }
            Event::RecordingResumed {
                meeting,
                paused_for,
            } => {
                if let Some(live) = self.live_mut(*meeting) {
                    live.paused_at = None;
                    live.paused_for += *paused_for;
                }
            }
            Event::MomentMarked { moment, .. } => {
                self.dictation.notify_idle(crate::dictation::Pill::Marked {
                    at: crate::views::ms(moment.at),
                });
            }
            Event::RecordingStopped { meeting } => {
                if let Some(live) = self.recording.take_if(|l| l.meeting == *meeting) {
                    self.last = Some(live.meeting);
                    self.calendar.recording_event = None;
                }
                self.set_progress(*meeting, 0.0);
                reaction.reload = true;
                reaction.chime = self.settings.chimes.then_some(Chime::Stop);
            }
            Event::Processing { meeting, progress } => self.set_progress(*meeting, *progress),
            Event::Redoing {
                meeting,
                redo,
                progress,
            } => {
                let entry = Redoing {
                    meeting: *meeting,
                    redo: *redo,
                    progress: *progress,
                };
                match self.redoing.iter_mut().find(|r| r.meeting == *meeting) {
                    Some(found) => *found = entry,
                    None => self.redoing.push(entry),
                }
            }
            Event::Redone { meeting, .. } => {
                self.redoing.retain(|r| r.meeting != *meeting);
                reaction.reload = true;
            }
            Event::RedoFailed {
                meeting,
                redo,
                error,
            } => {
                self.redoing.retain(|r| r.meeting != *meeting);
                self.problem(match redo {
                    Redo::Transcript => {
                        format!("Transcribing meeting {meeting} again failed: {error}")
                    }
                    Redo::Speakers => {
                        format!("Detecting speakers in meeting {meeting} again failed: {error}")
                    }
                });
            }
            Event::MeetingReady { meeting } => {
                self.processing.retain(|p| p.meeting != *meeting);
                reaction.reload = true;
                // Record the import outcome without changing the meeting being
                // read. The bottom bar offers to open the completed meeting.
                let just_recorded = self.last == Some(*meeting);
                self.end_import(*meeting, ImportOutcome::Ready(*meeting));
                if just_recorded
                    && self.library.selection == Selection::Auto
                    && !self.is_recording()
                {
                    self.library.selection = Selection::Meeting(*meeting);
                }
            }
            Event::MeetingFailed { meeting, error } => {
                self.processing.retain(|p| p.meeting != *meeting);
                if !self.end_import(*meeting, ImportOutcome::Failed(error.clone())) {
                    self.problem(format!("Processing meeting {meeting} failed: {error}"));
                }
                reaction.reload = true;
                reaction.show_window = true;
            }
            Event::MeetingChanged { .. } => reaction.reload = true,
            Event::MeetingDeleted { meeting } => {
                // A cancelled import can be deleted mid-processing.
                self.processing.retain(|p| p.meeting != *meeting);
                self.redoing.retain(|r| r.meeting != *meeting);
                self.notes_failure.take_if(|(id, _)| id == meeting);
                self.import_result
                    .take_if(|(_, outcome)| *outcome == ImportOutcome::Ready(*meeting));
                reaction.reload = true;
            }
            Event::Importing { file, progress } => {
                let name = file.file_name().map_or_else(
                    || file.display().to_string(),
                    |name| name.to_string_lossy().into_owned(),
                );
                if let Some(import) = &mut self.import {
                    import.progress = *progress;
                } else {
                    // Preserve the current meeting (or home view) even if the
                    // library's fallback would become the newly imported meeting.
                    if !self.is_recording() && self.library.selection == Selection::Auto {
                        self.library.selection =
                            self.shown().map_or(Selection::None, Selection::Meeting);
                    }
                    self.import_result = None;
                    self.import = Some(Import {
                        file: file.clone(),
                        name,
                        progress: *progress,
                        meeting: None,
                        cancelling: false,
                    });
                }
            }
            Event::Imported { meeting } => {
                if let Some(import) = &mut self.import {
                    import.meeting = Some(*meeting);
                    import.progress = 1.0;
                }
                reaction.reload = true;
            }
            Event::ImportCancelled => {
                if let Some(import) = self.import.take() {
                    self.import_result = Some((import, ImportOutcome::Cancelled));
                }
            }
            Event::ImportFailed { error } => {
                // MeetingFailed may already have retained this import (for
                // example, when cancellation cleanup failed).
                if let Some(import) = self.import.take() {
                    self.import_result = Some((import, ImportOutcome::Failed(error.clone())));
                } else if self.import_result.is_none() {
                    self.problem(format!("Could not import the file: {error}"));
                }
                reaction.show_window = true;
                // A cancelled import that could not be removed is now Failed.
                reaction.reload = true;
            }
            Event::WritingNotes { meeting } => {
                self.start_writing_notes(*meeting);
            }
            Event::NotesReady { meeting } => {
                self.writing_notes.retain(|m| m != meeting);
            }
            Event::NotesFailed { meeting, error } => {
                self.writing_notes.retain(|m| m != meeting);
                if self.library.contains(*meeting) {
                    self.notes_failure = Some((*meeting, error.clone()));
                }
            }
            Event::ModelDownload { pack, progress } => {
                self.models.download = Some((*pack, *progress));
                if self.models.failed.as_ref().is_some_and(|(m, _)| m == pack) {
                    self.models.failed = None;
                }
            }
            Event::ModelsReady(pack) => {
                self.models.download = None;
                self.models.failed = None;
                if !self.models.installed.contains(pack) {
                    self.models.installed.push(*pack);
                }
                if let Pack::Speech(speech) = *pack
                    && self.models.pending_speech_switch == Some(speech)
                {
                    reaction.activate_speech = Some(speech);
                }
                reaction.next_download = self.take_next_download();
            }
            Event::DownloadCancelled(_) => {
                self.models.download = None;
                self.models.queued.clear();
                self.models.pending_speech_switch = None;
            }
            Event::ModelsDeleted(pack) => self.models.installed.retain(|m| m != pack),
            Event::Rewrite(event) => reaction.dictation = self.dictation.apply_rewrite(event),
            Event::WriteAgain(event) => reaction.dictation = self.dictation.apply_again(event),
            Event::CalendarRefreshed { events } => {
                let word = if *events == 1 { "event" } else { "events" };
                self.calendar.status = Some(format!("Loaded {events} {word}."));
                self.calendar.updated_at = Some(SystemTime::now());
                self.calendar.feed_error = None;
            }
            Event::CalendarFailed { error } => {
                self.calendar.feed_error = Some(error.clone());
                self.calendar.status = None;
            }
            Event::Obsidian(ObsidianEvent::Failed { subject, error }) => {
                let text = self.obsidian_problem(subject, error);
                self.problem(text);
            }

            Event::Dictation(event) => {
                reaction.dictation = self.dictation.apply(event, &self.settings.modes);
                // The microphone has closed. A recording starting cancels
                // dictation, and must not record its chime.
                let closed = matches!(
                    event,
                    DictationEvent::Transcribing | DictationEvent::Cancelled
                );
                let quiet = self.starting || self.is_recording();
                reaction.chime = (closed && self.settings.chimes && !quiet).then_some(Chime::Stop);
            }
            Event::Error(EngineError::Download { pack, why }) => {
                self.models.download = None;
                self.models.queued.clear();
                self.models.pending_speech_switch = None;
                self.models.failed = Some((*pack, why.clone()));
                reaction.show_window = true;
            }
            Event::Error(error) => {
                // The files went missing since Monday started.
                if *error == EngineError::ModelsMissing {
                    let speech = Pack::Speech(self.settings.speech_model());
                    self.models.installed.retain(|m| *m != speech);
                }
                self.problem(error.to_string());
                reaction.show_window = true;
            }
        }
        if reaction.reload
            && let Err(error) = self.library.reload()
        {
            self.problem(format!("could not read meetings: {error}"));
        }
        reaction
    }

    /// Marks the meeting busy as soon as a request is queued.
    pub fn start_writing_notes(&mut self, meeting: MeetingId) {
        if !self.writing_notes.contains(&meeting) {
            self.writing_notes.push(meeting);
        }
        self.notes_failure.take_if(|(id, _)| *id == meeting);
    }

    /// Ends the import if `meeting` is its meeting. Says whether it was.
    fn end_import(&mut self, meeting: MeetingId, outcome: ImportOutcome) -> bool {
        let Some(import) = self
            .import
            .take_if(|import| import.meeting == Some(meeting))
        else {
            return false;
        };
        self.import_result = Some((import, outcome));
        true
    }

    pub fn is_importing(&self) -> bool {
        self.import.is_some()
    }

    /// Claim a failed import once, replacing only the unfinished meeting it
    /// owns. Repeated clicks cannot queue duplicate imports.
    pub fn retry_import(&mut self) -> Vec<Command> {
        if self.is_importing() {
            return Vec::new();
        }
        let Some((import, _)) = self
            .import_result
            .take_if(|(_, outcome)| matches!(outcome, ImportOutcome::Failed(_)))
        else {
            return Vec::new();
        };
        let mut commands = Vec::new();
        if let Some(meeting) = import.meeting {
            commands.push(Command::DeleteMeeting(meeting));
        }
        commands.push(Command::ImportFile(import.file));
        commands
    }

    /// The meeting being recorded, if it is `meeting`.
    fn live_mut(&mut self, meeting: MeetingId) -> Option<&mut Live> {
        self.recording.as_mut().filter(|l| l.meeting == meeting)
    }

    fn set_progress(&mut self, meeting: MeetingId, progress: f32) {
        match self.processing.iter_mut().find(|p| p.meeting == meeting) {
            Some(entry) => entry.progress = progress,
            None => self.processing.push(Processing { meeting, progress }),
        }
    }

    /// What starts a recording, or stops the one in progress.
    pub fn toggle_recording(&self) -> Command {
        if self.is_recording() {
            Command::StopRecording
        } else {
            Command::StartRecording
        }
    }

    /// The speech model in use can run: it and the shared models are
    /// installed.
    pub fn models_ready(&self) -> bool {
        self.models
            .installed
            .contains(&Pack::Speech(self.settings.speech_model()))
    }

    /// Claims the start of a recording. `None` while one is starting or
    /// recording, so a second press does nothing: it would play a chime
    /// into the recording, then fail. `sound` is false where no device may
    /// play.
    pub fn begin_start(&mut self, sound: bool) -> Option<Start> {
        if self.starting || self.is_recording() {
            log::info!("already recording or starting");
            return None;
        }
        if self.update.is_installing() {
            log::info!("not recording: Monday is restarting to update");
            return None;
        }
        self.starting = true;
        // A start that is bound to fail must not sound like one that worked.
        let chime = sound && self.settings.chimes && self.models_ready();
        Some(if chime { Start::AfterChime } else { Start::Now })
    }

    /// Closes the consent reminder for the rest of this recording.
    pub fn dismiss_reminder(&mut self) {
        if let Some(live) = &mut self.recording {
            live.reminder_dismissed = true;
        }
    }

    /// Changes the dictation with `f`, as a key or command asks. Returns what
    /// to send the engine, in order. A start the app cannot handle while a
    /// meeting is starting or the speech models are missing is refused before
    /// the dictation chime plays.
    pub fn dictate(&mut self, f: impl FnOnce(&mut Dictation) -> Option<Command>) -> Vec<Command> {
        // Monday is about to restart; a dictation would be cut short.
        if self.update.is_installing() {
            return Vec::new();
        }
        let takes_mode = self.dictation.takes_mode();
        let Some(command) = f(&mut self.dictation) else {
            return Vec::new();
        };
        let opens_mic = matches!(command, Command::StartDictation | Command::StartInstruction);
        let refused = if !opens_mic {
            None
        } else if self.starting {
            Some(DictationError::MeetingRecording)
        } else if !self.models_ready() {
            Some(DictationError::ModelsMissing)
        } else {
            None
        };
        match refused {
            Some(error) => {
                self.dictation
                    .apply(&DictationEvent::Failed(error), &self.settings.modes);
                Vec::new()
            }
            // The desktop may not have said which app this is in yet.
            None if takes_mode && command == Command::StopDictation => {
                vec![self.use_mode(), command]
            }
            None => vec![command],
        }
    }

    /// Has the engine make the dictation as its mode says.
    fn use_mode(&mut self) -> Command {
        let mode = self.dictation.mode(&self.settings.modes);
        Command::UseRecipe(self.settings.recipe(mode))
    }

    /// Changes the mode of the dictation with `f`, which says whether it did.
    pub fn choose_mode(
        &mut self,
        f: impl FnOnce(&mut Dictation, &Modes) -> bool,
    ) -> Option<Command> {
        f(&mut self.dictation, &self.settings.modes).then(|| self.use_mode())
    }

    /// Writes a recent dictation again, in another mode.
    pub fn write_again(&mut self, dictation: u32, mode: u32) -> Option<Command> {
        let mode = self.settings.modes.get(mode);
        let writing = self.settings.recipe(mode).writing;
        self.dictation.write_again(dictation, mode.id, writing)
    }

    /// The modes that need `pack`, by name.
    pub fn modes_needing(&self, pack: Pack) -> Vec<String> {
        self.settings
            .modes
            .all()
            .filter(|mode| mode.needs(pack))
            .map(|mode| mode.name.clone())
            .collect()
    }

    /// Whether command mode rewrites with `pack`, a model on this device.
    pub fn command_needs(&self, pack: Pack) -> bool {
        self.settings
            .command_model
            .as_ref()
            .and_then(crate::modes::LanguageModel::on_device)
            .is_some_and(|cleanup| pack == Pack::Cleanup(cleanup))
    }

    /// Deletes a downloaded model, unless new meetings, a mode or command
    /// mode needs it. The refusal names each of them.
    pub fn delete_models(&mut self, pack: Pack) -> Option<Command> {
        let mut users: Vec<String> = Vec::new();
        if pack == Pack::Speech(self.settings.speech_model()) {
            users.push("new meetings".to_owned());
        }
        users.extend(
            self.modes_needing(pack)
                .into_iter()
                .map(|mode| format!("the {mode} mode")),
        );
        if self.command_needs(pack) {
            users.push("command mode".to_owned());
        }
        if users.is_empty() {
            return Some(Command::DeleteModels(pack));
        }
        let name = match pack {
            Pack::Speech(speech) => speech.name(),
            Pack::Cleanup(cleanup) => cleanup.name(),
        };
        self.problem(format!(
            "{name} is used by {}. Pick another model there before you delete it.",
            users.join(" and "),
        ));
        None
    }

    /// What pauses the recording, or resumes a paused one. Without a
    /// recording there is nothing to pause.
    pub fn toggle_pause(&self) -> Option<Command> {
        if !self.is_recording() {
            log::info!("nothing to pause: not recording");
            return None;
        }
        Some(if self.is_paused() {
            Command::ResumeRecording
        } else {
            Command::PauseRecording
        })
    }

    /// Marks the current moment in the active recording (#108). Without a
    /// recording there is nothing to mark.
    pub fn mark_moment(&self) -> Option<Command> {
        if !self.is_recording() {
            log::info!("nothing to mark: not recording");
            return None;
        }
        Some(Command::MarkMoment)
    }

    /// Saves a meeting that just became ready into the export folder, if
    /// one is chosen. A failure is shown as a problem.
    pub fn export_ready(&mut self, meeting: MeetingId) {
        let Some(folder) = self.settings.export_folder.clone() else {
            return;
        };
        match self.library.save_markdown(meeting, &folder) {
            Ok(path) => log::info!("exported meeting {meeting} to {}", path.display()),
            Err(error) => {
                log::error!("exporting meeting {meeting}: {error}");
                self.problem(format!(
                    "Could not save meeting {meeting} to {}: {error}",
                    folder.display()
                ));
            }
        }
    }

    /// Applies the latest state reported by the XDG `GlobalShortcuts` portal.
    #[cfg_attr(
        not(any(target_os = "linux", test)),
        expect(dead_code, reason = "Linux portal only")
    )]
    pub fn apply_portal_state(&mut self, portal: PortalState) {
        self.shortcuts_mode = ShortcutsMode::Portal;
        self.can_configure_shortcuts = portal.can_configure;
        self.portal_triggers = portal.triggers;
        self.portal_error = portal.error;
    }

    /// Resets portal shortcut state after the portal session closes or the
    /// desktop portal restarts unexpectedly.
    #[cfg_attr(
        not(any(target_os = "linux", test)),
        expect(dead_code, reason = "Linux portal only")
    )]
    pub fn clear_portal_state(&mut self) {
        self.shortcuts_mode = ShortcutsMode::initial();
        self.can_configure_shortcuts = false;
        self.portal_triggers = PortalTriggers::default();
        self.portal_error = None;
    }

    /// Applies one preference at once and saves the settings to `path`.
    /// Returns what the engine must be told. New devices apply from the next
    /// recording; playback reads the output each time it starts.
    ///
    /// A shortcut that cannot be registered (usually because another app
    /// owns it) is refused, and the keys that work are kept. If none work
    /// yet, the new choice is saved anyway, so it is tried again at start.
    #[expect(clippy::too_many_lines, reason = "one arm per setting")]
    pub fn apply_settings(
        &mut self,
        change: SettingsChange,
        shortcuts: Option<&mut dyn Shortcuts>,
        path: &Path,
    ) -> Vec<Command> {
        let old = self.settings.clone();
        let old_calendar = old.calendar_source(&self.calendar.links);
        let mut links_changed = false;
        let mut refused = None;
        let new = &mut self.settings;
        match change {
            SettingsChange::Mic(mic) => new.mic = mic,
            SettingsChange::Output(output) => new.output = output,
            SettingsChange::Hotkey(which, keys) => {
                let (result, registered) = match shortcuts {
                    Some(shortcuts) => {
                        let result = shortcuts.set(which, &keys);
                        (result, shortcuts.is_registered(which))
                    }
                    None => (Err("global shortcuts are unavailable".to_owned()), false),
                };
                *self.hotkey_errors.get_mut(which) = match result {
                    Ok(()) => {
                        log::info!("{} is now {keys}", which.name());
                        *new.hotkey_mut(which) = keys;
                        None
                    }
                    Err(error) => {
                        log::error!("{keys} unavailable: {error}");
                        let kept = if registered {
                            format!(" Still using {}.", old.hotkey(which))
                        } else {
                            new.hotkey_mut(which).clone_from(&keys);
                            String::new()
                        };
                        Some(format!("{keys} is unavailable: {error}.{kept}"))
                    }
                };
            }
            SettingsChange::ExportFolder(folder) => new.export_folder = folder,
            SettingsChange::Calendar(choice) => {
                new.calendar = choice;
                self.calendar.url_error = None;
            }
            SettingsChange::CalendarFile(file) => {
                new.calendar_file = file;
                self.calendar.url_error = None;
            }
            SettingsChange::CalendarUrl(raw) => {
                let trimmed = raw.as_str().trim();
                if trimmed.is_empty() {
                    if self.calendar.links.url.is_some() {
                        self.calendar.links.url = None;
                        links_changed = true;
                    }
                    self.calendar.url_error = None;
                } else {
                    match monday_core::calendar::validate_url(trimmed) {
                        Ok(valid) => {
                            if self.calendar.links.url.as_deref() != Some(valid.as_str()) {
                                self.calendar.links.url = Some(valid);
                                links_changed = true;
                            }
                            self.calendar.url_error = None;
                        }
                        Err(error) => {
                            self.calendar.url_error = Some(error.to_string());
                        }
                    }
                }
            }
            SettingsChange::Obsidian(next) => match next.setup() {
                Ok(_) => {
                    new.obsidian = next;
                    self.obsidian_error = None;
                }
                Err(error) => self.obsidian_error = Some(error),
            },
            SettingsChange::NotesModel(language) => new.notes_model = language,
            SettingsChange::OllamaUrl(url) => {
                new.ollama_url =
                    crate::settings::normalize_ollama_url(&url, crate::settings::MOBILE);
            }
            SettingsChange::AutoNotes(on) => new.auto_notes = on,
            SettingsChange::CommandModel(language) => new.command_model = language,
            SettingsChange::NotesTemplate(id) => new.notes_template = id.to_string(),
            SettingsChange::PlaybackSpeed(percent) => new.playback_speed = percent,
            SettingsChange::Chimes(on) => new.chimes = on,
            SettingsChange::ConsentReminder(on) => new.consent_reminder = on,
            SettingsChange::CheckUpdates(on) => new.check_updates = on,
            SettingsChange::ReleaseWindowMemory(on) => new.release_window_memory = on,
            SettingsChange::PasteWith(with) => new.paste_with = with,
            SettingsChange::SetPasteApp { app, with } => new.set_paste_app(&app, with),
            SettingsChange::RemovePasteApp { app } => new.remove_paste_app(&app),
            SettingsChange::PasteSpace(on) => new.paste_space = on,
            SettingsChange::PasteEnter(on) => new.paste_enter = on,
            SettingsChange::DictationOverlay(on) => new.dictation_overlay = on,
            SettingsChange::OverlayAt(at) => new.overlay_at = at,
            SettingsChange::UnloadSpeechModel(minutes) => new.unload_speech_model = minutes,
            SettingsChange::SpeechModel(speech) => {
                self.models.pending_speech_switch = None;
                speech.id().clone_into(&mut new.speech_model);
            }
            SettingsChange::SpeechModelWhenReady(speech) => {
                let current_ready = self
                    .models
                    .installed
                    .contains(&Pack::Speech(old.speech_model()));
                if self.models.installed.contains(&Pack::Speech(speech)) || !current_ready {
                    self.models.pending_speech_switch = None;
                    speech.id().clone_into(&mut new.speech_model);
                } else {
                    self.models.pending_speech_switch = Some(speech);
                }
            }
            SettingsChange::ActivatePendingSpeech(speech) => {
                if self.models.pending_speech_switch == Some(speech)
                    && self.models.installed.contains(&Pack::Speech(speech))
                {
                    self.models.pending_speech_switch = None;
                    speech.id().clone_into(&mut new.speech_model);
                }
            }
            SettingsChange::SaveMode(mode) => refused = new.modes.save(mode).err(),
            SettingsChange::DeleteMode(id) => new.modes.delete(id),
            // Settled in the settings, so a mode picked before no longer stays.
            SettingsChange::GiveApp { app, mode } => {
                self.dictation.kept.forget(&app);
                new.modes.give_app(&app, mode);
            }
            SettingsChange::TakeApp { app } => {
                self.dictation.kept.forget(&app);
                new.modes.take_app(&app);
            }
            SettingsChange::KeepPickedMode(on) => new.modes.keep_picked = on,
            SettingsChange::RecordDictationInMeeting(on) => new.record_dictation_in_meeting = on,
            SettingsChange::SetupCompleted(done) => {
                new.setup_completed = done;
                if done {
                    self.welcome_launch = WelcomeLaunch::Auto;
                }
            }
        }
        if links_changed {
            let links_path = path
                .parent()
                .map_or_else(|| PathBuf::from("calendar-links.json"), calendar_links_path);
            if let Err(error) = self.calendar.links.save(&links_path) {
                self.calendar.url_error = Some(format!("could not save calendar link: {error}"));
            }
        }
        let commands = self.finish_settings_change(&old, &old_calendar, path);
        if let Some(refused) = refused {
            self.problem(refused);
        }
        commands
    }

    /// Applies imported settings and/or dictation modes, saves `settings.json`,
    /// and returns the engine commands needed to apply changes live.
    ///
    /// Pre-validates shortcuts and saves the candidate settings to disk *before*
    /// mutating in-memory state so invalid shortcuts never hit disk and a disk
    /// error never leaves the UI, shortcuts, or download queue out of sync with
    /// the engine.
    pub fn apply_imported_settings(
        &mut self,
        bundle: &SettingsBundle,
        include_settings: bool,
        modes_strategy: Option<ImportStrategy>,
        shortcuts: Option<&mut dyn Shortcuts>,
        path: &Path,
    ) -> Result<(Vec<Command>, ImportedModes), String> {
        let old = self.settings.clone();
        let old_calendar = old.calendar_source(&self.calendar.links);
        let mut candidate = old.clone();
        let mut next_obsidian_error = self.obsidian_error.clone();
        let mut next_pending_speech = self.models.pending_speech_switch;
        let mut download_speech: Option<Pack> = None;
        let mut pre_hotkey_errors = PerShortcut::default();

        if include_settings && let Some(mut incoming) = bundle.overlay_settings(&old)? {
            if let Some(raw_url) = incoming.ollama_url.as_deref() {
                incoming.ollama_url = normalize_ollama_url(raw_url, MOBILE);
            }

            let chosen_template = incoming.notes_template();
            if !self
                .templates
                .iter()
                .any(|template| template.id == chosen_template)
            {
                incoming.notes_template = monday_core::notes::TemplateId::default().to_string();
            }

            if let Err(error) = incoming.obsidian.setup() {
                next_obsidian_error = Some(error);
                incoming.obsidian = old.obsidian.clone();
            } else {
                next_obsidian_error = None;
            }

            // Any imported settings section supersedes an earlier pending switch.
            next_pending_speech = None;
            if incoming.speech_model != old.speech_model {
                let wanted = incoming.speech_model();
                let wanted_pack = Pack::Speech(wanted);
                if !self.models.installed.contains(&wanted_pack) {
                    download_speech = Some(wanted_pack);
                    let current_ready = self
                        .models
                        .installed
                        .contains(&Pack::Speech(old.speech_model()));
                    if current_ready {
                        next_pending_speech = Some(wanted);
                        incoming.speech_model.clone_from(&old.speech_model);
                    }
                }
            }

            // Validate shortcut syntax before saving so invalid bare keys never
            // reach settings.json on disk.
            if OWN_SHORTCUT {
                for which in Shortcut::ALL {
                    let keys = incoming.hotkey(which).to_owned();
                    if keys != old.hotkey(which)
                        && let Err(error) = validate_shortcut(&keys)
                    {
                        old.hotkey(which).clone_into(incoming.hotkey_mut(which));
                        *pre_hotkey_errors.get_mut(which) =
                            Some(format!("{keys} is invalid: {error}."));
                    }
                }
            }

            candidate = incoming;
        }

        let reserved_ids = self.reserved_mode_ids();
        let modes_outcome = match (modes_strategy, &bundle.modes) {
            (Some(strategy), Some(modes)) => {
                import_modes(&mut candidate.modes, modes, strategy, &reserved_ids)
            }
            _ => ImportedModes::default(),
        };

        // Persist first so a failed write leaves memory, shortcuts, and engine untouched.
        candidate
            .save(path)
            .map_err(|error| format!("Could not save settings: {error}"))?;

        let shortcuts_reverted = if OWN_SHORTCUT && include_settings {
            for which in Shortcut::ALL {
                if let Some(error) = pre_hotkey_errors.get(which).clone() {
                    *self.hotkey_errors.get_mut(which) = Some(error);
                }
            }
            let before_keys = Shortcut::ALL.map(|which| candidate.hotkey(which).to_owned());
            self.apply_imported_shortcuts(&old, &mut candidate, shortcuts);
            Shortcut::ALL
                .iter()
                .enumerate()
                .any(|(i, &which)| candidate.hotkey(which) != before_keys[i])
        } else {
            false
        };

        self.obsidian_error = next_obsidian_error;
        self.models.pending_speech_switch = next_pending_speech;
        if modes_outcome.replaced {
            self.dictation.kept = crate::modes::Kept::default();
        }
        self.settings = candidate;

        if shortcuts_reverted && let Err(error) = self.settings.save(path) {
            self.problem(format!("could not save settings: {error}"));
        }

        let mut commands = self.diff_settings_commands(&old, &old_calendar);
        if let Some(pack) = download_speech
            && let Some(next) = self.request_download(pack)
        {
            commands.push(Command::DownloadModels(next));
        }
        self.dictation.kept.follow(&self.settings.modes);
        Ok((commands, modes_outcome))
    }

    fn reserved_mode_ids(&self) -> HashSet<u32> {
        let mut ids: HashSet<u32> = self
            .dictation
            .recent
            .iter()
            .flat_map(|dictated| {
                let again = match dictated.again {
                    Some(Again::Writing { mode }) => Some(mode),
                    _ => None,
                };
                dictated.mode.into_iter().chain(again)
            })
            .collect();
        if let Some(using) = &self.dictation.using {
            ids.insert(using.mode);
        }
        ids
    }

    fn apply_imported_shortcuts(
        &mut self,
        old: &Settings,
        incoming: &mut Settings,
        mut shortcuts: Option<&mut dyn Shortcuts>,
    ) {
        let valid_changes: Vec<(Shortcut, String)> = Shortcut::ALL
            .into_iter()
            .filter_map(|which| {
                let keys = incoming.hotkey(which).to_owned();
                (keys != old.hotkey(which)).then_some((which, keys))
            })
            .collect();
        if valid_changes.is_empty() {
            return;
        }
        let borrowed: Vec<(Shortcut, &str)> = valid_changes
            .iter()
            .map(|(which, keys)| (*which, keys.as_str()))
            .collect();
        let errors = if let Some(hotkeys) = shortcuts.as_deref_mut() {
            hotkeys.set_all(&borrowed)
        } else {
            let mut err = PerShortcut::default();
            for &(which, _) in &borrowed {
                *err.get_mut(which) = Some("global shortcuts are unavailable".to_owned());
            }
            err
        };
        for (which, keys) in valid_changes {
            match errors.get(which) {
                None => {
                    log::info!("{} is now {keys}", which.name());
                    *self.hotkey_errors.get_mut(which) = None;
                }
                Some(error) => {
                    log::error!("{keys} unavailable: {error}");
                    let registered = shortcuts
                        .as_deref()
                        .is_some_and(|hotkeys| hotkeys.is_registered(which));
                    let kept = if registered {
                        old.hotkey(which).clone_into(incoming.hotkey_mut(which));
                        format!(" Still using {}.", old.hotkey(which))
                    } else {
                        String::new()
                    };
                    *self.hotkey_errors.get_mut(which) =
                        Some(format!("{keys} is unavailable: {error}.{kept}"));
                }
            }
        }
    }

    fn finish_settings_change(
        &mut self,
        old: &Settings,
        old_calendar: &monday_core::calendar::CalendarSource,
        path: &Path,
    ) -> Vec<Command> {
        let commands = self.diff_settings_commands(old, old_calendar);
        if let Err(error) = self.settings.save(path) {
            self.problem(format!("could not save settings: {error}"));
        }
        self.dictation.kept.follow(&self.settings.modes);
        commands
    }

    fn diff_settings_commands(
        &mut self,
        old: &Settings,
        old_calendar: &monday_core::calendar::CalendarSource,
    ) -> Vec<Command> {
        let new = &self.settings;
        let mut commands = Vec::new();
        if new.devices() != old.devices() {
            log::info!("devices: mic {:?}, output {:?}", new.mic, new.output);
            commands.push(Command::UseDevices(new.devices()));
        }
        let notes = new.notes_setup();
        if notes != old.notes_setup() {
            commands.push(Command::UseNotes(notes));
        }
        let obsidian = new.obsidian_setup();
        if obsidian != old.obsidian_setup() {
            log::info!(
                "Obsidian notes: {}",
                if obsidian.is_some() { "on" } else { "off" }
            );
            commands.push(Command::UseObsidian(obsidian));
        }
        if new.unload_speech_model != old.unload_speech_model {
            commands.push(Command::KeepSpeechModel(new.keep_speech_model()));
        }
        if new.speech_model() != old.speech_model() {
            log::info!("speech model: {}", new.speech_model());
            commands.push(Command::UseSpeechModel(new.speech_model()));
        }
        if new.record_dictation_in_meeting != old.record_dictation_in_meeting {
            log::info!(
                "record dictation in meeting: {}",
                new.record_dictation_in_meeting
            );
            commands.push(Command::RecordDictationInMeeting(
                new.record_dictation_in_meeting,
            ));
        }
        let new_calendar = new.calendar_source(&self.calendar.links);
        if &new_calendar != old_calendar {
            log::info!("calendar source: {new_calendar:?}");
            self.calendar.source_seq = self.calendar.source_seq.wrapping_add(1);
            self.calendar.clear_source_status();
        }
        commands
    }

    /// How the tray shows this.
    pub fn look(&self) -> Look {
        if self.is_paused() {
            Look::Paused
        } else if self.is_recording() {
            Look::Recording
        } else if self.dictation.is_active() {
            Look::Dictating
        } else if !self.processing.is_empty()
            || !self.redoing.is_empty()
            || !self.writing_notes.is_empty()
            || self.is_importing()
            || self.models.download.is_some()
        {
            Look::Busy
        } else {
            Look::Idle
        }
    }

    /// Monday may restart to install an update: nothing records, dictates,
    /// writes or processes, so no work is cut short (ARCHITECTURE D28).
    /// Listed here rather than read off [`Self::look`], so new work has to
    /// say whether it blocks a restart.
    pub fn can_restart(&self) -> bool {
        !self.starting
            && !self.is_recording()
            && !self.dictation.is_active()
            && !self.dictation.is_writing_again()
            && self.processing.is_empty()
            && self.redoing.is_empty()
            && self.writing_notes.is_empty()
            && !self.is_importing()
            && self.models.download.is_none()
            && !self.update.is_installing()
    }

    /// Claims the restart that installs the downloaded update, if Monday may
    /// restart. Until it ends, no recording or dictation starts. Returns the
    /// version.
    pub fn begin_install(&mut self) -> Option<String> {
        if !self.can_restart() {
            log::info!("the update waits until Monday is idle");
            return None;
        }
        self.update.begin_install()
    }

    /// One line for the tray tooltip.
    pub fn summary(&self) -> String {
        if let Some(live) = &self.recording {
            let what = if live.is_paused() {
                "paused at"
            } else {
                "recording"
            };
            return format!("Monday: {what} {}", clock(live.recorded().as_secs()));
        }
        if self.dictation.is_active() {
            return "Monday: dictating".into();
        }
        if let Some(import) = &self.import {
            return format!("Monday: {}", import.status(&self.processing));
        }
        if let Some(p) = self.processing.first() {
            return format!("Monday: processing {:.0}%", p.progress * 100.0);
        }
        if let Some(r) = self.redoing.first() {
            let doing = match r.redo {
                Redo::Transcript => "transcribing again",
                Redo::Speakers => "detecting speakers",
            };
            return format!("Monday: {doing} {:.0}%", r.progress * 100.0);
        }
        if !self.writing_notes.is_empty() {
            return "Monday: writing notes".into();
        }
        if let Some((pack, progress)) = &self.models.download {
            format!(
                "Monday: downloading {pack} {:.0}%",
                progress.fraction() * 100.0
            )
        } else if !self.models_ready() {
            "Monday: models needed".into()
        } else if !self.problems.is_empty() {
            "Monday: idle (see problems)".into()
        } else {
            "Monday: idle".into()
        }
    }
}

/// `m:ss`, or `h:mm:ss` past an hour.
pub fn clock(seconds: u64) -> String {
    monday_core::transcript::clock(Duration::from_secs(seconds))
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use monday_core::dictation::{Dictated, Recipe};
    use monday_core::meeting::Source;
    use monday_core::models::{CleanupModel, SpeechModel};

    use super::*;
    use crate::dictation::Pill;
    use crate::modes::{DictationMode, LanguageModel, Way};

    const M1: MeetingId = MeetingId::new(1);

    fn state(models_ready: bool) -> (tempfile::TempDir, AppState) {
        let dir = tempfile::tempdir().unwrap();
        let library = Library::open(&monday_core::data_dir::DataDir::new(dir.path())).unwrap();
        let installed = if models_ready {
            vec![SpeechModel::default().into()]
        } else {
            vec![]
        };
        (
            dir,
            AppState::new(installed, library, Settings::default(), Vec::new()),
        )
    }

    #[test]
    fn speaker_examples_keep_bounds_and_restore_the_original_meeting_position() {
        use monday_core::meeting::Span;
        use monday_core::store::{Processed, Relabel};
        use std::num::NonZeroU32;
        use std::time::UNIX_EPOCH;
        let (_dir, mut state) = state(true);
        let store = state.library.store();
        let meeting = store.create_meeting(UNIX_EPOCH).unwrap();
        let line = store
            .insert_segment(
                meeting,
                Source::System,
                Span::between(Duration::from_secs(10), Duration::from_secs(16)),
                "A real sentence",
                &[],
            )
            .unwrap();
        store
            .finish_processing(
                meeting,
                &Processed {
                    relabels: vec![Relabel::Whole {
                        segment: line.id,
                        speaker: NonZeroU32::new(1),
                    }],
                    duplicates: vec![],
                },
                UNIX_EPOCH + Duration::from_secs(60),
            )
            .unwrap();
        state.library.reload().unwrap();
        let original = Playhead {
            meeting,
            at: Duration::from_secs(40),
            playing: true,
            example: None,
        };
        state.place_player(original);
        let preview = state.example_player(meeting, line.id, None, true).unwrap();
        assert_eq!(preview.at, Duration::from_secs(10));
        assert_eq!(
            preview.example.unwrap().clip.span.end(),
            Duration::from_secs(16)
        );
        state.place_player(preview);
        // Pause and seek both retain the original meeting position, and a
        // client cannot scrub outside the example's stored speech span.
        let paused = state
            .example_player(meeting, line.id, Some(Duration::from_secs(14)), false)
            .unwrap();
        assert!(!paused.playing);
        assert_eq!(paused.at, Duration::from_secs(14));
        state.place_player(paused);
        let clipped = state
            .example_player(meeting, line.id, Some(Duration::from_secs(99)), true)
            .unwrap();
        assert_eq!(clipped.at, Duration::from_secs(16));
        assert_eq!(
            clipped.after_example(),
            Some(Playhead {
                playing: false,
                ..original
            })
        );
        assert!(
            state
                .example_player(MeetingId::new(99), line.id, None, true)
                .is_err()
        );
        assert!(
            state
                .example_player(meeting, SegmentId::new(999), None, true)
                .is_err()
        );
        state.playhead = None;
        assert_eq!(
            state
                .example_player(meeting, line.id, None, true)
                .unwrap()
                .after_example(),
            None
        );
    }

    #[test]
    fn a_stopped_recording_processes_to_ready() {
        let (_dir, mut state) = state(true);
        state.apply(&Event::RecordingStarted { meeting: M1 });
        state.apply(&Event::RecordingStopped { meeting: M1 });
        assert!(!state.is_recording());
        assert_eq!(state.last, Some(M1));
        assert_eq!(
            state.processing,
            [Processing {
                meeting: M1,
                progress: 0.0
            }]
        );
        state.apply(&Event::Processing {
            meeting: M1,
            progress: 0.4,
        });
        assert_eq!(state.summary(), "Monday: processing 40%");
        let reaction = state.apply(&Event::MeetingReady { meeting: M1 });
        assert!(reaction.reload);
        assert!(state.processing.is_empty());
        assert_eq!(state.summary(), "Monday: idle");
    }

    #[test]
    fn doing_a_meeting_again_is_tracked_until_it_ends() {
        let (_dir, mut state) = state(true);
        state.apply(&Event::Redoing {
            meeting: M1,
            redo: Redo::Transcript,
            progress: 0.25,
        });
        assert_eq!(state.look(), Look::Busy);
        assert_eq!(state.summary(), "Monday: transcribing again 25%");
        let done = Event::Redone {
            meeting: M1,
            redo: Redo::Transcript,
        };
        assert!(state.apply(&done).reload);
        assert!(state.redoing.is_empty());

        state.apply(&Event::Redoing {
            meeting: M1,
            redo: Redo::Speakers,
            progress: 0.5,
        });
        assert_eq!(state.summary(), "Monday: detecting speakers 50%");
        state.apply(&Event::RedoFailed {
            meeting: M1,
            redo: Redo::Speakers,
            error: "boom".into(),
        });
        assert!(state.redoing.is_empty());
        assert_eq!(
            state.problems[0],
            "Detecting speakers in meeting 1 again failed: boom"
        );
    }

    #[test]
    fn paused_time_is_not_recorded() {
        let (_dir, mut state) = state(true);
        state.apply(&Event::RecordingStarted { meeting: M1 });
        assert!(!state.is_paused());
        let at = Duration::from_secs(5);
        // A pause of another meeting changes nothing.
        state.apply(&Event::RecordingPaused {
            meeting: MeetingId::new(9),
            at,
        });
        assert!(!state.is_paused());
        state.apply(&Event::RecordingPaused { meeting: M1, at });
        assert!(state.is_paused());
        assert_eq!(state.summary(), "Monday: paused at 0:05");
        // While paused, the time shown is where the recording stopped.
        assert_eq!(state.recording.as_ref().unwrap().recorded(), at);

        // The engine's length is the one used.
        let paused_for = Duration::from_millis(30);
        state.apply(&Event::RecordingResumed {
            meeting: M1,
            paused_for,
        });
        assert!(!state.is_paused());
        assert!(state.summary().starts_with("Monday: recording "));
        let live = state.recording.as_ref().unwrap();
        let recorded = live.recorded();
        assert!(recorded <= live.since.elapsed().saturating_sub(paused_for));
    }

    #[test]
    fn errors_are_kept_and_shown() {
        let (_dir, mut state) = state(true);
        let reaction = state.apply(&Event::Error(EngineError::Capture("no mic".into())));
        assert!(reaction.show_window);
        assert_eq!(state.problems, ["could not start recording: no mic"]);
        let reaction = state.apply(&Event::MeetingFailed {
            meeting: M1,
            error: "boom".into(),
        });
        assert!(reaction.show_window);
        assert_eq!(state.problems[0], "Processing meeting 1 failed: boom");
        for n in 0..10 {
            state.problem(format!("p{n}"));
        }
        assert_eq!(state.problems.len(), MAX_PROBLEMS);
        assert_eq!(state.problems[0], "p9");
    }

    #[test]
    fn model_download_progress_and_failure() {
        let (_dir, mut state) = state(false);
        let ultra = SpeechModel::ParakeetUltra.into();
        assert_eq!(state.summary(), "Monday: models needed");
        state.apply(&Event::ModelDownload {
            pack: ultra,
            progress: Progress {
                done: 25,
                total: 100,
            },
        });
        assert_eq!(state.summary(), "Monday: downloading Parakeet Ultra 25%");
        assert_eq!(state.look(), Look::Busy);
        let reaction = state.apply(&Event::Error(EngineError::Download {
            pack: ultra,
            why: "offline".into(),
        }));
        assert!(reaction.show_window);
        assert_eq!(state.models.download, None);
        assert_eq!(state.models.failed, Some((ultra, "offline".into())));
        state.apply(&Event::ModelsReady(ultra));
        assert!(state.models_ready());
        assert_eq!(state.models.failed, None);
    }

    #[test]
    fn readiness_follows_the_speech_model_in_use() {
        let (dir, mut state) = state(true);
        let v2 = SpeechModel::ParakeetV2;
        let path = dir.path().join("settings.json");
        let commands = state.apply_settings(SettingsChange::SpeechModel(v2), None, &path);
        assert_eq!(commands, [Command::UseSpeechModel(v2)]);
        assert!(!state.models_ready(), "v2 is not downloaded");

        state.apply(&Event::ModelsReady(v2.into()));
        assert!(state.models_ready());
        state.apply(&Event::ModelsDeleted(SpeechModel::ParakeetUltra.into()));
        assert_eq!(state.models.installed, [v2.into()]);

        // A cancelled download is no longer running, and nothing failed.
        state.apply(&Event::ModelDownload {
            pack: CleanupModel::S1Mini.into(),
            progress: Progress { done: 1, total: 2 },
        });
        state.apply(&Event::DownloadCancelled(CleanupModel::S1Mini.into()));
        assert_eq!(state.models.download, None);
        assert_eq!(state.models.failed, None);
    }

    #[test]
    fn a_missing_device_is_a_problem_but_a_switch_is_not() {
        let (_dir, mut state) = state(true);
        let switched = Notice::Switched {
            source: Source::System,
            device: "Headphones".into(),
        };
        assert!(!state.apply(&Event::Notice(switched)).show_window);
        assert!(state.problems.is_empty());
        let lost = Notice::NoDevice {
            source: Source::Mic,
            reason: "unplugged".into(),
        };
        assert!(state.apply(&Event::Notice(lost)).show_window);
        assert_eq!(state.problems.len(), 1);
    }

    #[test]
    fn the_tray_and_the_toggles_follow_the_recording() {
        let (_dir, mut state) = state(true);
        assert_eq!(state.look(), Look::Idle);
        assert_eq!(state.toggle_recording(), Command::StartRecording);
        assert_eq!(state.toggle_pause(), None);
        state.apply(&Event::RecordingStarted { meeting: M1 });
        assert_eq!(state.look(), Look::Recording);
        assert_eq!(state.toggle_recording(), Command::StopRecording);
        assert_eq!(state.toggle_pause(), Some(Command::PauseRecording));
        state.apply(&Event::RecordingPaused {
            meeting: M1,
            at: Duration::from_secs(5),
        });
        assert_eq!(state.look(), Look::Paused);
        assert_eq!(state.toggle_pause(), Some(Command::ResumeRecording));
        state.apply(&Event::RecordingStopped { meeting: M1 });
        assert_eq!(state.look(), Look::Busy);
        state.apply(&Event::MeetingReady { meeting: M1 });
        assert_eq!(state.look(), Look::Idle);
    }

    #[test]
    fn a_second_start_does_nothing_until_the_first_has_started_or_failed() {
        let (_dir, mut state) = state(true);
        assert_eq!(state.begin_start(true), Some(Start::Now));
        // The engine is still opening the devices: no second start.
        assert_eq!(state.begin_start(true), None);
        state.apply(&Event::RecordingStarted { meeting: M1 });
        assert_eq!(state.begin_start(true), None);
        state.apply(&Event::RecordingStopped { meeting: M1 });
        assert_eq!(state.begin_start(true), Some(Start::Now));
        state.apply(&Event::Error(EngineError::Capture("no mic".into())));
        assert_eq!(state.begin_start(true), Some(Start::Now));
    }

    #[test]
    fn chimes_play_only_when_on_able_to_play_and_able_to_record() {
        let (_dir, mut state) = state(true);
        state.settings.chimes = true;
        assert_eq!(state.begin_start(false), Some(Start::Now));
        state.apply(&Event::Error(EngineError::Capture("no mic".into())));
        assert_eq!(state.begin_start(true), Some(Start::AfterChime));
        state.apply(&Event::RecordingStarted { meeting: M1 });
        let stopped = state.apply(&Event::RecordingStopped { meeting: M1 });
        assert_eq!(stopped.chime, Some(Chime::Stop));

        // Without models the start fails, so it must not sound as if it worked.
        let (_dir, mut missing) = super::tests::state(false);
        missing.settings.chimes = true;
        assert_eq!(missing.begin_start(true), Some(Start::Now));

        let (_dir, mut quiet) = super::tests::state(true);
        quiet.apply(&Event::RecordingStarted { meeting: M1 });
        let stopped = quiet.apply(&Event::RecordingStopped { meeting: M1 });
        assert_eq!(stopped.chime, None, "chimes are off by default");
    }

    #[test]
    fn dictating_shows_a_ring_and_pastes_what_was_said() {
        let (_dir, mut state) = state(true);
        state.settings.chimes = true;
        assert_eq!(state.dictate(Dictation::toggle), [Command::StartDictation]);
        assert_eq!(state.look(), Look::Dictating);
        assert_eq!(state.summary(), "Monday: dictating");
        let closed = state.apply(&Event::Dictation(DictationEvent::Transcribing));
        assert_eq!(closed.chime, Some(Chime::Stop));
        let done = state.apply(&Event::Dictation(DictationEvent::Done(Dictated {
            text: "Hello there.".into(),
            heard: "hello there".into(),
            unwritten: None,
        })));
        assert_eq!(
            done.dictation,
            Some(Next::Paste {
                text: "Hello there.".into(),
                into: crate::paste::Destination::Window(None),
                dictated: true,
            })
        );

        state.dictation.pasted(crate::dictation::Pasted::Sent);
        assert_eq!(state.look(), Look::Idle);

        // A recording starting cancels dictation; its chime would be recorded.
        state.dictate(Dictation::toggle);
        state.apply(&Event::RecordingStarted { meeting: M1 });
        let cancelled = state.apply(&Event::Dictation(DictationEvent::Cancelled));
        assert_eq!(cancelled.chime, None);
        assert_eq!(state.look(), Look::Recording);

        // While a recording is starting up, dictation is refused.
        state.starting = true;
        assert_eq!(state.dictate(Dictation::toggle), []);
        assert_eq!(state.dictation.pill, Some(Pill::MeetingRecording));
        assert!(!state.dictation.is_active());
        state.starting = false;

        // Once recording, dictation works during the meeting (#64).
        assert_eq!(state.dictate(Dictation::toggle), [Command::StartDictation]);
        state.apply(&Event::Dictation(DictationEvent::Cancelled));

        // Without speech models, dictation waits until they are ready.
        state.apply(&Event::RecordingStopped { meeting: M1 });
        state.models.installed.clear();
        assert_eq!(state.dictate(Dictation::toggle), []);
        assert_eq!(state.dictation.pill, Some(Pill::ModelsMissing));
        state.apply(&Event::ModelsReady(SpeechModel::default().into()));
        assert_eq!(state.dictate(Dictation::toggle), [Command::StartDictation]);
    }

    #[test]
    fn a_settings_change_is_saved_and_the_engine_told_only_what_changed() {
        let (dir, mut state) = state(true);
        let path = crate::settings::path(dir.path());
        let mic = || SettingsChange::Mic(Some("Headset".into()));
        assert_eq!(
            state.apply_settings(mic(), None, &path),
            [Command::UseDevices(state.settings.devices())]
        );
        assert_eq!(state.apply_settings(mic(), None, &path), []);
        state.apply_settings(
            SettingsChange::NotesModel(Some(crate::modes::LanguageModel {
                runs_on: crate::modes::Runner::Ollama,
                model: "qwen3.5:2b".into(),
                thinking: None,
            })),
            None,
            &path,
        );
        let commands = state.apply_settings(
            SettingsChange::OllamaUrl("100.64.0.5:11434".into()),
            None,
            &path,
        );
        assert_eq!(
            state.settings.ollama_url.as_deref(),
            Some("http://100.64.0.5:11434")
        );
        assert_eq!(commands, [Command::UseNotes(state.settings.notes_setup())]);
        // Saving the same address again does not resend UseNotes.
        assert_eq!(
            state.apply_settings(
                SettingsChange::OllamaUrl("http://100.64.0.5:11434".into()),
                None,
                &path,
            ),
            []
        );
        let (saved, problem) = Settings::load(&path);
        assert_eq!(saved, state.settings);
        assert_eq!(problem, None);
        assert_eq!(saved.mic.as_deref(), Some("Headset"));
        assert_eq!(saved.ollama_url.as_deref(), Some("http://100.64.0.5:11434"));
    }

    #[test]
    fn paste_app_changes_are_saved_and_visible_in_settings() {
        use crate::settings::{PasteApp, PasteWith, paste_with_for_app};
        use crate::views::SettingChange;

        let (dir, mut state) = state(true);
        let path = crate::settings::path(dir.path());
        for (app, with) in [
            (" Code.exe ", PasteWith::CtrlShiftV),
            ("code", PasteWith::CopyOnly),
        ] {
            state.apply_settings(
                SettingChange::SetPasteApp {
                    app: app.into(),
                    with,
                }
                .into(),
                None,
                &path,
            );
            let (saved, problem) = Settings::load(&path);
            assert_eq!(problem, None);
            assert_eq!(
                saved.paste_apps,
                vec![PasteApp {
                    app: "Code.exe".into(),
                    with
                }]
            );
            assert_eq!(
                crate::views::Overview::new(&state, 0, 0)
                    .settings
                    .dictation
                    .paste_apps,
                saved.paste_apps
            );
            assert_eq!(
                paste_with_for_app(&saved.paste_apps, Some("Code.EXE"), PasteWith::CtrlV),
                with
            );
        }
        state.apply_settings(
            SettingChange::RemovePasteApp { app: "CODE".into() }.into(),
            None,
            &path,
        );
        let (saved, problem) = Settings::load(&path);
        assert_eq!(problem, None);
        assert!(saved.paste_apps.is_empty());
        assert!(
            crate::views::Overview::new(&state, 0, 0)
                .settings
                .dictation
                .paste_apps
                .is_empty()
        );
        assert_eq!(
            paste_with_for_app(&saved.paste_apps, Some("Code.exe"), PasteWith::CtrlV),
            PasteWith::CtrlV
        );
    }

    /// Saves a mode "Chat" for Slack, which tidies with Qwen 3.5 2B.
    fn chat(state: &mut AppState, path: &std::path::Path) -> DictationMode {
        let chat = DictationMode {
            id: 1,
            name: "Chat".into(),
            way: Way::Tidy,
            voice: Some(SpeechModel::ParakeetV2.id().into()),
            language: LanguageModel {
                model: CleanupModel::Qwen2b.id().into(),
                ..LanguageModel::default()
            },
            ..DictationMode::default()
        };
        let app = "Slack.exe".into();
        state.apply_settings(SettingsChange::SaveMode(chat.clone()), None, path);
        state.apply_settings(SettingsChange::GiveApp { app, mode: 1 }, None, path);
        chat
    }

    #[test]
    fn the_engine_hears_the_mode_before_the_dictation_stops() {
        let (dir, mut state) = state(true);
        let chat = chat(&mut state, &crate::settings::path(dir.path()));
        let front = |app: &str| crate::paste::Front {
            window: None,
            app: Some(app.into()),
        };
        let use_chat = Command::UseRecipe(state.settings.recipe(&chat));
        assert_eq!(state.dictate(Dictation::toggle), [Command::StartDictation]);
        let run = state.dictation.origin_wanted().unwrap();
        assert_eq!(
            state.choose_mode(|d, modes| d.started_in(run, front("slack.exe"), modes)),
            Some(use_chat.clone())
        );
        assert_eq!(
            state.dictate(Dictation::toggle),
            [use_chat, Command::StopDictation]
        );
        state.apply(&Event::Dictation(DictationEvent::Cancelled));

        // One that stops before the desktop answers uses Everyday.
        let everyday = Recipe::exact(state.settings.speech_model());
        state.dictate(Dictation::toggle);
        let run = state.dictation.origin_wanted().unwrap();
        assert_eq!(
            state.dictate(Dictation::toggle),
            [Command::UseRecipe(everyday), Command::StopDictation]
        );
        assert_eq!(
            state.choose_mode(|d, modes| d.started_in(run, front("slack.exe"), modes)),
            None
        );
        // Cancelling and commands need no recipe.
        state.apply(&Event::Dictation(DictationEvent::Cancelled));
        state.dictate(Dictation::toggle);
        assert_eq!(state.dictate(Dictation::cancel), [Command::CancelDictation]);
    }

    #[test]
    fn giving_an_app_a_mode_replaces_the_one_it_kept() {
        let (dir, mut state) = state(true);
        let path = crate::settings::path(dir.path());
        chat(&mut state, &path);
        state.apply_settings(SettingsChange::KeepPickedMode(true), None, &path);
        let slack = || Some("slack.exe".to_owned());
        let used = |state: &AppState| {
            crate::modes::Using::start(&state.settings.modes, &state.dictation.kept, slack()).mode
        };
        for change in [
            SettingsChange::GiveApp {
                app: "Slack.exe".into(),
                mode: 1,
            },
            SettingsChange::TakeApp {
                app: "Slack.exe".into(),
            },
        ] {
            let modes = &state.settings.modes;
            let settled = if modes.of_app(Some("slack.exe")).id == 1 {
                crate::modes::EVERYDAY
            } else {
                1
            };
            state.dictation.kept.set(modes, "slack.exe", settled);
            assert_eq!(used(&state), settled, "the pick is kept");
            state.apply_settings(change, None, &path);
            assert_eq!(
                used(&state),
                state.settings.modes.of_app(Some("slack.exe")).id
            );
        }
    }

    #[test]
    fn a_model_a_mode_needs_is_not_deleted() {
        let (dir, mut state) = state(true);
        let path = crate::settings::path(dir.path());
        let mut chat = chat(&mut state, &path);
        let (qwen, v2) = (
            Pack::Cleanup(CleanupModel::Qwen2b),
            Pack::Speech(SpeechModel::ParakeetV2),
        );
        for pack in [qwen, v2] {
            state.problems.clear();
            assert_eq!(state.delete_models(pack), None);
            assert!(state.problems[0].contains("Chat"), "{:?}", state.problems);
        }
        // Exact words need no language model.
        chat.way = Way::Exact;
        state.apply_settings(SettingsChange::SaveMode(chat), None, &path);
        assert_eq!(state.delete_models(qwen), Some(Command::DeleteModels(qwen)));
        state.apply_settings(SettingsChange::DeleteMode(1), None, &path);
        assert_eq!(state.delete_models(v2), Some(Command::DeleteModels(v2)));

        // The voice model for new meetings is refused by name too.
        let meetings = Pack::Speech(state.settings.speech_model());
        state.problems.clear();
        assert_eq!(state.delete_models(meetings), None);
        assert!(
            state.problems[0].contains("new meetings"),
            "{:?}",
            state.problems
        );
    }

    /// Refuses any keys but the ones it was given.
    struct Taken {
        free: &'static str,
        registered: bool,
    }

    impl Shortcuts for Taken {
        fn set(&mut self, _: Shortcut, text: &str) -> Result<(), String> {
            if text != self.free {
                return Err("taken".into());
            }
            self.registered = true;
            Ok(())
        }

        fn is_registered(&self, _: Shortcut) -> bool {
            self.registered
        }
    }

    #[test]
    fn a_working_shortcut_survives_every_refused_change() {
        let (dir, mut state) = state(true);
        let path = crate::settings::path(dir.path());
        let mut taken = Taken {
            free: "Ctrl+Alt+R",
            registered: true,
        };
        for keys in ["Ctrl+Alt+F8", "Ctrl+Alt+F9"] {
            let change = SettingsChange::Hotkey(Shortcut::Record, keys.into());
            state.apply_settings(change, Some(&mut taken), &path);
            assert_eq!(state.settings.hotkey, "Ctrl+Alt+R");
            let error = state.hotkey_errors.record.clone().unwrap();
            assert!(error.ends_with("Still using Ctrl+Alt+R."), "{error}");
        }
        assert_eq!(Settings::load(&path).0.hotkey, "Ctrl+Alt+R");
        // Choosing the working keys again clears the message.
        let change = SettingsChange::Hotkey(Shortcut::Record, "Ctrl+Alt+R".into());
        state.apply_settings(change, Some(&mut taken), &path);
        assert_eq!(state.hotkey_errors.record, None);

        // With no working shortcut, a refused one is kept to try again.
        let mut unregistered = Taken {
            free: "",
            registered: false,
        };
        let change = SettingsChange::Hotkey(Shortcut::Record, "Ctrl+Alt+F9".into());
        state.apply_settings(change, Some(&mut unregistered), &path);
        assert_eq!(state.settings.hotkey, "Ctrl+Alt+F9");
        assert!(state.hotkey_errors.record.is_some());
    }

    #[test]
    fn a_ready_meeting_is_exported_only_into_a_chosen_folder() {
        let (dir, mut state) = state(true);
        let data = monday_core::data_dir::DataDir::new(dir.path());
        let store = monday_core::store::Store::open(&data).unwrap();
        let id = store.create_meeting(std::time::UNIX_EPOCH).unwrap();
        let folder = dir.path().join("vault");
        state.export_ready(id);
        assert!(!folder.exists());
        state.settings.export_folder = Some(folder.clone());
        state.export_ready(id);
        let name = format!("1970-01-01 0000 Meeting {id}.md");
        assert!(folder.join(name).exists());
        // A folder that cannot be made is a problem, not a crash.
        let file = dir.path().join("file");
        std::fs::write(&file, "").unwrap();
        state.settings.export_folder = Some(file.join("inside"));
        state.export_ready(id);
        assert!(state.problems[0].starts_with("Could not save meeting"));
    }

    fn importing(progress: f32) -> Event {
        Event::Importing {
            file: std::path::PathBuf::from("phone").join("Standup.m4a"),
            progress,
        }
    }

    #[test]
    fn an_import_shows_its_progress_until_its_meeting_is_ready() {
        let (_dir, mut state) = state(true);
        state.apply(&importing(0.0));
        state.apply(&importing(0.42));
        assert!(state.is_importing());
        assert_eq!(state.summary(), "Monday: Importing Standup.m4a · 42%");
        state.apply(&Event::Imported { meeting: M1 });
        state.apply(&Event::Processing {
            meeting: M1,
            progress: 0.5,
        });
        assert_eq!(
            state.summary(),
            "Monday: Importing Standup.m4a · separating speakers · 50%"
        );
        // Another meeting finishing does not end the import.
        state.apply(&Event::MeetingReady {
            meeting: MeetingId::new(9),
        });
        assert!(state.is_importing());
        state.apply(&Event::MeetingReady { meeting: M1 });
        assert!(!state.is_importing());
        assert!(state.processing.is_empty());
    }

    #[test]
    fn writing_notes_shows_until_it_ends() {
        let (_dir, mut state) = state(true);
        for ended in [
            Event::NotesReady { meeting: M1 },
            Event::NotesFailed {
                meeting: M1,
                error: "Ollama is not running".into(),
            },
        ] {
            state.apply(&Event::WritingNotes { meeting: M1 });
            assert_eq!(state.summary(), "Monday: writing notes");
            assert_eq!(state.look(), Look::Busy);
            assert!(!state.apply(&ended).show_window);
            assert_eq!(state.summary(), "Monday: idle");
        }
        assert!(state.problems.is_empty());
    }

    #[test]
    fn import_failures_and_cancellation_keep_their_own_outcomes() {
        let (_dir, mut state) = state(true);
        state.apply(&importing(0.1));
        let reaction = state.apply(&Event::ImportFailed {
            error: "not a supported audio file".into(),
        });
        assert!(reaction.show_window);
        assert!(!state.is_importing());
        assert_eq!(
            state.import_result.as_ref().map(|(_, outcome)| outcome),
            Some(&ImportOutcome::Failed("not a supported audio file".into()))
        );
        assert!(state.problems.is_empty());
        assert_eq!(
            state.import_result.as_ref().unwrap().0.file,
            Path::new("phone").join("Standup.m4a")
        );

        state.apply(&importing(0.1));
        assert!(state.import_result.is_none());
        state.apply(&Event::Imported { meeting: M1 });
        state.apply(&Event::MeetingDeleted { meeting: M1 });
        assert!(!state.apply(&Event::ImportCancelled).show_window);
        assert!(!state.is_importing());
        assert!(state.processing.is_empty());
        assert_eq!(
            state.import_result.as_ref().map(|(_, outcome)| outcome),
            Some(&ImportOutcome::Cancelled)
        );
        assert!(state.problems.is_empty());
    }

    #[test]
    fn retry_replaces_only_its_failed_import_and_only_once() {
        let (_dir, mut state) = state(true);
        state.apply(&importing(0.42));
        assert!(state.retry_import().is_empty());
        state.apply(&Event::Imported { meeting: M1 });
        state.apply(&Event::MeetingFailed {
            meeting: M1,
            error: "speaker model failed".into(),
        });
        assert_eq!(
            state.retry_import(),
            vec![
                Command::DeleteMeeting(M1),
                Command::ImportFile(Path::new("phone").join("Standup.m4a")),
            ]
        );
        assert!(state.retry_import().is_empty());

        state.apply(&importing(0.1));
        state.apply(&Event::ImportFailed {
            error: "could not decode".into(),
        });
        assert_eq!(
            state.retry_import(),
            vec![Command::ImportFile(Path::new("phone").join("Standup.m4a"))]
        );

        state.apply(&importing(0.1));
        state.apply(&Event::ImportCancelled);
        assert!(state.retry_import().is_empty());
        state.apply(&importing(0.1));
        state.apply(&Event::Imported { meeting: M1 });
        state.apply(&Event::MeetingReady { meeting: M1 });
        assert!(state.retry_import().is_empty());
    }

    #[test]
    fn calendar_settings_lifecycle_and_recording_event() {
        let (dir, mut state) = state(true);
        let settings_path = crate::settings::path(dir.path());

        // Switching to URL with no saved link leaves source Off and source_seq at 0.
        state.apply_settings(
            SettingsChange::Calendar(crate::settings::CalendarChoice::Url),
            None,
            &settings_path,
        );
        assert_eq!(state.calendar.source_seq, 0);

        // Saving a valid URL increments source_seq.
        state.apply_settings(
            SettingsChange::CalendarUrl("https://example.com/a.ics".into()),
            None,
            &settings_path,
        );
        assert_eq!(state.calendar.source_seq, 1);
        assert_eq!(state.calendar.url_error, None);

        // Simulate a successful refresh.
        state.apply(&Event::CalendarRefreshed { events: 3 });
        assert_eq!(state.calendar.status.as_deref(), Some("Loaded 3 events."));
        assert!(state.calendar.updated_at.is_some());

        // Invalid URL sets url_error without clobbering feed_error, status, or source_seq.
        state.apply_settings(
            SettingsChange::CalendarUrl("http://insecure.example.com/a.ics".into()),
            None,
            &settings_path,
        );
        assert_eq!(state.calendar.source_seq, 1);
        assert!(state.calendar.url_error.is_some());
        assert_eq!(state.calendar.feed_error, None);
        assert_eq!(state.calendar.status.as_deref(), Some("Loaded 3 events."));

        // Replacing with a different valid URL increments source_seq and clears stale status.
        state.apply_settings(
            SettingsChange::CalendarUrl("https://example.com/b.ics".into()),
            None,
            &settings_path,
        );
        assert_eq!(state.calendar.source_seq, 2);
        assert_eq!(state.calendar.url_error, None);
        assert_eq!(state.calendar.status, None);
        assert_eq!(state.calendar.updated_at, None);

        // The recording's event shows while it records. Which meetings
        // belong to an event is stored with the meeting (core store tests).
        state.calendar.pending_event = Some("evt-1@1000".into());
        state.apply(&Event::RecordingStarted { meeting: M1 });
        assert_eq!(
            state.calendar.recording_event.as_deref(),
            Some("evt-1@1000")
        );
        state.apply(&Event::RecordingStopped { meeting: M1 });
        assert_eq!(state.calendar.recording_event, None);
    }

    #[test]
    fn obsidian_settings_are_checked_before_they_reach_the_engine() {
        let (dir, mut state) = state(true);
        let path = crate::settings::path(dir.path());
        let on = crate::settings::ObsidianSettings {
            on: true,
            folder: "work\\meetings/".into(),
            ..Default::default()
        };
        let commands = state.apply_settings(SettingsChange::Obsidian(on.clone()), None, &path);
        let [Command::UseObsidian(Some(setup))] = commands.as_slice() else {
            panic!("{commands:?}");
        };
        assert_eq!(setup.folder.as_str(), "work/meetings");
        assert_eq!(state.obsidian_error, None);

        // A bad name is refused and shown; the last good settings stay.
        let bad = crate::settings::ObsidianSettings {
            name: "{day}".into(),
            ..on.clone()
        };
        assert!(
            state
                .apply_settings(SettingsChange::Obsidian(bad), None, &path)
                .is_empty()
        );
        assert!(state.obsidian_error.is_some());
        assert_eq!(state.settings.obsidian, on);

        let off = crate::settings::ObsidianSettings { on: false, ..on };
        let commands = state.apply_settings(SettingsChange::Obsidian(off), None, &path);
        assert_eq!(commands, [Command::UseObsidian(None)]);
        assert_eq!(state.obsidian_error, None);
    }

    #[test]
    fn an_obsidian_failure_names_the_meeting() {
        let (_dir, mut state) = state(true);
        state.apply(&Event::Obsidian(ObsidianEvent::Failed {
            subject: Subject::Meeting(MeetingId::new(404)),
            error: ObsidianError::NotRunning,
        }));
        assert_eq!(
            state.problems.first().map(String::as_str),
            Some("Could not send “Meeting 404” to Obsidian. Obsidian is not open.")
        );
    }

    #[test]
    fn welcome_completion_clears_forced_launch_and_persists() {
        let (dir, mut state) = state(true);
        let path = crate::settings::path(dir.path());

        state.welcome_launch = WelcomeLaunch::Force;
        assert!(state.show_welcome());
        state.apply_settings(SettingsChange::SetupCompleted(true), None, &path);
        assert!(!state.show_welcome());

        let (reloaded, problem) = Settings::load(&path);
        assert_eq!(problem, None);
        assert!(reloaded.setup_completed);
    }

    #[test]
    fn model_downloads_queue_sequentially_and_clear_on_cancel() {
        let (_dir, mut state) = state(false);
        let speech = Pack::Speech(SpeechModel::ParakeetUltra);
        let cleanup = Pack::Cleanup(CleanupModel::S1Mini);

        assert_eq!(state.request_download(speech), Some(speech));
        assert_eq!(state.request_download(cleanup), None);
        assert_eq!(state.models.queued, vec![cleanup]);

        // Completing speech pops cleanup as the next download.
        let reaction = state.apply(&Event::ModelsReady(speech));
        assert_eq!(reaction.next_download, Some(cleanup));
        assert!(state.models.queued.is_empty());

        // Cancelling clears any queued follow-up pack.
        let other = Pack::Cleanup(CleanupModel::Cleanup1);
        assert_eq!(state.request_download(other), None);
        assert_eq!(state.models.queued, vec![other]);
        state.apply(&Event::DownloadCancelled(cleanup));
        assert!(state.models.queued.is_empty());
        assert_eq!(state.models.download, None);
    }

    #[test]
    fn an_update_installs_only_when_no_work_would_be_cut_short() {
        use crate::updates::UpdateStatus;
        let (_dir, mut state) = state(true);
        let ready = UpdateStatus::Ready {
            version: "0.2.0".into(),
        };
        state.update.status = ready.clone();
        assert!(state.can_restart());

        state.starting = true;
        assert!(!state.can_restart(), "a recording is starting");
        state.starting = false;

        state.recording = Some(Live::new(M1));
        assert_eq!(state.begin_install(), None, "a meeting is recording");
        assert_eq!(state.update.status, ready, "the update waits, ready");
        state.recording = None;

        state.dictate(Dictation::toggle);
        assert!(!state.can_restart(), "the user is dictating");
        state.apply(&Event::Dictation(DictationEvent::Cancelled));

        state.writing_notes.push(M1);
        assert!(!state.can_restart(), "notes are being written");
        state.writing_notes.clear();

        assert_eq!(state.begin_install().as_deref(), Some("0.2.0"));
        assert!(!state.can_restart(), "one install at a time");
        assert_eq!(state.begin_start(true), None, "no recording starts now");
        assert_eq!(state.dictate(Dictation::toggle), []);
        assert!(!state.dictation.is_active());
    }

    #[test]
    fn importing_settings_preserves_modes_and_emits_engine_commands() {
        let (dir, mut state) = state(true);
        let file = dir.path().join("settings.json");
        state.settings.setup_completed = true;
        state
            .settings
            .modes
            .save(crate::modes::DictationMode {
                id: 1,
                name: "Existing".into(),
                ..crate::modes::DictationMode::default()
            })
            .unwrap();

        let bundle_from = |settings: &Settings, modes: Option<Modes>| {
            let selection = crate::settings_bundle::ExportSelection {
                settings: true,
                modes: modes.is_some(),
                word_list: false,
            };
            let mut bundle = SettingsBundle::build(&selection, settings, None, None, &[]).unwrap();
            bundle.modes = modes;
            bundle
        };

        let incoming = Settings {
            mic: Some("USB Mic".into()),
            chimes: true,
            setup_completed: false,
            ..Settings::default()
        };

        let (commands, modes_outcome) = state
            .apply_imported_settings(&bundle_from(&incoming, None), true, None, None, &file)
            .unwrap();
        assert!(state.settings.setup_completed, "setup_completed stays true");
        assert!(state.settings.chimes);
        assert_eq!(state.settings.modes.others.len(), 1);
        assert_eq!(state.settings.modes.others[0].name, "Existing");
        assert_eq!(modes_outcome.added, 0);
        assert!(commands.contains(&Command::UseDevices(state.settings.devices())));

        // An imported speech model that is not downloaded yet stays pending and
        // queues a download instead of breaking dictation.
        let missing_model = Settings {
            speech_model: SpeechModel::ParakeetV2.id().to_owned(),
            ..state.settings.clone()
        };
        let (commands, _) = state
            .apply_imported_settings(&bundle_from(&missing_model, None), true, None, None, &file)
            .unwrap();
        assert_eq!(state.settings.speech_model(), SpeechModel::ParakeetUltra);
        assert_eq!(
            state.models.pending_speech_switch,
            Some(SpeechModel::ParakeetV2)
        );
        assert!(commands.contains(&Command::DownloadModels(Pack::Speech(
            SpeechModel::ParakeetV2
        ))));

        // Re-importing the active speech model cancels the earlier pending switch.
        let revert_model = Settings {
            speech_model: SpeechModel::ParakeetUltra.id().to_owned(),
            ..state.settings.clone()
        };
        state
            .apply_imported_settings(&bundle_from(&revert_model, None), true, None, None, &file)
            .unwrap();
        assert_eq!(state.models.pending_speech_switch, None);

        // When no speech model is installed yet, importing a different uninstalled
        // model still queues its download immediately.
        let (fresh_dir, mut fresh) = self::state(false);
        let fresh_file = fresh_dir.path().join("settings.json");
        let (fresh_cmds, _) = fresh
            .apply_imported_settings(
                &bundle_from(&missing_model, None),
                true,
                None,
                None,
                &fresh_file,
            )
            .unwrap();
        assert_eq!(fresh.settings.speech_model(), SpeechModel::ParakeetV2);
        assert!(fresh_cmds.contains(&Command::DownloadModels(Pack::Speech(
            SpeechModel::ParakeetV2
        ))));

        // A failed save leaves in-memory state untouched so a retry still emits commands.
        let unwritable = dir.path().join("blocked");
        std::fs::create_dir(&unwritable).unwrap();
        let failed = Settings {
            mic: Some("Other Mic".into()),
            ..state.settings.clone()
        };
        let failed_bundle = bundle_from(&failed, None);
        assert!(
            state
                .apply_imported_settings(&failed_bundle, true, None, None, &unwritable)
                .is_err()
        );
        assert_eq!(state.settings.mic.as_deref(), Some("USB Mic"));
        let (retry_commands, _) = state
            .apply_imported_settings(&failed_bundle, true, None, None, &file)
            .unwrap();
        assert_eq!(state.settings.mic.as_deref(), Some("Other Mic"));
        assert!(retry_commands.contains(&Command::UseDevices(state.settings.devices())));
    }
}
