//! The engine (ARCHITECTURE "Core API"): plain std threads (D12).
//!
//! UIs send [`Command`]s through [`Engine::send`] and receive [`Event`]s on
//! the bounded channel returned by [`Engine::start`]. Reads go straight to
//! the store through [`Engine::store`]. Nothing here is async, so any UI
//! can bridge the event receiver into its own loop.
//!
//! Threads:
//! - the engine thread runs commands and owns the recording lifecycle;
//! - while recording: capture, one worker per track, and the transcriber
//!   (see [`crate::pipeline`]). Pausing stops capture, which releases the
//!   devices, and the meeting clock; resuming starts capture again into the
//!   same workers (see [`crate::clock`]);
//! - the processor finishes stopped and imported meetings one at a time: it
//!   waits for their transcription to drain, then diarizes. It also
//!   transcribes ready meetings or finds their speakers again (see
//!   [`crate::redo`]), in the same queue, so one heavy model job runs at a
//!   time;
//! - a download thread while models download;
//! - an import thread while a file is transcribed (see [`crate::import`]).
//!   It hands the new meeting to the processor; the import's cancel reaches
//!   that job too. One import runs at a time;
//! - the notes thread writes meeting notes, one meeting at a time (see
//!   [`crate::notes`]). It owns the [`NotesSetup`]. When the processor
//!   finishes a meeting it asks for notes, which are written then only if
//!   the user turned that on and the provider keeps the transcript on the
//!   device (D4);
//! - the dictation thread turns speech into text for other apps (see
//!   [`crate::dictation`]). It keeps its own speech model, and the cleanup
//!   model if it used one, loaded between dictations. Starting a
//!   recording cancels any dictation and unloads those models. Dictation
//!   during a meeting shares the recording's speech model. The dictation
//!   thread also hears command mode's spoken instruction (#82);
//! - a rewrite thread while command mode rewrites a selection (see
//!   [`crate::rewrite`]). The UI runs one at a time.
//!
//! On start, meetings left `Recording` by a crash become `Interrupted`
//! (D14) and can be finalised with [`Command::ProcessMeeting`]. Meetings
//! left `Processing` are processed again.

use std::fmt;
use std::num::NonZeroU16;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender, SyncSender};
use std::sync::{Arc, OnceLock};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime};

use crate::Compute;
use crate::audio::opus_file::{self, OpusWriter};
use crate::calendar::{
    CalendarCache, CalendarError, CalendarEvent, CalendarListing, CalendarSource, CalendarUpdate,
    Find,
};
use crate::capture::cpal::CpalSource;
use crate::capture::{self, Capture, CaptureSource, Feed, Notice, Sinks};
use crate::clock::MeetingClock;
use crate::data_dir::DataDir;
use crate::dictation::{
    self, AudioInput, Dictation, DictationError, DictationEvent, Mic, Recipe, WriteAgainEvent,
    Writing,
};
use crate::import;
use crate::meeting::{
    MeetingId, MeetingState, Moment, MomentId, NoteId, Segment, SegmentId, Source, Span, SpeakerId,
    Track,
};
use crate::models::{self, ModelFile, Pack, Progress, SpeechModel};
use crate::notes::{self, NotesError, Provider, TemplateId};
use crate::obsidian::{self, ObsidianError, ObsidianEvent, ObsidianRequest, ObsidianSetup};
use crate::pipeline::{
    self, LocalModels, MicControl, Models, PROGRESS_EVERY, ProcessError, TrackWorker, TranscribeJob,
};
use crate::redo::{self, Redo};
use crate::rewrite::{self, RewriteEvent};
use crate::store::{self, Store, StoreError};
use crate::word_list::Use;

/// Queued commands. Commands are rare and handled quickly.
const COMMAND_CAPACITY: usize = 16;
/// Queued events. Senders wait when this is full, so drain the receiver.
const EVENT_CAPACITY: usize = 256;

/// How long deleting a model waits for dictation to let go of it.
const RELEASE_TIMEOUT: Duration = Duration::from_secs(2);

/// Engine settings.
#[derive(Clone)]
pub struct Config {
    pub data_dir: DataDir,
    /// Where audio comes from. Defaults to the default mic and output.
    pub capture: Arc<dyn CaptureSource>,
    /// The models. Defaults to the downloaded models in the data folder.
    pub models: Arc<dyn Models>,
    /// The speech-to-text model. Defaults to Parakeet Ultra.
    pub speech: SpeechModel,
    /// Where speech and diarization run. Defaults to the CPU.
    pub compute: Compute,
    /// Who writes meeting notes, and when. Defaults to nobody.
    pub notes: NotesSetup,
    /// Calendar source used to title untitled meetings on finish (#33).
    pub calendar: CalendarSource,
    /// How long dictation keeps its speech model loaded when unused;
    /// `None`, the default, keeps it loaded.
    pub keep_speech_model: Option<Duration>,
    /// Whether dictation during a meeting is also recorded into the meeting's
    /// mic track (labeled as dictation). `false`, the default, mutes the
    /// meeting's mic track while dictating (#64).
    pub record_dictation_in_meeting: bool,
    /// How meeting notes go to Obsidian. `None`, the default, is off.
    pub obsidian: Option<ObsidianSetup>,
}

/// Who writes meeting notes, and whether they are written without asking.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NotesSetup {
    pub provider: Option<Provider>,
    /// Writes a meeting's notes as soon as it is ready. Only a provider
    /// that keeps the transcript on the device does this; the others always
    /// wait to be asked.
    pub automatic: bool,
    /// The template automatic notes are written with.
    pub template: TemplateId,
}

impl Config {
    pub fn new(data_dir: DataDir) -> Self {
        let models = Arc::new(LocalModels {
            dir: data_dir.models(),
        });
        Self {
            data_dir,
            capture: Arc::new(CpalSource::default()),
            models,
            speech: SpeechModel::default(),
            compute: Compute::Cpu,
            notes: NotesSetup::default(),
            calendar: CalendarSource::Off,
            keep_speech_model: None,
            record_dictation_in_meeting: false,
            obsidian: None,
        }
    }

    #[must_use]
    pub fn with_capture(mut self, capture: impl CaptureSource + 'static) -> Self {
        self.capture = Arc::new(capture);
        self
    }

    #[must_use]
    pub fn with_speech(mut self, speech: SpeechModel) -> Self {
        self.speech = speech;
        self
    }

    #[must_use]
    pub fn with_compute(mut self, compute: Compute) -> Self {
        self.compute = compute;
        self
    }

    #[must_use]
    pub fn with_notes(mut self, notes: NotesSetup) -> Self {
        self.notes = notes;
        self
    }

    #[must_use]
    pub fn with_calendar(mut self, calendar: CalendarSource) -> Self {
        self.calendar = calendar;
        self
    }

    #[must_use]
    pub fn with_keep_speech_model(mut self, keep: Option<Duration>) -> Self {
        self.keep_speech_model = keep;
        self
    }

    #[must_use]
    pub fn with_record_dictation_in_meeting(mut self, on: bool) -> Self {
        self.record_dictation_in_meeting = on;
        self
    }

    #[must_use]
    pub fn with_obsidian(mut self, obsidian: Option<ObsidianSetup>) -> Self {
        self.obsidian = obsidian;
        self
    }

    #[must_use]
    pub fn with_models(mut self, models: impl Models + 'static) -> Self {
        self.models = Arc::new(models);
        self
    }
}

/// A request from a UI. Each one's outcome arrives as an [`Event`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    StartRecording,
    /// Starts recording with an initial title already set (for example, from a
    /// calendar event, #33). Blank titles behave like [`Self::StartRecording`].
    StartRecordingTitled(String),
    /// Starts recording for a calendar event occurrence: its title, and its
    /// id, stored on the meeting so the meeting joins the event's note.
    StartRecordingForEvent {
        title: String,
        event: String,
    },
    StopRecording,
    /// Stops capturing without ending the meeting (#15). Nothing is
    /// captured, written or transcribed until `ResumeRecording`. Pausing a
    /// paused recording does nothing.
    PauseRecording,
    /// Captures again after a pause. Resuming a recording that is not
    /// paused does nothing.
    ResumeRecording,
    /// Marks the current moment on the meeting clock (#108).
    MarkMoment,
    /// Marks a moment at `at` on a meeting's clock (#108), e.g. from a
    /// transcript section after recording or import.
    AddMoment {
        meeting: MeetingId,
        at: Duration,
    },
    /// Removes one marked moment from its meeting (#108).
    DeleteMoment(MomentId),
    /// Finalises an `Interrupted` meeting or retries a `Failed` one.
    ProcessMeeting(MeetingId),
    /// Transcribes a `Ready` meeting again with the speech model in use, or
    /// finds its speakers again: all of it (`part` is `None`), or the lines
    /// within `part`, on the meeting clock. Speaker names are kept, and the
    /// meeting stays `Ready`. Its outcome arrives as [`Event::Redone`] or
    /// [`Event::RedoFailed`].
    Redo {
        meeting: MeetingId,
        redo: Redo,
        part: Option<Span>,
    },
    /// Downloads the files this pack still needs (D9). A speech model's
    /// pack includes the models every speech model shares. One download
    /// runs at a time.
    DownloadModels(Pack),
    /// Stops the running download. Its finished files are kept, and a
    /// part-downloaded file resumes next time.
    CancelDownload,
    /// Transcribes with this model from the next recording or import on. A
    /// recording in progress keeps its model. Dictation uses it when its
    /// recipe's own model is not downloaded.
    UseSpeechModel(SpeechModel),
    /// Deletes a pack's own files. Not the speech model recordings use, nor
    /// one the dictation going on needs, nor one downloading.
    DeleteModels(Pack),
    RenameMeeting {
        meeting: MeetingId,
        title: Option<String>,
    },
    /// Adds a tag, such as a project or client. A tag that differs from
    /// one in use only by case is that tag.
    TagMeeting {
        meeting: MeetingId,
        tag: String,
    },
    /// Takes a tag off, ignoring case.
    UntagMeeting {
        meeting: MeetingId,
        tag: String,
    },
    /// `None` or blank clears the name back to "Speaker N".
    RenameSpeaker {
        speaker: SpeakerId,
        name: Option<String>,
    },
    /// Names several speakers at once, in one change, such as joining two
    /// labels for one person, or undoing that.
    RenameSpeakers(Vec<(SpeakerId, Option<String>)>),
    /// Moves every segment of `from` to `into` and removes `from`.
    MergeSpeakers {
        from: SpeakerId,
        into: SpeakerId,
    },
    /// Corrects a line's text by hand, in a `Ready` meeting. The word list
    /// leaves it alone from then on. Blank text is refused.
    EditSegment {
        segment: SegmentId,
        text: String,
    },
    /// Gives one remote segment to another speaker.
    MoveSegment {
        segment: SegmentId,
        speaker: SpeakerId,
    },
    /// Deletes the meeting's transcript and audio.
    DeleteMeeting(MeetingId),
    /// Captures from these devices from now on. A recording in progress
    /// moves to them at once, with a moment of silence while they open; a
    /// paused one moves when it resumes.
    UseDevices(CpalSource),
    /// Runs speech and diarization here from the next recording or
    /// processing on. A recording in progress, and processing already
    /// queued, keep their choice.
    UseCompute(Compute),
    /// Makes a meeting from an audio file (#16): WAV, MP3, M4A/AAC, FLAC,
    /// Ogg Vorbis or Opus. One import runs at a time.
    ImportFile(PathBuf),
    /// Stops the running import and removes what it made. Does nothing if
    /// no import is running.
    CancelImport,
    /// Writes notes this way from now on.
    UseNotes(NotesSetup),
    /// Writes to Obsidian this way from now on. `None` turns it off;
    /// nothing is lost, as turning it on again compares every block.
    UseObsidian(Option<ObsidianSetup>),
    /// Makes, or opens, the Obsidian note for a calendar event occurrence.
    /// Ends in one `ObsidianEvent::NoteOpened` or `Failed`.
    PrepNote(String),
    /// Writes the meeting's block into its Obsidian note, making the note
    /// if it has none, and opens it. Ends in one `NoteOpened` or `Failed`.
    SendToObsidian(MeetingId),
    /// Writes, or rewrites, a `Ready` meeting's notes with `provider`.
    /// Rewriting replaces the user's edits.
    WriteNotes {
        meeting: MeetingId,
        template: TemplateId,
        provider: Provider,
    },
    /// Changes one note's text; blank text removes the note.
    EditNote {
        note: NoteId,
        text: String,
    },
    /// The person finished typing their own notes, which the store already
    /// has. Saving each pause in typing sends nothing; this one lets the
    /// meeting's Obsidian note follow.
    MyNotesTyped(MeetingId),
    /// Listens to the microphone for dictation. Works while a meeting
    /// records too (#64). Its outcome arrives as [`Event::Dictation`].
    /// Follow it with `UseRecipe`: until then speech is kept but not
    /// transcribed. Stopped without one, it gives the words as heard.
    StartDictation,
    /// Says how to make the dictation that is listening. Sent again, it
    /// replaces the last one, for everything said so far too.
    UseRecipe(Recipe),
    /// Writes what an earlier dictation heard
    /// ([`Dictated::heard`](crate::dictation::Dictated)) in another way. Its
    /// outcome arrives as [`Event::WriteAgain`]. A new dictation, or
    /// `CancelDictation`, ends it.
    WriteAgain {
        heard: String,
        /// `None` keeps the words as heard.
        writing: Option<Writing>,
    },
    /// Stops listening and turns what was said into text.
    StopDictation,
    /// Stops listening and keeps nothing.
    CancelDictation,
    /// Listens for a command-mode instruction (#82), as `StartDictation`
    /// does, but keeps it as heard and without snippets. `StopDictation` and
    /// `CancelDictation` end it, and its text arrives as
    /// [`DictationEvent::Done`].
    StartInstruction,
    /// Rewrites `selection` as `instruction` asks. Its outcome arrives as
    /// [`Event::Rewrite`]. The writer is named each time, so the UI decides
    /// which model runs and where the text goes.
    Rewrite {
        writer: crate::dictation::Writer,
        selection: String,
        instruction: String,
    },
    /// Abandons the running rewrite, which then ends as
    /// [`RewriteEvent::Cancelled`].
    CancelRewrite,
    /// Unloads dictation's speech model after this long unused; `None`
    /// keeps it loaded.
    KeepSpeechModel(Option<Duration>),
    /// Controls whether dictation during a meeting is recorded into the
    /// meeting's mic track (labeled as dictation) or muted from it (#64).
    RecordDictationInMeeting(bool),
}

/// Something that happened in the engine, in the order it happened.
#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    RecordingStarted {
        meeting: MeetingId,
    },
    /// A live transcript line, already stored.
    Segment(Segment),
    /// A capture problem or change. Recording continues.
    Notice(Notice),
    /// Capture stopped; the meeting is still recording. `at` is the pause
    /// point on the meeting clock, which stands still until it resumes.
    RecordingPaused {
        meeting: MeetingId,
        at: Duration,
    },
    /// Capture started again. `paused_for` is how long the pause lasted,
    /// as stored.
    RecordingResumed {
        meeting: MeetingId,
        paused_for: Duration,
    },
    /// A moment was marked on the meeting clock, already stored (#108).
    MomentMarked {
        meeting: MeetingId,
        moment: Moment,
    },
    RecordingStopped {
        meeting: MeetingId,
    },
    /// Processing a stopped meeting; `progress` runs from 0 to 1.
    Processing {
        meeting: MeetingId,
        progress: f32,
    },
    /// Processing finished; the meeting is `Ready`.
    MeetingReady {
        meeting: MeetingId,
    },
    /// Processing failed; the meeting is `Failed` and can be retried.
    MeetingFailed {
        meeting: MeetingId,
        error: String,
    },
    /// Part or all of a `Ready` meeting is being transcribed or having its
    /// speakers found again; `progress` runs from 0 to 1. It may wait
    /// behind other processing at 0.
    Redoing {
        meeting: MeetingId,
        redo: Redo,
        progress: f32,
    },
    /// The meeting was done again; re-read it.
    Redone {
        meeting: MeetingId,
        redo: Redo,
    },
    /// Doing it again failed. The transcript is as it was.
    RedoFailed {
        meeting: MeetingId,
        redo: Redo,
        error: String,
    },
    /// A title, tag, speaker, segment or state changed; re-read the meeting.
    MeetingChanged {
        meeting: MeetingId,
    },
    MeetingDeleted {
        meeting: MeetingId,
    },
    /// A file is being decoded and transcribed; `progress` runs from 0 to
    /// 1. No meeting exists yet.
    Importing {
        file: PathBuf,
        progress: f32,
    },
    /// The imported file is now a `Processing` meeting. `Processing` and
    /// then `MeetingReady` or `MeetingFailed` follow, as for a recording.
    Imported {
        meeting: MeetingId,
    },
    /// The import stopped on request. If its meeting already existed, it
    /// was deleted, and `MeetingDeleted` came first.
    ImportCancelled,
    /// The file could not be imported; nothing was kept.
    ImportFailed {
        error: String,
    },
    /// Notes are being written for the meeting.
    WritingNotes {
        meeting: MeetingId,
    },
    /// The meeting's notes were written and stored.
    NotesReady {
        meeting: MeetingId,
    },
    /// The notes could not be written. Earlier notes are kept.
    NotesFailed {
        meeting: MeetingId,
        error: String,
    },
    /// A download's progress, in bytes.
    ModelDownload {
        pack: Pack,
        progress: Progress,
    },
    /// Every file this pack needs is installed.
    ModelsReady(Pack),
    /// The download stopped on request.
    DownloadCancelled(Pack),
    ModelsDeleted(Pack),
    /// A dictation's progress and its text.
    Dictation(DictationEvent),
    /// How writing a dictation again ended. Every `WriteAgain` ends in
    /// exactly one.
    WriteAgain(WriteAgainEvent),
    /// How a rewrite ended. Every `Rewrite` ends in exactly one.
    Rewrite(RewriteEvent),
    /// A calendar refresh succeeded; `events` is the number of `VEVENT` entries.
    CalendarRefreshed {
        events: usize,
    },
    /// A calendar refresh or match failed. Messages never include the URL.
    CalendarFailed {
        error: String,
    },
    /// News from the Obsidian thread.
    Obsidian(ObsidianEvent),
    /// Something failed. The engine keeps running.
    Error(EngineError),
}

/// What went wrong. Carries text rather than sources so events stay
/// cloneable.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EngineError {
    /// `StartRecording` while a meeting is already recording.
    AlreadyRecording {
        meeting: MeetingId,
    },
    /// `StopRecording`, `PauseRecording` or `ResumeRecording` while nothing
    /// is recording.
    NotRecording,
    /// Recording needs the models; send `DownloadModels` first.
    ModelsMissing,
    /// The command does not fit the meeting's state.
    NotAllowed(String),
    /// Audio capture could not start.
    Capture(String),
    /// Audio could not be saved.
    Audio(String),
    Transcription(String),
    Store(String),
    Download {
        pack: Pack,
        why: String,
    },
}

impl fmt::Display for EngineError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::AlreadyRecording { meeting } => {
                write!(f, "meeting {meeting} is already recording")
            }
            Self::NotRecording => f.write_str("no meeting is recording"),
            Self::ModelsMissing => f.write_str("the speech models are not downloaded yet"),
            Self::NotAllowed(why) => f.write_str(why),
            Self::Capture(why) => write!(f, "could not start recording: {why}"),
            Self::Audio(why) => write!(f, "audio problem: {why}"),
            Self::Transcription(why) => write!(f, "transcription problem: {why}"),
            Self::Store(why) => write!(f, "could not save: {why}"),
            Self::Download { pack, why } => write!(f, "downloading {pack} failed: {why}"),
        }
    }
}

impl std::error::Error for EngineError {}

impl From<StoreError> for EngineError {
    fn from(error: StoreError) -> Self {
        Self::Store(error.to_string())
    }
}

/// [`Engine::send`] failed because the engine thread is gone (it panicked).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EngineStopped;

impl fmt::Display for EngineStopped {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("the engine thread has stopped")
    }
}

impl std::error::Error for EngineStopped {}

/// Pending calendar listing returned by [`Engine::request_calendar_events`].
///
/// Dropping this handle marks the request cancelled so the calendar thread can
/// skip it if it has not started yet.
pub struct CalendarPending<T> {
    rx: Receiver<Result<T, CalendarError>>,
    cancelled: Arc<AtomicBool>,
}

impl<T> CalendarPending<T> {
    pub fn recv_timeout(
        &self,
        timeout: Duration,
    ) -> Result<Result<T, CalendarError>, mpsc::RecvTimeoutError> {
        self.rx.recv_timeout(timeout)
    }
}

impl<T> Drop for CalendarPending<T> {
    fn drop(&mut self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }
}

/// Handle to the engine.
///
/// Call [`Engine::shutdown`] to stop it. Dropping the handle also ends the
/// engine, but does not wait for it.
pub struct Engine {
    commands: SyncSender<Command>,
    calendar: Sender<CalendarRequest>,
    obsidian: Sender<ObsidianRequest>,
    thread: JoinHandle<()>,
    store: Store,
    config: Config,
}

impl Engine {
    /// Opens the store, recovers from any crash, and starts the engine
    /// thread. Returns the handle and the event receiver.
    pub fn start(config: Config) -> Result<(Self, Receiver<Event>), StoreError> {
        let store = Store::open(&config.data_dir)?;
        let engine_store = Store::open(&config.data_dir)?;
        let dictation_store = Store::open(&config.data_dir)?;
        let recovery = engine_store.recover()?;
        for meeting in &recovery.interrupted {
            log::warn!("meeting {meeting} was interrupted; it can be finalised");
        }
        if let Err(error) = engine_store.remove_orphan_audio() {
            log::warn!("could not remove leftover audio: {error}");
        }
        // From an import the app stopped during; the file it came from is
        // untouched.
        import::remove_stale_scratch(&config.data_dir);
        let (commands, inbox) = mpsc::sync_channel(COMMAND_CAPACITY);
        let (events, outbox) = mpsc::sync_channel(EVENT_CAPACITY);
        let (calendar, calendar_queue) = mpsc::channel();
        let thread_calendar = calendar.clone();
        let (obsidian, obsidian_queue) = mpsc::channel();
        let thread_obsidian = obsidian.clone();
        let thread_config = config.clone();
        let thread = thread::Builder::new()
            .name("monday-engine".into())
            .spawn(move || {
                let mut engine = EngineThread::new(
                    thread_config,
                    engine_store,
                    dictation_store,
                    events,
                    (thread_calendar, calendar_queue),
                    (thread_obsidian, obsidian_queue),
                );
                for meeting in recovery.unfinished {
                    engine.requeue(meeting);
                }
                engine.run(&inbox);
            })?;
        Ok((
            Self {
                commands,
                calendar,
                obsidian,
                thread,
                store,
                config,
            },
            outbox,
        ))
    }

    /// Queues a command. Its outcome arrives as an [`Event`].
    pub fn send(&self, command: Command) -> Result<(), EngineStopped> {
        self.commands.send(command).map_err(|_| EngineStopped)
    }

    /// Read-only access to meetings and transcripts.
    pub fn store(&self) -> &Store {
        &self.store
    }

    /// Reads calendar events from `source` from now on (#33). Queued directly
    /// on the calendar thread so subsequent listings always see the new source.
    pub fn use_calendar(&self, source: CalendarSource) {
        let _ = self.calendar.send(CalendarRequest::Use(source));
    }

    /// Forces a reload of the configured calendar source (bypassing backoff)
    /// and delivers the outcome on the returned channel.
    pub fn refresh_calendar(&self) -> Receiver<Result<usize, CalendarError>> {
        let (reply, rx) = mpsc::sync_channel(1);
        let _ = self.calendar.send(CalendarRequest::Refresh { reply });
        rx
    }

    /// Requests expanded calendar events for `start..end` on the calendar
    /// thread without blocking the caller while queuing.
    pub fn request_calendar_events(
        &self,
        start: SystemTime,
        end: SystemTime,
    ) -> CalendarPending<CalendarListing> {
        let (reply, rx) = mpsc::sync_channel(1);
        let cancelled = Arc::new(AtomicBool::new(false));
        let _ = self.calendar.send(CalendarRequest::List {
            start,
            end,
            cancelled: cancelled.clone(),
            reply,
        });
        CalendarPending { rx, cancelled }
    }

    pub fn data_dir(&self) -> &DataDir {
        &self.config.data_dir
    }

    /// The templates of the vault Settings names, or of the active vault.
    pub fn obsidian_templates(&self) -> Receiver<Result<Vec<String>, ObsidianError>> {
        let (reply, rx) = mpsc::sync_channel(1);
        let _ = self.obsidian.send(ObsidianRequest::Templates(reply));
        rx
    }

    /// Files `pack` still needs. Recording needs none missing for the
    /// speech model in use.
    pub fn missing_models(&self, pack: Pack) -> Vec<ModelFile> {
        self.config.models.missing(pack)
    }

    /// Stops the engine and waits for its threads.
    ///
    /// Commands already queued run first. A meeting still recording is
    /// stopped, and its queued speech is transcribed, before this returns.
    /// Diarization is abandoned; that meeting stays `Processing` and is
    /// processed again on the next start. Returns `Err` with the panic
    /// payload if the engine thread panicked.
    pub fn shutdown(self) -> thread::Result<()> {
        let Self {
            commands,
            calendar,
            obsidian,
            thread,
            ..
        } = self;
        drop(commands);
        drop(calendar);
        drop(obsidian);
        thread.join()
    }
}

/// The threads of one recording, finished by the processor.
struct Session {
    meeting: MeetingId,
    /// Where audio comes from. Changes when the user picks other devices
    /// (see `Engine::switch_devices`).
    source: Arc<dyn CaptureSource>,
    /// `None` while paused. Dropping it stops capture and releases the
    /// devices; whether the recording is paused is the clock's to say.
    capture: Option<Box<dyn Capture>>,
    /// The track channels' senders, kept so capture can restart into the
    /// same workers. Dropping them (with the capture) ends the workers.
    sinks: Sinks,
    stop_at: Arc<OnceLock<Duration>>,
    clock: Arc<MeetingClock>,
    threads: SessionThreads,
    /// Where this meeting's speech and diarization run, fixed at start so
    /// the whole meeting uses one choice.
    compute: Compute,
    /// Tells the mic track worker when dictation starts or stops (#64).
    mic_control: Sender<MicControl>,
    /// Shared transcriber channel so dictation during a meeting reuses the
    /// loaded speech model (#64).
    transcriber_tx: Sender<TranscribeJob>,
}

struct SessionThreads {
    workers: Vec<JoinHandle<Duration>>,
    transcriber: JoinHandle<()>,
    notices: JoinHandle<()>,
}

impl SessionThreads {
    /// Waits until the audio is saved and every chunk is transcribed.
    fn join(self) {
        for worker in self.workers {
            if worker.join().is_err() {
                log::error!("a track worker panicked");
            }
        }
        if self.transcriber.join().is_err() {
            log::error!("the transcriber panicked");
        }
        let _ = self.notices.join();
    }
}

/// Work for the processor thread, done one at a time.
enum Work {
    Process(Job),
    /// Transcribe a ready meeting or find its speakers again.
    Redo {
        meeting: MeetingId,
        redo: Redo,
        part: Option<Span>,
        /// The speech model and where it runs: the settings when queued.
        speech: SpeechModel,
        compute: Compute,
    },
}

/// Diarizing a meeting, for the processor thread.
struct Job {
    meeting: MeetingId,
    ended_at: SystemTime,
    /// Present for a meeting that just stopped: its threads finish first.
    threads: Option<SessionThreads>,
    /// Where diarization runs: the setting when the job was queued.
    compute: Compute,
    /// Present for an imported file: its cancel stops diarization, and the
    /// import ends when the job does.
    import: Option<Arc<import::Control>>,
}

/// The latest import.
struct ImportRun {
    control: Arc<import::Control>,
    thread: JoinHandle<()>,
}

struct EngineThread {
    config: Config,
    store: Store,
    events: SyncSender<Event>,
    recording: Option<Session>,
    jobs: Option<Sender<Work>>,
    processor: Option<JoinHandle<()>>,
    cancel: Arc<AtomicBool>,
    download: Option<Download>,
    import: Option<ImportRun>,
    notes: Option<Sender<NotesRequest>>,
    notes_thread: Option<JoinHandle<()>>,
    calendar: Option<Sender<CalendarRequest>>,
    calendar_thread: Option<JoinHandle<()>>,
    obsidian: Option<Sender<ObsidianRequest>>,
    obsidian_thread: Option<JoinHandle<()>>,
    /// `None` if its thread could not start.
    dictation: Option<Dictation>,
    /// Stops the latest rewrite.
    rewrite: Option<Arc<AtomicBool>>,
    /// Shared with the active recording's mic track worker (#64).
    record_dictation_in_meeting: Arc<AtomicBool>,
}

/// The model download running, or just finished.
struct Download {
    pack: Pack,
    cancel: Arc<AtomicBool>,
    /// Set just before the worker emits its final event so an immediate
    /// follow-up `DownloadModels` never races thread exit.
    done: Arc<AtomicBool>,
    thread: JoinHandle<()>,
}

impl Download {
    fn is_running(&self) -> bool {
        !self.done.load(Ordering::Acquire) && !self.thread.is_finished()
    }
}

/// Work for the notes thread.
enum NotesRequest {
    /// Write notes this way from now on.
    Use(NotesSetup),
    /// The user asked for this meeting's notes.
    Write(MeetingId, TemplateId, Provider),
    /// The meeting just became ready: write its notes if the setup says to.
    Ready(MeetingId),
}

/// Work for the calendar thread (#33).
enum CalendarRequest {
    /// Read calendar events from this source from now on.
    Use(CalendarSource),
    /// Populate or refresh the cache if stale, respecting backoff.
    Warm,
    /// Force a reload (bypassing backoff) and reply with the outcome.
    Refresh {
        reply: SyncSender<Result<usize, CalendarError>>,
    },
    /// Find the best-matching event title for a finished recording.
    Match {
        start: SystemTime,
        end: SystemTime,
        reply: SyncSender<Result<Option<String>, CalendarError>>,
    },
    /// Find one event occurrence (see [`Find`]).
    Find {
        find: Find,
        reply: SyncSender<Result<Option<CalendarEvent>, CalendarError>>,
    },
    /// List expanded events overlapping `start..end` for the calendar UI.
    List {
        start: SystemTime,
        end: SystemTime,
        cancelled: Arc<AtomicBool>,
        reply: SyncSender<Result<CalendarListing, CalendarError>>,
    },
}

impl EngineThread {
    fn new(
        config: Config,
        store: Store,
        dictation_store: Store,
        events: SyncSender<Event>,
        (calendar, calendar_queue): (Sender<CalendarRequest>, Receiver<CalendarRequest>),
        (obsidian, obsidian_queue): (Sender<ObsidianRequest>, Receiver<ObsidianRequest>),
    ) -> Self {
        let cancel = Arc::new(AtomicBool::new(false));
        let (notes, notes_queue) = mpsc::channel();
        let notes_thread = {
            let (config, events, cancel) = (config.clone(), events.clone(), cancel.clone());
            let obsidian = obsidian.clone();
            thread::Builder::new()
                .name("monday-notes".into())
                .spawn(move || run_notes(&config, &notes_queue, &events, &cancel, &obsidian))
                .map_err(|error| log::error!("could not start the notes thread: {error}"))
                .ok()
        };
        let calendar_thread = {
            let (source, events, cancel) =
                (config.calendar.clone(), events.clone(), cancel.clone());
            thread::Builder::new()
                .name("monday-calendar".into())
                .spawn(move || run_calendar(source, &calendar_queue, &events, &cancel))
                .map_err(|error| log::error!("could not start the calendar thread: {error}"))
                .ok()
        };
        let obsidian_thread = {
            let (config, events, cancel) = (config.clone(), events.clone(), cancel.clone());
            let calendar = CalendarLookup(calendar.clone());
            thread::Builder::new()
                .name("monday-obsidian".into())
                .spawn(move || {
                    obsidian::run_obsidian(
                        &config.data_dir,
                        config.obsidian.clone(),
                        &obsidian_queue,
                        &events,
                        &calendar,
                        &cancel,
                    );
                })
                .map_err(|error| log::error!("could not start the Obsidian thread: {error}"))
                .ok()
        };
        let (jobs, queue) = mpsc::channel();
        let processor = {
            let (config, events, cancel) = (config.clone(), events.clone(), cancel.clone());
            let (notes, calendar) = (notes.clone(), calendar.clone());
            let later = Later {
                notes,
                calendar,
                obsidian: obsidian.clone(),
            };
            thread::Builder::new()
                .name("monday-processor".into())
                .spawn(move || run_processor(&config, &queue, &events, &cancel, &later))
                .map_err(|error| log::error!("could not start the processor: {error}"))
                .ok()
        };
        let dictation = Dictation::start(
            config.models.clone(),
            dictation_store,
            config.keep_speech_model,
            events.clone(),
        )
        .map_err(|error| log::error!("could not start the dictation thread: {error}"))
        .ok();
        let record_dictation_in_meeting =
            Arc::new(AtomicBool::new(config.record_dictation_in_meeting));
        Self {
            config,
            store,
            events,
            recording: None,
            jobs: Some(jobs),
            processor,
            cancel,
            download: None,
            import: None,
            notes: Some(notes),
            notes_thread,
            calendar: Some(calendar),
            calendar_thread,
            obsidian: Some(obsidian),
            obsidian_thread,
            dictation,
            rewrite: None,
            record_dictation_in_meeting,
        }
    }

    /// Files the speech model in use still needs.
    fn missing_models(&self) -> Vec<ModelFile> {
        self.config.models.missing(Pack::Speech(self.config.speech))
    }

    fn emit(&self, event: Event) {
        // A renamed speaker or edited line changes the meeting's block.
        if let Event::MeetingChanged { meeting } = &event {
            self.ask_obsidian(ObsidianRequest::Changed(*meeting));
        }
        // The UI may have dropped its receiver while quitting; that is fine.
        let _ = self.events.send(event);
    }

    fn ask_obsidian(&self, request: ObsidianRequest) {
        if let Some(obsidian) = &self.obsidian {
            let _ = obsidian.send(request);
        }
    }

    fn error(&self, error: EngineError) {
        log::warn!("{error}");
        self.emit(Event::Error(error));
    }

    fn run(&mut self, inbox: &Receiver<Command>) {
        // Ends once the handle's sender is dropped, after draining queued
        // commands.
        for command in inbox {
            if let Err(error) = self.handle(command) {
                self.error(error);
            }
        }
        if let Some(dictation) = self.dictation.take() {
            dictation.shut_down();
        }
        // Its thread ends on its own; its event finds no one listening.
        self.cancel_rewrite();
        // Abandon diarization, but let queued transcription finish.
        self.cancel.store(true, Ordering::Relaxed);
        if self.recording.is_some() {
            let _ = self.stop();
        }
        // Before the processor goes: an import may be queueing its meeting,
        // or the processor diarizing it.
        if let Some(run) = self.import.take() {
            run.control.shut_down();
            if run.thread.join().is_err() {
                log::error!("the import thread panicked");
            }
        }
        self.jobs = None;
        if let Some(processor) = self.processor.take()
            && processor.join().is_err()
        {
            log::error!("the processor panicked");
        }
        // After the processor, which also sends it work. The cancel above
        // abandons notes being written.
        self.notes = None;
        if let Some(notes) = self.notes_thread.take()
            && notes.join().is_err()
        {
            log::error!("the notes thread panicked");
        }
        // Before the calendar thread, which it asks about events.
        self.obsidian = None;
        if let Some(obsidian) = self.obsidian_thread.take()
            && obsidian.join().is_err()
        {
            log::error!("the Obsidian thread panicked");
        }
        self.calendar = None;
        if let Some(calendar) = self.calendar_thread.take()
            && calendar.join().is_err()
        {
            log::error!("the calendar thread panicked");
        }
        if let Some(download) = self.download.take() {
            download.cancel.store(true, Ordering::Relaxed);
            let _ = download.thread.join();
        }
    }

    #[expect(clippy::too_many_lines, reason = "one short arm per command")]
    fn handle(&mut self, command: Command) -> Result<(), EngineError> {
        match command {
            Command::StartRecording => self.start(None, None),
            Command::StartRecordingTitled(title) => self.start(Some(&title), None),
            Command::StartRecordingForEvent { title, event } => {
                self.start(Some(&title), Some(&event))
            }
            Command::StopRecording => self.stop(),
            Command::PauseRecording => self.pause(),
            Command::ResumeRecording => self.resume(),
            Command::MarkMoment => self.mark_moment(),
            Command::AddMoment { meeting, at } => {
                let moment = self.store.add_moment(meeting, at)?;
                log::info!(
                    "meeting {meeting} marked moment {} at {:.1} s",
                    moment.id,
                    at.as_secs_f64()
                );
                self.emit(Event::MeetingChanged { meeting });
                Ok(())
            }
            Command::DeleteMoment(moment) => {
                let meeting = self.store.delete_moment(moment)?;
                self.emit(Event::MeetingChanged { meeting });
                Ok(())
            }
            Command::ProcessMeeting(meeting) => self.process(meeting),
            Command::Redo {
                meeting,
                redo,
                part,
            } => self.redo(meeting, redo, part),
            Command::DownloadModels(pack) => self.download_models(pack),
            Command::CancelDownload => {
                if let Some(download) = self.download.as_ref().filter(|d| d.is_running()) {
                    download.cancel.store(true, Ordering::Relaxed);
                }
                Ok(())
            }
            Command::UseSpeechModel(speech) => {
                self.config.speech = speech;
                // Dictation's loaded model is the old one; free its memory.
                self.dictate(dictation::Request::Unload);
                Ok(())
            }
            Command::DeleteModels(pack) => self.delete_models(pack),
            Command::RenameMeeting { meeting, title } => {
                self.store.rename_meeting(meeting, title.as_deref())?;
                self.emit(Event::MeetingChanged { meeting });
                Ok(())
            }
            Command::TagMeeting { meeting, tag } => {
                self.store.tag_meeting(meeting, &tag)?;
                self.emit(Event::MeetingChanged { meeting });
                Ok(())
            }
            Command::UntagMeeting { meeting, tag } => {
                self.store.untag_meeting(meeting, &tag)?;
                self.emit(Event::MeetingChanged { meeting });
                Ok(())
            }
            Command::RenameSpeaker { speaker, name } => {
                let meeting = self.store.rename_speaker(speaker, name.as_deref())?;
                self.emit(Event::MeetingChanged { meeting });
                Ok(())
            }
            Command::RenameSpeakers(names) => {
                for meeting in self.store.rename_speakers(&names)? {
                    self.emit(Event::MeetingChanged { meeting });
                }
                Ok(())
            }
            Command::MergeSpeakers { from, into } => {
                let meeting = self.store.merge_speakers(from, into)?;
                self.emit(Event::MeetingChanged { meeting });
                Ok(())
            }
            Command::EditSegment { segment, text } => {
                let meeting = self.store.edit_segment(segment, &text)?;
                self.emit(Event::MeetingChanged { meeting });
                Ok(())
            }
            Command::MoveSegment { segment, speaker } => {
                let meeting = self.store.move_segment(segment, speaker)?;
                self.emit(Event::MeetingChanged { meeting });
                Ok(())
            }
            Command::DeleteMeeting(meeting) => self.delete(meeting),
            Command::UseDevices(devices) => {
                self.config.capture = Arc::new(devices);
                self.switch_devices()
            }
            Command::UseCompute(compute) => {
                self.config.compute = compute;
                Ok(())
            }
            Command::ImportFile(file) => self.import(file),
            Command::CancelImport => {
                if let Some(run) = self.import.as_ref().filter(|run| run.control.is_busy()) {
                    run.control.cancel();
                }
                Ok(())
            }
            Command::UseNotes(setup) => {
                self.ask_notes(NotesRequest::Use(setup));
                Ok(())
            }
            Command::UseObsidian(setup) => {
                self.ask_obsidian(ObsidianRequest::Use(setup));
                Ok(())
            }
            Command::PrepNote(event) => {
                self.ask_obsidian(ObsidianRequest::Prep(event));
                Ok(())
            }
            Command::SendToObsidian(meeting) => {
                self.ask_obsidian(ObsidianRequest::Send(meeting));
                Ok(())
            }
            Command::WriteNotes {
                meeting,
                template,
                provider,
            } => {
                self.ask_notes(NotesRequest::Write(meeting, template, provider));
                Ok(())
            }
            Command::EditNote { note, text } => {
                let meeting = self.store.edit_note(note, &text)?;
                self.emit(Event::MeetingChanged { meeting });
                Ok(())
            }
            Command::MyNotesTyped(meeting) => {
                self.emit(Event::MeetingChanged { meeting });
                Ok(())
            }
            Command::StartDictation => {
                self.start_dictation(Use::Dictation);
                Ok(())
            }
            Command::StartInstruction => {
                self.start_dictation(Use::Instruction);
                Ok(())
            }
            Command::Rewrite {
                writer,
                selection,
                instruction,
            } => {
                self.rewrite(writer, selection, instruction);
                Ok(())
            }
            Command::CancelRewrite => {
                self.cancel_rewrite();
                Ok(())
            }
            Command::StopDictation => {
                self.dictate(dictation::Request::Stop);
                Ok(())
            }
            Command::CancelDictation => {
                self.dictate(dictation::Request::Cancel);
                Ok(())
            }
            Command::KeepSpeechModel(keep) => {
                self.config.keep_speech_model = keep;
                self.dictate(dictation::Request::Keep(keep));
                Ok(())
            }
            Command::UseRecipe(recipe) => {
                self.dictate(dictation::Request::UseRecipe(recipe));
                Ok(())
            }
            Command::WriteAgain { heard, writing } => {
                self.dictate(dictation::Request::WriteAgain { heard, writing });
                Ok(())
            }
            Command::RecordDictationInMeeting(on) => {
                self.config.record_dictation_in_meeting = on;
                self.record_dictation_in_meeting
                    .store(on, Ordering::Relaxed);
                Ok(())
            }
        }
    }

    /// Starts dictation, or command mode's instruction when `words` is
    /// [`Use::Instruction`]. While a meeting records, taps its mic stream
    /// (unless paused, when the mic is free) and reuses its speech model (#64).
    fn start_dictation(&self, words: Use) {
        if !self.missing_models().is_empty() {
            self.emit(Event::Dictation(DictationEvent::Failed(
                DictationError::ModelsMissing,
            )));
            return;
        }
        let (input, transcriber) = if let Some(session) = &self.recording {
            let input = if session.clock.paused_at().is_some() {
                AudioInput::Capture(self.config.capture.clone())
            } else {
                let (tap_tx, tap_rx) = mpsc::sync_channel(capture::QUEUE);
                if session
                    .mic_control
                    .send(MicControl::StartDictation { sink: tap_tx })
                    .is_err()
                {
                    self.emit(Event::Dictation(DictationEvent::Failed(
                        DictationError::NoMic("the meeting microphone stopped".into()),
                    )));
                    return;
                }
                let control = session.mic_control.clone();
                AudioInput::Tap {
                    buffers: tap_rx,
                    stop: Box::new(move || {
                        let _ = control.send(MicControl::StopDictation);
                    }),
                }
            };
            (input, Some(session.transcriber_tx.clone()))
        } else {
            (AudioInput::Capture(self.config.capture.clone()), None)
        };
        self.dictate(dictation::Request::Start {
            mic: Mic::open(input),
            speech: self.config.speech,
            compute: self.config.compute,
            transcriber,
            // An instruction is kept as heard. A dictation is told how.
            recipe: (words == Use::Instruction).then(|| Recipe::exact(self.config.speech)),
            words,
        });
    }

    /// Rewrites on a thread of its own, which ends in one
    /// [`Event::Rewrite`]. A rewrite already running is abandoned.
    fn rewrite(
        &mut self,
        writer: crate::dictation::Writer,
        selection: String,
        instruction: String,
    ) {
        self.cancel_rewrite();
        let stop = Arc::new(AtomicBool::new(false));
        self.rewrite = Some(stop.clone());
        let events = self.events.clone();
        let models = self.config.models.clone();
        let spawned = thread::Builder::new()
            .name("monday-rewrite".into())
            .spawn(move || {
                let started = Instant::now();
                let outcome = match writer {
                    crate::dictation::Writer::Provider { provider, thinking } => {
                        rewrite::rewrite_with_provider(
                            &provider,
                            thinking,
                            &selection,
                            &instruction,
                            &stop,
                        )
                    }
                    crate::dictation::Writer::Device(model) => rewrite::rewrite_on_device(
                        models.as_ref(),
                        model,
                        &selection,
                        &instruction,
                        &stop,
                    ),
                };
                let event = match outcome {
                    Ok(rewritten) => {
                        log::info!(
                            "rewrite: {} answered in {:.1} s",
                            rewritten.author,
                            started.elapsed().as_secs_f64()
                        );
                        RewriteEvent::Done(rewritten)
                    }
                    Err(rewrite::RewriteError::Cancelled) => RewriteEvent::Cancelled,
                    Err(error) => {
                        log::warn!("rewrite failed: {error}");
                        RewriteEvent::Failed(error)
                    }
                };
                let _ = events.send(Event::Rewrite(event));
            });
        if let Err(error) = spawned {
            self.emit(Event::Rewrite(RewriteEvent::Failed(
                rewrite::RewriteError::Provider(format!("could not start a thread: {error}")),
            )));
        }
    }

    fn cancel_rewrite(&mut self) {
        if let Some(stop) = self.rewrite.take() {
            stop.store(true, Ordering::Relaxed);
        }
    }

    fn dictate(&self, request: dictation::Request) {
        match &self.dictation {
            Some(dictation) => dictation.send(request),
            None => match request {
                dictation::Request::Start { .. } => {
                    self.emit(Event::Dictation(DictationEvent::Failed(
                        DictationError::Transcription("dictation could not start".into()),
                    )));
                }
                dictation::Request::WriteAgain { .. } => {
                    self.emit(Event::WriteAgain(WriteAgainEvent::Failed(
                        "dictation could not start".into(),
                    )));
                }
                _ => {}
            },
        }
    }

    fn ask_notes(&self, request: NotesRequest) {
        if let Some(notes) = &self.notes
            && notes.send(request).is_err()
        {
            log::error!("the notes thread has stopped");
        }
    }

    fn ask_calendar(&self, request: CalendarRequest) {
        if let Some(calendar) = &self.calendar
            && calendar.send(request).is_err()
        {
            log::error!("the calendar thread has stopped");
        }
    }

    fn start(&mut self, title: Option<&str>, event: Option<&str>) -> Result<(), EngineError> {
        if let Some(session) = &self.recording {
            return Err(EngineError::AlreadyRecording {
                meeting: session.meeting,
            });
        }
        if !self.missing_models().is_empty() {
            return Err(EngineError::ModelsMissing);
        }
        // End any standalone dictation and release its model. New dictations
        // will share the recording's transcriber.
        self.dictate(dictation::Request::Cancel);
        self.dictate(dictation::Request::Unload);
        let meeting = self.store.create_meeting(SystemTime::now())?;
        if let Some(title) = title.map(str::trim).filter(|t| !t.is_empty())
            && let Err(error) = self.store.rename_meeting(meeting, Some(title))
        {
            log::warn!("could not set initial title for meeting {meeting}: {error}");
        }
        if let Some(event) = event
            && let Err(error) = self.store.set_calendar_event_if_unset(meeting, event)
        {
            log::warn!("could not link meeting {meeting} to its calendar event: {error}");
        }
        match self.start_session(meeting) {
            Ok(session) => {
                self.recording = Some(session);
                self.emit(Event::RecordingStarted { meeting });
                self.ask_obsidian(ObsidianRequest::Started(meeting));
                Ok(())
            }
            Err(error) => {
                // Nothing was recorded; leave no empty meeting behind.
                if let Err(cleanup) = self.store.delete_meeting(meeting) {
                    log::warn!("could not remove the failed meeting: {cleanup}");
                }
                Err(error)
            }
        }
    }

    fn start_session(&self, meeting: MeetingId) -> Result<Session, EngineError> {
        let audio = self.config.data_dir.meeting_audio(meeting);
        std::fs::create_dir_all(&audio).map_err(|error| {
            EngineError::Audio(format!("creating {}: {error}", audio.display()))
        })?;
        let (mic, mic_buffers) = mpsc::sync_channel(capture::QUEUE);
        let (system, system_buffers) = mpsc::sync_channel(capture::QUEUE);
        let (notices, notice_inbox) = mpsc::channel();
        let sinks = Sinks {
            mic,
            system,
            notices,
        };
        let origin = Instant::now();
        let clock = Arc::new(MeetingClock::new(origin));
        let source = self.config.capture.clone();
        let capture = source
            .start(origin, Duration::ZERO, sinks.clone())
            .map_err(|error| EngineError::Capture(error.to_string()))?;

        let (chunks, chunk_inbox) = mpsc::channel::<TranscribeJob>();
        let (mic_control, mic_control_rx) = mpsc::channel::<MicControl>();
        let mut mic_control_rx = Some(mic_control_rx);
        let stop_at = Arc::new(OnceLock::new());
        let mut workers = Vec::with_capacity(2);
        for (source, buffers) in [(Source::Mic, mic_buffers), (Source::System, system_buffers)] {
            let format = capture.format(source);
            let channels = NonZeroU16::new(format.channels.get().min(2)).unwrap_or(NonZeroU16::MIN);
            let path = store::track_path(&self.config.data_dir, meeting, source);
            let writer = OpusWriter::create(&path, channels.get()).map_err(|error| {
                EngineError::Audio(format!("creating {}: {error}", path.display()))
            })?;
            self.store.add_track(&Track {
                meeting,
                source,
                audio_path: path,
                sample_rate_hz: pipeline::TRACK_RATE,
                channels,
            })?;
            let worker = TrackWorker {
                source,
                buffers,
                writer,
                channels,
                models: self.config.models.clone(),
                chunks: chunks.clone(),
                events: self.events.clone(),
                clock: clock.clone(),
                stop_at: stop_at.clone(),
                control: (source == Source::Mic)
                    .then(|| mic_control_rx.take())
                    .flatten(),
                record_dictation: self.record_dictation_in_meeting.clone(),
            };
            workers.push(spawn(&format!("track-{}", source.name()), move || {
                worker.run()
            })?);
        }
        let transcriber_tx = chunks;

        let (speech, compute) = (self.config.speech, self.config.compute);
        let transcriber = {
            let (models, events) = (self.config.models.clone(), self.events.clone());
            let clock = clock.clone();
            let store = Store::open(&self.config.data_dir)?;
            spawn("transcriber", move || {
                pipeline::transcribe(
                    &store,
                    meeting,
                    || models.transcriber(speech, compute),
                    &chunk_inbox,
                    &events,
                    &clock,
                );
            })?
        };
        let notices = {
            let events = self.events.clone();
            spawn("capture-notices", move || {
                for notice in notice_inbox {
                    log::info!("capture: {notice}");
                    let _ = events.send(Event::Notice(notice));
                }
            })?
        };
        Ok(Session {
            meeting,
            source,
            capture: Some(capture),
            sinks,
            stop_at,
            clock,
            threads: SessionThreads {
                workers,
                transcriber,
                notices,
            },
            compute,
            mic_control,
            transcriber_tx,
        })
    }

    fn stop(&mut self) -> Result<(), EngineError> {
        let Some(session) = self.recording.take() else {
            return Err(EngineError::NotRecording);
        };
        let Session {
            meeting,
            capture,
            sinks,
            stop_at,
            clock,
            threads,
            compute,
            mic_control,
            transcriber_tx,
            ..
        } = session;
        let ended_at = SystemTime::now();
        // Stopped while paused: the tracks end at the pause point.
        let _ = stop_at.set(clock.now());
        if let Some(length) = clock.paused_for() {
            self.close_pause(meeting, length);
        }
        // Closes the track channels; the workers drain them and finish.
        drop(capture);
        drop(sinks);
        drop(mic_control);
        drop(transcriber_tx);
        let state = self
            .store
            .set_state(meeting, &MeetingState::Processing { ended_at });
        self.emit(Event::RecordingStopped { meeting });
        // Warm the calendar cache while diarization runs so auto-titling rarely waits.
        self.ask_calendar(CalendarRequest::Warm);
        self.queue(Job {
            meeting,
            ended_at,
            threads: Some(threads),
            compute,
            import: None,
        });
        state.map_err(EngineError::from)
    }

    fn pause(&mut self) -> Result<(), EngineError> {
        let session = self.recording.as_mut().ok_or(EngineError::NotRecording)?;
        if session.clock.paused_at().is_some() {
            return Ok(());
        }
        // Stop capture before the clock, so everything captured lies before
        // the pause point. Dropping the capture releases the devices, and
        // returns once its last buffer is queued.
        session.capture = None;
        let at = session.clock.pause();
        // So each worker settles right after the last buffer from before
        // the pause. A closed channel means the worker died; stop reports it.
        for track in [&session.sinks.mic, &session.sinks.system] {
            let _ = track.send(Feed::Paused(at));
        }
        let meeting = session.meeting;
        log::info!("meeting {meeting} paused at {:.1} s", at.as_secs_f64());
        let stored = self.store.start_pause(meeting, at);
        self.emit(Event::RecordingPaused { meeting, at });
        stored.map_err(EngineError::from)
    }

    fn resume(&mut self) -> Result<(), EngineError> {
        let paused = self
            .recording
            .as_ref()
            .ok_or(EngineError::NotRecording)?
            .clock
            .resume_point();
        let Some((origin, from)) = paused else {
            return Ok(());
        };
        // A dictation started while paused opened its own mic capture;
        // cancel it before the meeting reopens the devices.
        self.dictate(dictation::Request::Cancel);
        let session = self.recording.as_mut().ok_or(EngineError::NotRecording)?;
        // If capture cannot start, the recording stays paused.
        let capture = session
            .source
            .start(origin, from, session.sinks.clone())
            .map_err(|error| EngineError::Capture(error.to_string()))?;
        session.capture = Some(capture);
        let paused_for = session.clock.resume(origin);
        let meeting = session.meeting;
        log::info!(
            "meeting {meeting} resumed after {:.1} s",
            paused_for.as_secs_f64()
        );
        self.close_pause(meeting, paused_for);
        self.emit(Event::RecordingResumed {
            meeting,
            paused_for,
        });
        Ok(())
    }

    fn mark_moment(&mut self) -> Result<(), EngineError> {
        let session = self.recording.as_ref().ok_or(EngineError::NotRecording)?;
        let at = session.clock.now();
        let meeting = session.meeting;
        let moment = self.store.add_moment(meeting, at)?;
        log::info!(
            "meeting {meeting} marked moment {} at {:.1} s",
            moment.id,
            at.as_secs_f64()
        );
        self.emit(Event::MomentMarked { meeting, moment });
        Ok(())
    }

    /// Moves the recording, if any, to the configured devices. Capture
    /// restarts on the same meeting clock, so no pause is recorded; the
    /// tracks get silence while the new devices open. A missing device is
    /// retried as at the start of a recording (D15). If capture cannot
    /// start at all, the recording pauses, as when a resume fails.
    fn switch_devices(&mut self) -> Result<(), EngineError> {
        let Some(session) = self.recording.as_mut() else {
            return Ok(());
        };
        session.source = self.config.capture.clone();
        // While paused there is no capture; resuming opens the new devices.
        let Some(origin) = session.clock.origin() else {
            return Ok(());
        };
        // One capture at a time, so the old one releases the devices and
        // queues its last buffer before the new one starts.
        session.capture = None;
        let from = session.clock.now();
        match session.source.start(origin, from, session.sinks.clone()) {
            Ok(capture) => {
                session.capture = Some(capture);
                log::info!("meeting {} moved to new devices", session.meeting);
                Ok(())
            }
            Err(error) => {
                // Pausing marks the point and settles the tracks; resuming
                // tries the devices again.
                self.pause()?;
                Err(EngineError::Capture(error.to_string()))
            }
        }
    }

    /// Records how long the open pause lasted. A failure only loses the
    /// length; the recording goes on.
    fn close_pause(&self, meeting: MeetingId, length: Duration) {
        if let Err(error) = self.store.end_pause(meeting, length) {
            log::warn!("could not record the end of the pause: {error}");
        }
    }

    fn queue(&self, job: Job) {
        self.queue_work(Work::Process(job));
    }

    fn queue_work(&self, work: Work) {
        if let Some(jobs) = &self.jobs
            && jobs.send(work).is_err()
        {
            log::error!("the processor has stopped");
        }
    }

    /// Queues a meeting found `Processing` at startup.
    fn requeue(&self, meeting: MeetingId) {
        match self.store.meeting(meeting) {
            Ok(Some(found)) => {
                if let MeetingState::Processing { ended_at } = found.state {
                    log::info!("resuming processing of meeting {meeting}");
                    self.queue(Job {
                        meeting,
                        ended_at,
                        threads: None,
                        compute: self.config.compute,
                        import: None,
                    });
                }
            }
            Ok(None) => {}
            Err(error) => log::error!("could not resume meeting {meeting}: {error}"),
        }
    }

    fn process(&self, meeting: MeetingId) -> Result<(), EngineError> {
        let found = self
            .store
            .meeting(meeting)?
            .ok_or_else(|| EngineError::NotAllowed(format!("meeting {meeting} does not exist")))?;
        let ended_at = match &found.state {
            MeetingState::Failed { ended_at, .. } => *ended_at,
            MeetingState::Interrupted => {
                found.started_at + self.recorded_length(meeting)? + self.paused_for(meeting)?
            }
            _ => {
                return Err(EngineError::NotAllowed(format!(
                    "meeting {meeting} is not interrupted or failed"
                )));
            }
        };
        self.store
            .set_state(meeting, &MeetingState::Processing { ended_at })?;
        // It may wait behind another meeting before any progress is sent.
        self.emit(Event::MeetingChanged { meeting });
        self.queue(Job {
            meeting,
            ended_at,
            threads: None,
            compute: self.config.compute,
            import: None,
        });
        Ok(())
    }

    /// Queues doing part of a ready meeting again. The meeting stays ready,
    /// so nothing changes until the result is stored.
    fn redo(&self, meeting: MeetingId, redo: Redo, part: Option<Span>) -> Result<(), EngineError> {
        let found = self
            .store
            .meeting(meeting)?
            .ok_or_else(|| EngineError::NotAllowed(format!("meeting {meeting} does not exist")))?;
        if !matches!(found.state, MeetingState::Ready { .. }) {
            return Err(EngineError::NotAllowed(format!(
                "meeting {meeting} is not ready, so it cannot be processed again"
            )));
        }
        if !self.missing_models().is_empty() {
            return Err(EngineError::ModelsMissing);
        }
        // It may wait behind another meeting before any progress is sent.
        self.emit(Event::Redoing {
            meeting,
            redo,
            progress: 0.0,
        });
        self.queue_work(Work::Redo {
            meeting,
            redo,
            part,
            speech: self.config.speech,
            compute: self.config.compute,
        });
        Ok(())
    }

    /// How long an interrupted meeting ran: its longest track, or its last
    /// segment if the audio is shorter.
    fn recorded_length(&self, meeting: MeetingId) -> Result<Duration, EngineError> {
        let tracks = self.store.tracks(meeting)?;
        let audio = opus_file::longest(tracks.iter().map(|track| &track.audio_path));
        let speech = self
            .store
            .transcript(meeting)?
            .iter()
            .map(|segment| segment.span.end())
            .max()
            .unwrap_or_default();
        Ok(audio.max(speech))
    }

    /// How long the meeting's pauses lasted, as far as is known. A pause
    /// the app stopped during has no length.
    fn paused_for(&self, meeting: MeetingId) -> Result<Duration, EngineError> {
        Ok(self
            .store
            .pauses(meeting)?
            .iter()
            .filter_map(|pause| pause.length)
            .sum())
    }

    fn delete(&self, meeting: MeetingId) -> Result<(), EngineError> {
        if let Some(found) = self.store.meeting(meeting)?
            && matches!(
                found.state,
                MeetingState::Recording | MeetingState::Processing { .. }
            )
        {
            return Err(EngineError::NotAllowed(
                "a meeting cannot be deleted while it is recording or processing".into(),
            ));
        }
        self.store.delete_meeting(meeting)?;
        self.emit(Event::MeetingDeleted { meeting });
        Ok(())
    }

    fn import(&mut self, file: PathBuf) -> Result<(), EngineError> {
        if self
            .import
            .as_ref()
            .is_some_and(|run| run.control.is_busy())
        {
            return Err(EngineError::NotAllowed(
                "another file is being imported; wait for it or cancel it".into(),
            ));
        }
        if let Some(done) = self.import.take() {
            // It has ended, or is sending its last events.
            let _ = done.thread.join();
        }
        if !self.missing_models().is_empty() {
            return Err(EngineError::ModelsMissing);
        }
        let control = import::Control::new();
        let (config, events, jobs) = (self.config.clone(), self.events.clone(), self.jobs.clone());
        let thread_control = control.clone();
        let thread = spawn("import", move || {
            import::run(&config, &file, &events, &thread_control, |imported| {
                let job = Job {
                    meeting: imported.meeting,
                    ended_at: imported.ended_at,
                    threads: None,
                    compute: config.compute,
                    import: Some(thread_control.clone()),
                };
                jobs.is_some_and(|jobs| jobs.send(Work::Process(job)).is_ok())
            });
        })?;
        self.import = Some(ImportRun { control, thread });
        Ok(())
    }

    fn download_models(&mut self, pack: Pack) -> Result<(), EngineError> {
        if let Some(running) = self.download.as_ref().filter(|d| d.is_running()) {
            return if running.pack == pack {
                Ok(())
            } else {
                Err(EngineError::NotAllowed(format!(
                    "{} is downloading; wait for it or cancel it first",
                    running.pack
                )))
            };
        }
        if let Some(done) = self.download.take() {
            let _ = done.thread.join();
        }
        let missing = self.config.models.missing(pack);
        if missing.is_empty() {
            self.emit(Event::ModelsReady(pack));
            return Ok(());
        }
        let dir = self.config.data_dir.models();
        let cancel = Arc::new(AtomicBool::new(false));
        let done = Arc::new(AtomicBool::new(false));
        let (events, stop, finished) = (self.events.clone(), cancel.clone(), done.clone());
        let thread = spawn("model-download", move || {
            let mut last: Option<Instant> = None;
            let result = models::download(&dir, &missing, &stop, &mut |progress| {
                let due = last.is_none_or(|at| at.elapsed() >= PROGRESS_EVERY);
                if due || progress.done == progress.total {
                    last = Some(Instant::now());
                    let _ = events.send(Event::ModelDownload { pack, progress });
                }
            });
            finished.store(true, Ordering::Release);
            let _ = events.send(match result {
                Ok(()) => Event::ModelsReady(pack),
                Err(models::DownloadError::Cancelled) => Event::DownloadCancelled(pack),
                Err(error) => Event::Error(EngineError::Download {
                    pack,
                    why: error.to_string(),
                }),
            });
        })?;
        self.download = Some(Download {
            pack,
            cancel,
            done,
            thread,
        });
        Ok(())
    }

    /// Has dictation let go of a model's file, which Windows will not delete
    /// while it is open. False if dictation still needs it.
    fn release(&self, pack: Pack) -> bool {
        let Some(dictation) = &self.dictation else {
            return true;
        };
        let (released, answer) = mpsc::channel();
        dictation.send(dictation::Request::Release { pack, released });
        match answer.recv_timeout(RELEASE_TIMEOUT) {
            Ok(free) => free,
            // Still loading a model, which takes a few seconds.
            Err(mpsc::RecvTimeoutError::Timeout) => false,
            Err(mpsc::RecvTimeoutError::Disconnected) => true,
        }
    }

    fn delete_models(&self, pack: Pack) -> Result<(), EngineError> {
        if pack == Pack::Speech(self.config.speech) {
            return Err(EngineError::NotAllowed(format!(
                "{pack} is in use; pick another model before deleting it"
            )));
        }
        if self
            .download
            .as_ref()
            .is_some_and(|d| d.pack == pack && d.is_running())
        {
            return Err(EngineError::NotAllowed(format!(
                "{pack} is downloading; cancel it before deleting it"
            )));
        }
        if !self.release(pack) {
            return Err(EngineError::NotAllowed(format!(
                "dictation is using {pack}; try again when it has finished"
            )));
        }
        pack.delete(&self.config.data_dir.models())
            .map_err(|error| {
                EngineError::NotAllowed(format!("could not delete {pack}: {error}"))
            })?;
        log::info!("deleted {pack}");
        self.emit(Event::ModelsDeleted(pack));
        Ok(())
    }
}

fn spawn<T: Send + 'static>(
    name: &str,
    body: impl FnOnce() -> T + Send + 'static,
) -> Result<JoinHandle<T>, EngineError> {
    thread::Builder::new()
        .name(name.into())
        .spawn(body)
        .map_err(|error| EngineError::Audio(format!("starting thread {name}: {error}")))
}

/// The threads the processor tells when a meeting is ready or redone.
struct Later {
    notes: Sender<NotesRequest>,
    calendar: Sender<CalendarRequest>,
    obsidian: Sender<ObsidianRequest>,
}

fn run_processor(
    config: &Config,
    queue: &Receiver<Work>,
    events: &SyncSender<Event>,
    cancel: &AtomicBool,
    later: &Later,
) {
    let store = match Store::open(&config.data_dir) {
        Ok(store) => store,
        Err(error) => {
            log::error!("the processor cannot open the store: {error}");
            let error = format!("could not open the store: {error}");
            for work in queue {
                match work {
                    Work::Process(job) => {
                        if let Some(threads) = job.threads {
                            threads.join();
                        }
                        if let Some(control) = job.import {
                            control.end(
                                events,
                                [Event::ImportFailed {
                                    error: error.clone(),
                                }],
                            );
                        }
                    }
                    Work::Redo { meeting, redo, .. } => {
                        let _ = events.send(Event::RedoFailed {
                            meeting,
                            redo,
                            error: error.clone(),
                        });
                    }
                }
            }
            return;
        }
    };
    for work in queue {
        match work {
            Work::Process(job) => {
                process_job(config, &store, job, events, cancel, later);
            }
            Work::Redo {
                meeting,
                redo,
                part,
                speech,
                compute,
            } => {
                // Shutting down: nothing has changed, so nothing is lost.
                if cancel.load(Ordering::Relaxed) {
                    continue;
                }
                let mut last = Instant::now();
                let result = redo::redo(
                    &store,
                    config.models.as_ref(),
                    speech,
                    compute,
                    meeting,
                    redo,
                    part,
                    cancel,
                    &mut |progress| {
                        if last.elapsed() >= PROGRESS_EVERY {
                            last = Instant::now();
                            let _ = events.send(Event::Redoing {
                                meeting,
                                redo,
                                progress,
                            });
                        }
                    },
                );
                match result {
                    Ok(()) => {
                        log::info!("did {redo:?} again for meeting {meeting}");
                        let _ = events.send(Event::Redone { meeting, redo });
                        let _ = later.obsidian.send(ObsidianRequest::Changed(meeting));
                    }
                    Err(ProcessError::Cancelled) => {}
                    Err(ProcessError::Failed(error)) => {
                        log::error!("doing {redo:?} again for meeting {meeting} failed: {error}");
                        let _ = events.send(Event::RedoFailed {
                            meeting,
                            redo,
                            error,
                        });
                    }
                }
            }
        }
    }
}

fn process_job(
    config: &Config,
    store: &Store,
    job: Job,
    events: &SyncSender<Event>,
    cancel: &AtomicBool,
    later: &Later,
) {
    if let Some(threads) = job.threads {
        threads.join();
    }
    // An import's own flag also stops it on a cancel; the engine sets
    // it at shutdown too.
    let stop = job.import.as_ref().map_or(cancel, |c| c.stop_flag());
    let outcome = if cancel.load(Ordering::Relaxed) {
        None
    } else {
        pipeline::diarize_meeting(
            store,
            config.models.as_ref(),
            job.meeting,
            job.ended_at,
            job.compute,
            events,
            stop,
        )
    };
    let ready = matches!(outcome, Some(Event::MeetingReady { .. }));
    if ready && job.import.is_none() && !cancel.load(Ordering::Relaxed) {
        auto_title_from_calendar(store, job.meeting, job.ended_at, &later.calendar);
        link_to_calendar(store, job.meeting, job.ended_at, &later.calendar);
    }
    match &job.import {
        Some(control) => import::finished(store, Some(job.meeting), outcome, control, events),
        None => {
            if let Some(outcome) = outcome {
                let _ = events.send(outcome);
            }
        }
    }
    if ready {
        let _ = later.obsidian.send(ObsidianRequest::Changed(job.meeting));
        let _ = later.notes.send(NotesRequest::Ready(job.meeting));
    }
}

/// The notes thread: writes notes one meeting at a time, with the setup
/// chosen last and the template's prompt as it is now.
fn run_notes(
    config: &Config,
    queue: &Receiver<NotesRequest>,
    events: &SyncSender<Event>,
    cancel: &AtomicBool,
    obsidian: &Sender<ObsidianRequest>,
) {
    let mut setup = config.notes.clone();
    let store = Store::open(&config.data_dir).map_err(|error| error.to_string());
    for request in queue {
        let (meeting, template, chosen_provider) = match request {
            NotesRequest::Use(chosen) => {
                setup = chosen;
                continue;
            }
            NotesRequest::Ready(meeting) => {
                let local = setup
                    .provider
                    .as_ref()
                    .is_some_and(Provider::stays_on_device);
                if !(setup.automatic && local) {
                    continue;
                }
                (meeting, setup.template, setup.provider.clone())
            }
            NotesRequest::Write(meeting, template, provider) => {
                (meeting, template, Some(provider))
            }
        };
        if cancel.load(Ordering::Relaxed) {
            continue;
        }
        let _ = events.send(Event::WritingNotes { meeting });
        let result = match (&chosen_provider, &store) {
            (None, _) => Err(NotesError::Provider(
                "choose who writes notes in the settings first".into(),
            )),
            (_, Err(error)) => Err(NotesError::Provider(format!(
                "could not open the store: {error}"
            ))),
            (Some(provider), Ok(store)) => {
                notes::load_prompt(&config.data_dir, template).and_then(|prompt| {
                    notes::write(store, meeting, provider, Some(template), &prompt, cancel)
                })
            }
        };
        if result.is_ok() {
            let _ = obsidian.send(ObsidianRequest::Changed(meeting));
        }
        let _ = events.send(match result {
            Ok(()) => Event::NotesReady { meeting },
            Err(NotesError::Cancelled) => continue,
            Err(error) => {
                log::warn!("notes for meeting {meeting}: {error}");
                Event::NotesFailed {
                    meeting,
                    error: error.to_string(),
                }
            }
        });
    }
}

/// How long the processor waits for a calendar match before announcing `Ready`.
const CALENDAR_MATCH_WAIT: Duration = Duration::from_secs(12);

fn auto_title_from_calendar(
    store: &Store,
    meeting_id: MeetingId,
    ended_at: SystemTime,
    calendar: &Sender<CalendarRequest>,
) {
    let Ok(Some(meeting)) = store.meeting(meeting_id) else {
        return;
    };
    if meeting.title.is_some() {
        return;
    }
    let (reply_tx, reply_rx) = mpsc::sync_channel(1);
    if calendar
        .send(CalendarRequest::Match {
            start: meeting.started_at,
            end: ended_at,
            reply: reply_tx,
        })
        .is_err()
    {
        return;
    }
    match reply_rx.recv_timeout(CALENDAR_MATCH_WAIT) {
        Ok(Ok(Some(title))) => match store.rename_meeting_if_untitled(meeting_id, &title) {
            Ok(true) => log::info!("titled meeting {meeting_id} from calendar"),
            Ok(false) => {}
            Err(error) => {
                log::warn!("could not save calendar title for meeting {meeting_id}: {error}");
            }
        },
        Ok(Ok(None) | Err(CalendarError::Cancelled))
        | Err(mpsc::RecvTimeoutError::Disconnected) => {}
        Ok(Err(error)) => {
            log::warn!("calendar match failed: {error}");
        }
        Err(mpsc::RecvTimeoutError::Timeout) => {
            log::warn!("calendar match timed out; leaving meeting {meeting_id} untitled");
        }
    }
}

/// The calendar thread, for other threads that look events up.
pub(crate) struct CalendarLookup(Sender<CalendarRequest>);

impl CalendarLookup {
    /// One event occurrence, or `None` when none fits, the calendar is off,
    /// or it does not answer in time.
    pub(crate) fn find(&self, find: Find) -> Option<CalendarEvent> {
        find_event(&self.0, find)
    }
}

fn find_event(calendar: &Sender<CalendarRequest>, find: Find) -> Option<CalendarEvent> {
    let (reply, rx) = mpsc::sync_channel(1);
    calendar.send(CalendarRequest::Find { find, reply }).ok()?;
    match rx.recv_timeout(CALENDAR_MATCH_WAIT) {
        Ok(Ok(event)) => event,
        Ok(Err(CalendarError::Cancelled | CalendarError::NotConfigured)) | Err(_) => None,
        Ok(Err(error)) => {
            log::warn!("calendar lookup failed: {error}");
            None
        }
    }
}

/// Links a finished meeting to the one event it covered, unless it is
/// linked already (started from the calendar, or matched at its start).
/// Only an occurrence that alone covers half the meeting counts, so a
/// recording never joins the wrong event's note.
fn link_to_calendar(
    store: &Store,
    meeting: MeetingId,
    ended_at: SystemTime,
    calendar: &Sender<CalendarRequest>,
) {
    let Ok(Some(row)) = store.meeting(meeting) else {
        return;
    };
    if !matches!(store.calendar_event(meeting), Ok(None)) {
        return;
    }
    if let Some(event) = find_event(calendar, Find::Over(row.started_at, ended_at))
        && let Err(error) = store.set_calendar_event_if_unset(meeting, &event.id)
    {
        log::warn!("could not link meeting {meeting} to its calendar event: {error}");
    }
}

fn emit_calendar_update(cache: &mut CalendarCache, events: &SyncSender<Event>) {
    match cache.take_update() {
        Some(CalendarUpdate::Refreshed(count)) => {
            let _ = events.send(Event::CalendarRefreshed { events: count });
        }
        Some(CalendarUpdate::Failed(error)) => {
            log::warn!("calendar refresh failed: {error}");
            let _ = events.send(Event::CalendarFailed { error });
        }
        None => {}
    }
}

/// The calendar thread: owns the configured source and in-memory `.ics` cache.
fn run_calendar(
    initial: CalendarSource,
    queue: &Receiver<CalendarRequest>,
    events: &SyncSender<Event>,
    cancel: &AtomicBool,
) {
    let mut cache = CalendarCache::new(initial);
    for request in queue {
        match request {
            CalendarRequest::Use(source) => cache.set_source(source),
            CalendarRequest::Warm => {
                if !cancel.load(Ordering::Relaxed) {
                    let _ = cache.warm(cancel);
                    emit_calendar_update(&mut cache, events);
                }
            }
            CalendarRequest::Refresh { reply } => {
                let result = if cancel.load(Ordering::Relaxed) {
                    Err(CalendarError::Cancelled)
                } else {
                    cache.refresh(cancel)
                };
                emit_calendar_update(&mut cache, events);
                let _ = reply.send(result);
            }
            CalendarRequest::Match { start, end, reply } => {
                let result = if cancel.load(Ordering::Relaxed) {
                    Err(CalendarError::Cancelled)
                } else {
                    cache.match_meeting(start, end, cancel)
                };
                emit_calendar_update(&mut cache, events);
                let _ = reply.send(result);
            }
            CalendarRequest::Find { find, reply } => {
                let result = if cancel.load(Ordering::Relaxed) {
                    Err(CalendarError::Cancelled)
                } else {
                    cache.find_event(&find, cancel)
                };
                emit_calendar_update(&mut cache, events);
                let _ = reply.send(result);
            }
            CalendarRequest::List {
                start,
                end,
                cancelled,
                reply,
            } => {
                if cancelled.load(Ordering::Relaxed) {
                    continue;
                }
                let result = if cancel.load(Ordering::Relaxed) {
                    Err(CalendarError::Cancelled)
                } else {
                    cache.list_events(start, end, cancel)
                };
                emit_calendar_update(&mut cache, events);
                let _ = reply.send(result);
            }
        }
    }
}
