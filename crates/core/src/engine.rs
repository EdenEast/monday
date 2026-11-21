//! The engine: one plain std thread that owns the recording lifecycle (D12).
//!
//! UIs send [`Command`]s through [`Engine::send`] and receive [`Event`]s on the
//! bounded channel returned by [`Engine::start`]. Nothing here is async, so any
//! UI can bridge the event receiver into its own loop.
//!
//! No audio is captured yet. Start and stop drive the meeting lifecycle and
//! emit real lifecycle events. The pipeline stages will plug in behind the
//! traits in [`crate::capture`], [`crate::vad`], [`crate::asr`] and
//! [`crate::diarize`].

use std::fmt;
use std::io;
use std::sync::mpsc::{self, Receiver, SyncSender};
use std::thread::{self, JoinHandle};
use std::time::SystemTime;

use crate::meeting::{Meeting, MeetingId, MeetingState};

/// Queued commands. Commands are rare and handled quickly.
const COMMAND_CAPACITY: usize = 16;
/// Queued events. The engine waits when this is full, so drain the receiver.
const EVENT_CAPACITY: usize = 64;

/// Engine settings.
///
/// Empty for now. The data directory (store, audio) and model choice arrive
/// with the pipeline. It is `non_exhaustive`, so build it with `default()`.
#[derive(Debug, Clone, Default)]
#[non_exhaustive]
pub struct Config {}

/// A request from a UI.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Command {
    StartRecording,
    StopRecording,
}

/// Something that happened in the engine, in the order it happened.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    RecordingStarted {
        meeting: MeetingId,
    },
    RecordingStopped {
        meeting: MeetingId,
    },
    /// Processing finished; the meeting is `Ready`.
    MeetingReady {
        meeting: MeetingId,
    },
    /// A command was rejected. The engine keeps running.
    Error(EngineError),
}

/// Why the engine rejected a command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EngineError {
    /// `StartRecording` while a meeting is already recording.
    AlreadyRecording { meeting: MeetingId },
    /// `StopRecording` while nothing is recording.
    NotRecording,
}

impl fmt::Display for EngineError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::AlreadyRecording { meeting } => {
                write!(f, "meeting {meeting} is already recording")
            }
            Self::NotRecording => f.write_str("no meeting is recording"),
        }
    }
}

impl std::error::Error for EngineError {}

/// [`Engine::send`] failed because the engine thread is gone (it panicked).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EngineStopped;

impl fmt::Display for EngineStopped {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("the engine thread has stopped")
    }
}

impl std::error::Error for EngineStopped {}

/// Handle to the engine thread.
///
/// Call [`Engine::shutdown`] to stop it. Dropping the handle also ends the
/// thread, but does not wait for it.
pub struct Engine {
    commands: SyncSender<Command>,
    thread: JoinHandle<()>,
}

impl Engine {
    /// Starts the engine thread. Returns the handle and the event receiver.
    pub fn start(config: Config) -> io::Result<(Self, Receiver<Event>)> {
        let (commands, inbox) = mpsc::sync_channel(COMMAND_CAPACITY);
        let (events, outbox) = mpsc::sync_channel(EVENT_CAPACITY);
        let thread = thread::Builder::new()
            .name("monday-engine".into())
            .spawn(move || run(&config, &inbox, &events))?;
        Ok((Self { commands, thread }, outbox))
    }

    /// Queues a command. Its outcome arrives as an [`Event`].
    pub fn send(&self, command: Command) -> Result<(), EngineStopped> {
        self.commands.send(command).map_err(|_| EngineStopped)
    }

    /// Stops the engine and waits for its thread.
    ///
    /// Commands already queued are handled first. A meeting still recording
    /// is stopped normally, so its events are emitted before the event
    /// channel closes. Returns `Err` with the panic payload if the thread
    /// panicked.
    pub fn shutdown(self) -> thread::Result<()> {
        let Self { commands, thread } = self;
        drop(commands);
        thread.join()
    }
}

fn run(_config: &Config, inbox: &Receiver<Command>, events: &SyncSender<Event>) {
    let mut lifecycle = Lifecycle::default();
    let mut emit = |event| {
        // The UI may have dropped its receiver while quitting; that is fine.
        let _ = events.send(event);
    };
    // Ends once the handle's sender is dropped, after draining queued commands.
    for command in inbox {
        match command {
            Command::StartRecording => lifecycle.start(&mut emit),
            Command::StopRecording => lifecycle.stop(&mut emit),
        }
    }
    if lifecycle.recording.is_some() {
        lifecycle.stop(&mut emit);
    }
}

/// The engine's state machine. Only one meeting records at a time.
#[derive(Default)]
struct Lifecycle {
    recording: Option<Meeting>,
    /// Ids are counted per engine run until the store assigns them.
    last_id: u64,
}

impl Lifecycle {
    fn start(&mut self, emit: &mut impl FnMut(Event)) {
        if let Some(meeting) = &self.recording {
            emit(Event::Error(EngineError::AlreadyRecording {
                meeting: meeting.id,
            }));
            return;
        }
        self.last_id += 1;
        let meeting = Meeting {
            id: MeetingId::new(self.last_id),
            title: None,
            started_at: SystemTime::now(),
            state: MeetingState::Recording,
        };
        emit(Event::RecordingStarted {
            meeting: meeting.id,
        });
        self.recording = Some(meeting);
    }

    fn stop(&mut self, emit: &mut impl FnMut(Event)) {
        let Some(mut meeting) = self.recording.take() else {
            emit(Event::Error(EngineError::NotRecording));
            return;
        };
        let ended_at = SystemTime::now();
        meeting.state = MeetingState::Processing { ended_at };
        emit(Event::RecordingStopped {
            meeting: meeting.id,
        });

        // Nothing to diarize yet, so processing finishes at once. Until the
        // store exists, the finished meeting is not kept anywhere.
        meeting.state = MeetingState::Ready { ended_at };
        emit(Event::MeetingReady {
            meeting: meeting.id,
        });
    }
}
