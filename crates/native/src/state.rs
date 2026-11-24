//! What the UI knows, built from engine events and store reads. Plain Rust
//! with no GPUI types, so its rules are unit-tested; the window renders it.

use std::time::{Duration, Instant};

use monday_core::capture::Notice;
use monday_core::meeting::{MeetingId, Pause, Segment};
use monday_core::models::Progress;
use monday_core::{EngineError, Event};

use crate::library::Library;
use crate::settings::{PerShortcut, Settings, Shortcut};

/// Problems kept for the user, newest first.
const MAX_PROBLEMS: usize = 5;

/// The models, as far as the UI knows.
#[derive(Debug, Clone, PartialEq)]
pub enum ModelState {
    Ready,
    /// Some files are missing; `failed` holds the last download error.
    Missing {
        failed: Option<String>,
    },
    Downloading(Progress),
}

/// The meeting being recorded and its live transcript.
#[derive(Debug, Clone, PartialEq)]
pub struct Live {
    pub meeting: MeetingId,
    pub since: Instant,
    pub segments: Vec<Segment>,
    /// Where the recording paused, oldest first. The last has no length
    /// while it is still paused.
    pub pauses: Vec<Pause>,
    /// When the current pause began; `None` while capturing. Only used to
    /// guess the pause's length when the recording stops while paused.
    pub paused_since: Option<Instant>,
}

impl Live {
    fn new(meeting: MeetingId) -> Self {
        Self {
            meeting,
            since: Instant::now(),
            segments: Vec::new(),
            pauses: Vec::new(),
            paused_since: None,
        }
    }

    pub fn is_paused(&self) -> bool {
        self.paused_since.is_some()
    }

    /// Time recorded so far, on the meeting clock that the transcript
    /// times use: where it stopped while paused, otherwise the time since
    /// the start less the pauses.
    pub fn recorded(&self) -> Duration {
        if self.is_paused()
            && let Some(pause) = self.pauses.last()
        {
            return pause.at;
        }
        let paused: Duration = self.pauses.iter().filter_map(|p| p.length).sum();
        self.since.elapsed().saturating_sub(paused)
    }

    /// Ends the open pause. `length` is the engine's measure, when known.
    fn resume(&mut self, length: Option<Duration>) {
        if let Some(since) = self.paused_since.take()
            && let Some(pause) = self.pauses.last_mut()
        {
            pause.length = Some(length.unwrap_or_else(|| since.elapsed()));
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Processing {
    pub meeting: MeetingId,
    pub progress: f32,
}

/// The file being imported (#16).
#[derive(Debug, Clone, PartialEq)]
pub struct Import {
    /// The file name, for display.
    pub name: String,
    /// Transcription progress, from 0 to 1.
    pub progress: f32,
    /// Set once the file is a meeting; its speakers are then separated,
    /// with progress in [`AppState::processing`].
    pub meeting: Option<MeetingId>,
}

/// Why a meeting's notes could not be written, until they are asked for
/// again.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NotesFailure {
    pub meeting: MeetingId,
    pub error: String,
}

impl Import {
    /// One line on how the import is going.
    pub fn status(&self, processing: &[Processing]) -> String {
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

#[derive(Debug)]
pub struct AppState {
    pub models: ModelState,
    pub recording: Option<Live>,
    /// The last meeting recorded in this session, kept on screen while it
    /// processes. Its segments stay visible after the recording stops.
    pub last: Option<Live>,
    pub processing: Vec<Processing>,
    /// The import in progress, from the moment it is asked for until its
    /// meeting is ready, it fails or it is cancelled.
    pub import: Option<Import>,
    /// Meetings whose notes are being written.
    pub writing_notes: Vec<MeetingId>,
    /// The last notes that could not be written, shown with their meeting.
    pub notes_failure: Option<NotesFailure>,
    /// Newest first.
    pub problems: Vec<String>,
    /// The latest capture notice, such as a device switch.
    pub notice: Option<String>,
    pub library: Library,
    /// The settings in effect. Only the shell changes them.
    pub settings: Settings,
    /// Why each shortcut is not registered, if it is not.
    pub hotkey_errors: PerShortcut<Option<String>>,
    /// The settings window is waiting for new keys for this shortcut, so
    /// no shortcut may act meanwhile.
    pub capturing_shortcut: Option<Shortcut>,
}

/// What the shell should do after an event, beyond re-rendering.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Reaction {
    /// Something went wrong that the user should see.
    pub show_window: bool,
    /// Meetings changed in the store and were re-read.
    pub reload: bool,
}

impl AppState {
    pub fn new(models_ready: bool, library: Library, settings: Settings) -> Self {
        Self {
            models: if models_ready {
                ModelState::Ready
            } else {
                ModelState::Missing { failed: None }
            },
            recording: None,
            last: None,
            processing: Vec::new(),
            import: None,
            writing_notes: Vec::new(),
            notes_failure: None,
            problems: Vec::new(),
            notice: None,
            library,
            settings,
            hotkey_errors: PerShortcut::default(),
            capturing_shortcut: None,
        }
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

    #[expect(clippy::too_many_lines, reason = "one match over every event")]
    pub fn apply(&mut self, event: &Event) -> Reaction {
        let mut reaction = Reaction::default();
        match event {
            Event::RecordingStarted { meeting } => {
                self.recording = Some(Live::new(*meeting));
                self.notice = None;
                // Show the live transcript.
                self.library.selected = None;
                reaction.reload = true;
            }
            Event::Segment(segment) => {
                let live = [self.recording.as_mut(), self.last.as_mut()]
                    .into_iter()
                    .flatten()
                    .find(|live| live.meeting == segment.meeting);
                if let Some(live) = live {
                    live.segments.push(segment.clone());
                }
            }
            Event::Notice(notice) => {
                if matches!(notice, Notice::NoDevice { .. } | Notice::Dropped { .. }) {
                    self.problem(notice.to_string());
                    reaction.show_window = true;
                }
                self.notice = Some(notice.to_string());
            }
            Event::RecordingPaused { meeting, at } => {
                if let Some(live) = self.live_mut(*meeting)
                    && !live.is_paused()
                {
                    live.paused_since = Some(Instant::now());
                    live.pauses.push(Pause {
                        at: *at,
                        length: None,
                    });
                }
            }
            Event::RecordingResumed {
                meeting,
                paused_for,
            } => {
                if let Some(live) = self.live_mut(*meeting) {
                    live.resume(Some(*paused_for));
                }
            }
            Event::RecordingStopped { meeting } => {
                if let Some(mut live) = self.recording.take_if(|l| l.meeting == *meeting) {
                    live.resume(None);
                    self.last = Some(live);
                }
                self.set_progress(*meeting, 0.0);
                reaction.reload = true;
            }
            Event::Processing { meeting, progress } => self.set_progress(*meeting, *progress),
            Event::MeetingReady { meeting } => {
                self.processing.retain(|p| p.meeting != *meeting);
                reaction.reload = true;
                // Show the labelled transcript of what was just recorded or
                // imported.
                let just_recorded = self.last.as_ref().is_some_and(|l| l.meeting == *meeting);
                let just_imported = self.end_import(*meeting);
                if (just_recorded || just_imported)
                    && self.library.selected.is_none()
                    && !self.is_recording()
                    && let Err(error) = self.library.select(Some(*meeting))
                {
                    self.problem(error.to_string());
                }
            }
            Event::MeetingFailed { meeting, error } => {
                self.processing.retain(|p| p.meeting != *meeting);
                self.end_import(*meeting);
                self.problem(format!("Processing meeting {meeting} failed: {error}"));
                reaction.reload = true;
                reaction.show_window = true;
            }
            Event::MeetingChanged { .. } => reaction.reload = true,
            Event::MeetingDeleted { meeting } => {
                // A cancelled import can be deleted mid-processing.
                self.processing.retain(|p| p.meeting != *meeting);
                reaction.reload = true;
            }
            Event::Importing { file, progress } => {
                let name = file.file_name().map_or_else(
                    || file.display().to_string(),
                    |name| name.to_string_lossy().into_owned(),
                );
                self.import = Some(Import {
                    name,
                    progress: *progress,
                    meeting: None,
                });
            }
            Event::Imported { meeting } => {
                if let Some(import) = &mut self.import {
                    import.meeting = Some(*meeting);
                    import.progress = 1.0;
                }
                self.set_progress(*meeting, 0.0);
                reaction.reload = true;
            }
            Event::ImportCancelled => self.import = None,
            Event::ImportFailed { error } => {
                let name = self
                    .import
                    .take()
                    .map_or_else(|| "the file".to_owned(), |i| i.name);
                self.problem(format!("Could not import {name}: {error}"));
                reaction.show_window = true;
                // A cancelled import that could not be removed is now Failed.
                reaction.reload = true;
            }
            Event::WritingNotes { meeting } => {
                if !self.writing_notes.contains(meeting) {
                    self.writing_notes.push(*meeting);
                }
                self.notes_failure.take_if(|f| f.meeting == *meeting);
            }
            Event::NotesReady { meeting } => {
                self.writing_notes.retain(|m| m != meeting);
                reaction.reload = true;
            }
            Event::NotesFailed { meeting, error } => {
                self.writing_notes.retain(|m| m != meeting);
                // Shown with the meeting, not as a problem: a local model
                // that is not running would otherwise open the window
                // after every meeting.
                self.notes_failure = Some(NotesFailure {
                    meeting: *meeting,
                    error: error.clone(),
                });
            }
            Event::ModelDownload(progress) => self.models = ModelState::Downloading(*progress),
            Event::ModelsReady => self.models = ModelState::Ready,
            Event::Error(EngineError::Download(error)) => {
                self.models = ModelState::Missing {
                    failed: Some(error.clone()),
                };
                reaction.show_window = true;
            }
            Event::Error(error) => {
                if *error == EngineError::ModelsMissing && self.models == ModelState::Ready {
                    self.models = ModelState::Missing { failed: None };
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

    /// Ends the import if `meeting` is its meeting. Says whether it was.
    fn end_import(&mut self, meeting: MeetingId) -> bool {
        self.import
            .take_if(|import| import.meeting == Some(meeting))
            .is_some()
    }

    pub fn is_importing(&self) -> bool {
        self.import.is_some()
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
        if let Some(import) = &self.import {
            return format!("Monday: {}", import.status(&self.processing));
        }
        if let Some(p) = self.processing.first() {
            return format!("Monday: processing {:.0}%", p.progress * 100.0);
        }
        if !self.writing_notes.is_empty() {
            return "Monday: writing notes".into();
        }
        match &self.models {
            ModelState::Downloading(progress) => {
                format!(
                    "Monday: downloading models {:.0}%",
                    progress.fraction() * 100.0
                )
            }
            ModelState::Missing { .. } => "Monday: models needed".into(),
            ModelState::Ready if !self.problems.is_empty() => "Monday: idle (see problems)".into(),
            ModelState::Ready => "Monday: idle".into(),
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

    use monday_core::meeting::{SegmentId, Source, Span, Voice};

    use super::*;

    const M1: MeetingId = MeetingId::new(1);

    fn state(models_ready: bool) -> (tempfile::TempDir, AppState) {
        let dir = tempfile::tempdir().unwrap();
        let library = Library::open(&monday_core::data_dir::DataDir::new(dir.path())).unwrap();
        (
            dir,
            AppState::new(models_ready, library, Settings::default()),
        )
    }

    fn segment(meeting: MeetingId, text: &str) -> Segment {
        Segment {
            id: SegmentId::new(1),
            meeting,
            span: Span::between(Duration::ZERO, Duration::from_secs(1)),
            text: text.into(),
            voice: Voice::Me,
        }
    }

    #[test]
    fn live_segments_follow_the_recording_and_stay_after_it_stops() {
        let (_dir, mut state) = state(true);
        state.apply(&Event::RecordingStarted { meeting: M1 });
        state.apply(&Event::Segment(segment(M1, "hello")));
        state.apply(&Event::Segment(segment(MeetingId::new(9), "other")));
        assert_eq!(state.recording.as_ref().unwrap().segments.len(), 1);

        state.apply(&Event::RecordingStopped { meeting: M1 });
        assert!(!state.is_recording());
        // Queued chunks are still transcribed after the stop.
        state.apply(&Event::Segment(segment(M1, "late")));
        let texts: Vec<_> = state
            .last
            .as_ref()
            .unwrap()
            .segments
            .iter()
            .map(|s| s.text.as_str())
            .collect();
        assert_eq!(texts, ["hello", "late"]);
        assert_eq!(
            state.processing,
            [Processing {
                meeting: M1,
                progress: 0.0
            }]
        );
    }

    #[test]
    fn a_pause_is_marked_and_its_time_is_not_recorded() {
        let (_dir, mut state) = state(true);
        state.apply(&Event::RecordingStarted { meeting: M1 });
        assert!(!state.is_paused());
        let at = Duration::from_secs(5);
        state.apply(&Event::RecordingPaused { meeting: M1, at });
        // A pause for another meeting, or a repeat, changes nothing.
        state.apply(&Event::RecordingPaused {
            meeting: MeetingId::new(9),
            at,
        });
        state.apply(&Event::RecordingPaused { meeting: M1, at });
        assert!(state.is_paused());
        assert!(state.summary().starts_with("Monday: paused at 0:0"));
        let live = state.recording.as_ref().unwrap();
        assert_eq!(live.pauses, [Pause { at, length: None }]);

        // While paused, the time shown is where the recording stopped.
        assert_eq!(state.recording.as_ref().unwrap().recorded(), at);

        let paused_for = Duration::from_millis(30);
        state.apply(&Event::RecordingResumed {
            meeting: M1,
            paused_for,
        });
        assert!(!state.is_paused());
        assert!(state.summary().starts_with("Monday: recording "));
        let live = state.recording.as_ref().unwrap();
        // The engine's length is the one shown, and it is not recorded time.
        assert_eq!(live.pauses[0].length, Some(paused_for));
        let recorded = live.recorded();
        assert!(recorded <= live.since.elapsed().saturating_sub(paused_for));

        // Stopping while paused closes the pause too.
        state.apply(&Event::RecordingPaused {
            meeting: M1,
            at: Duration::from_secs(8),
        });
        state.apply(&Event::RecordingStopped { meeting: M1 });
        let last = state.last.as_ref().unwrap();
        assert!(!last.is_paused());
        assert!(last.pauses.iter().all(|p| p.length.is_some()));
    }

    #[test]
    fn processing_progress_then_ready() {
        let (_dir, mut state) = state(true);
        state.apply(&Event::RecordingStopped { meeting: M1 });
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
        assert_eq!(state.summary(), "Monday: models needed");
        state.apply(&Event::ModelDownload(Progress {
            done: 25,
            total: 100,
        }));
        assert_eq!(state.summary(), "Monday: downloading models 25%");
        let reaction = state.apply(&Event::Error(EngineError::Download("offline".into())));
        assert!(reaction.show_window);
        assert_eq!(
            state.models,
            ModelState::Missing {
                failed: Some("offline".into())
            }
        );
        state.apply(&Event::ModelsReady);
        assert_eq!(state.models, ModelState::Ready);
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
    fn writing_notes_shows_until_it_ends_and_a_failure_stays_with_its_meeting() {
        let (_dir, mut state) = state(true);
        state.apply(&Event::WritingNotes { meeting: M1 });
        assert_eq!(state.writing_notes, [M1]);
        assert_eq!(state.summary(), "Monday: writing notes");
        let reaction = state.apply(&Event::NotesFailed {
            meeting: M1,
            error: "Ollama is not running".into(),
        });
        assert!(!reaction.show_window);
        assert!(state.writing_notes.is_empty());
        assert!(state.problems.is_empty());
        assert_eq!(
            state.notes_failure,
            Some(NotesFailure {
                meeting: M1,
                error: "Ollama is not running".into()
            })
        );
        // Asking again clears the failure; success re-reads the meeting.
        state.apply(&Event::WritingNotes { meeting: M1 });
        assert_eq!(state.notes_failure, None);
        assert!(state.apply(&Event::NotesReady { meeting: M1 }).reload);
        assert!(state.writing_notes.is_empty());
        assert_eq!(state.summary(), "Monday: idle");
    }

    #[test]
    fn a_failed_import_is_a_problem_and_a_cancelled_one_is_not() {
        let (_dir, mut state) = state(true);
        state.apply(&importing(0.1));
        let reaction = state.apply(&Event::ImportFailed {
            error: "not a supported audio file".into(),
        });
        assert!(reaction.show_window);
        assert!(!state.is_importing());
        assert_eq!(
            state.problems,
            ["Could not import Standup.m4a: not a supported audio file"]
        );

        state.apply(&importing(0.1));
        state.apply(&Event::Imported { meeting: M1 });
        state.apply(&Event::MeetingDeleted { meeting: M1 });
        assert!(!state.apply(&Event::ImportCancelled).show_window);
        assert!(!state.is_importing());
        assert!(state.processing.is_empty());
        assert_eq!(state.problems.len(), 1);
    }
}
