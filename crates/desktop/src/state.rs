//! What the UI knows, built from engine events and store reads. Plain Rust
//! with no GPUI types, so its rules are unit-tested; the window renders it.

use std::time::Instant;

use monday_core::capture::Notice;
use monday_core::meeting::{MeetingId, Segment};
use monday_core::models::Progress;
use monday_core::{EngineError, Event};

use crate::library::Library;
use crate::settings::Settings;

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
}

#[derive(Debug, Clone, PartialEq)]
pub struct Processing {
    pub meeting: MeetingId,
    pub progress: f32,
}

#[derive(Debug)]
pub struct AppState {
    pub models: ModelState,
    pub recording: Option<Live>,
    /// The last meeting recorded in this session, kept on screen while it
    /// processes. Its segments stay visible after the recording stops.
    pub last: Option<Live>,
    pub processing: Vec<Processing>,
    /// Newest first.
    pub problems: Vec<String>,
    /// The latest capture notice, such as a device switch.
    pub notice: Option<String>,
    pub library: Library,
    /// The settings in effect. Only the shell changes them.
    pub settings: Settings,
    /// Why the recording shortcut is not registered, if it is not.
    pub hotkey_error: Option<String>,
    /// The settings window is waiting for a new shortcut, so the current
    /// one must not start a recording.
    pub capturing_shortcut: bool,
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
            problems: Vec::new(),
            notice: None,
            library,
            settings,
            hotkey_error: None,
            capturing_shortcut: false,
        }
    }

    pub fn is_recording(&self) -> bool {
        self.recording.is_some()
    }

    pub fn problem(&mut self, text: String) {
        self.problems.insert(0, text);
        self.problems.truncate(MAX_PROBLEMS);
    }

    pub fn apply(&mut self, event: &Event) -> Reaction {
        let mut reaction = Reaction::default();
        match event {
            Event::RecordingStarted { meeting } => {
                self.recording = Some(Live {
                    meeting: *meeting,
                    since: Instant::now(),
                    segments: Vec::new(),
                });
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
            Event::RecordingStopped { meeting } => {
                if self
                    .recording
                    .as_ref()
                    .is_some_and(|l| l.meeting == *meeting)
                {
                    self.last = self.recording.take();
                }
                self.set_progress(*meeting, 0.0);
                reaction.reload = true;
            }
            Event::Processing { meeting, progress } => self.set_progress(*meeting, *progress),
            Event::MeetingReady { meeting } => {
                self.processing.retain(|p| p.meeting != *meeting);
                reaction.reload = true;
                // Show the labelled transcript of what was just recorded.
                let just_recorded = self.last.as_ref().is_some_and(|l| l.meeting == *meeting);
                if just_recorded
                    && self.library.selected.is_none()
                    && !self.is_recording()
                    && let Err(error) = self.library.select(Some(*meeting))
                {
                    self.problem(error.to_string());
                }
            }
            Event::MeetingFailed { meeting, error } => {
                self.processing.retain(|p| p.meeting != *meeting);
                self.problem(format!("Processing meeting {meeting} failed: {error}"));
                reaction.reload = true;
                reaction.show_window = true;
            }
            Event::MeetingChanged { .. } | Event::MeetingDeleted { .. } => reaction.reload = true,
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

    fn set_progress(&mut self, meeting: MeetingId, progress: f32) {
        match self.processing.iter_mut().find(|p| p.meeting == meeting) {
            Some(entry) => entry.progress = progress,
            None => self.processing.push(Processing { meeting, progress }),
        }
    }

    /// One line for the tray tooltip.
    pub fn summary(&self) -> String {
        if let Some(live) = &self.recording {
            return format!(
                "Monday: recording {}",
                clock(live.since.elapsed().as_secs())
            );
        }
        if let Some(p) = self.processing.first() {
            return format!("Monday: processing {:.0}%", p.progress * 100.0);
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
    let (h, m, s) = (seconds / 3_600, seconds / 60 % 60, seconds % 60);
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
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

    #[test]
    fn clock_formats() {
        assert_eq!(clock(5), "0:05");
        assert_eq!(clock(754), "12:34");
        assert_eq!(clock(3_725), "1:02:05");
    }
}
