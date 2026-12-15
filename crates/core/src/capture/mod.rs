//! Audio capture (D2, D15): the mic and the system output as two tracks on
//! one clock.
//!
//! [`cpal`] is the real implementation: the mic as an input device, and the
//! system output opened as an input, which turns on WASAPI loopback.
//! [`mic_test`] checks the mic from settings. [`replay`] plays WAV files
//! instead, so the whole pipeline can run headless.

pub mod app;
pub mod cpal;
pub mod mic_test;
pub mod replay;

use std::fmt;
use std::num::{NonZeroU16, NonZeroU32};
use std::sync::mpsc::{Sender, SyncSender};
use std::time::{Duration, Instant};

use crate::BoxError;
use crate::meeting::Source;

/// Buffers queued per track before the audio callback starts dropping
/// them. One WASAPI buffer is about 10 ms, so this is about 5 s (S2).
pub const QUEUE: usize = 512;

/// A block of device-rate samples from one track.
#[derive(Debug, Clone, PartialEq)]
pub struct Buffer {
    pub source: Source,
    /// When the first sample was captured, as an offset on the meeting clock.
    pub at: Duration,
    pub sample_rate_hz: NonZeroU32,
    pub channels: NonZeroU16,
    /// Interleaved samples.
    pub samples: Vec<f32>,
}

/// A device format.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Format {
    pub sample_rate_hz: NonZeroU32,
    pub channels: NonZeroU16,
}

/// What a track channel carries.
#[derive(Debug, Clone, PartialEq)]
pub enum Feed {
    Audio(Buffer),
    /// The recording paused at this point on the meeting clock. The engine
    /// sends it once capture has stopped, so it follows every buffer
    /// captured before the pause.
    Paused(Duration),
}

/// Something about capture the user may want to know. Capture keeps going.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Notice {
    /// The track moved to another device, for example a new default output.
    Switched { source: Source, device: String },
    /// No device for the track; capture retries every second. The track
    /// gets silence meanwhile.
    NoDevice { source: Source, reason: String },
    /// The pipeline fell behind and buffers were dropped. Should not happen.
    Dropped { source: Source, buffers: u64 },
    /// Per-app capture could not start or the app exited; capture fell back
    /// to all system audio (#17).
    AppFallback { app: String, reason: String },
}

impl fmt::Display for Notice {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // On Android the mic feeds the system track (see `cpal`).
        let track = |source: &Source| match source {
            Source::Mic => "microphone",
            Source::System if cfg!(target_os = "android") => "microphone",
            Source::System => "system audio",
        };
        match self {
            Self::Switched { source, device } => write!(f, "{} now on {device}", track(source)),
            Self::NoDevice { source, reason } => {
                write!(f, "no {} device ({reason}); retrying", track(source))
            }
            Self::Dropped { source, buffers } => {
                write!(f, "{}: {buffers} audio buffers dropped", track(source))
            }
            Self::AppFallback { app, reason } => {
                write!(f, "recording all system audio instead of {app} ({reason})")
            }
        }
    }
}

/// Where a capture sends its output. Cloned to restart capture into the
/// same tracks after a pause.
#[derive(Clone)]
pub struct Sinks {
    pub mic: SyncSender<Feed>,
    pub system: SyncSender<Feed>,
    pub notices: Sender<Notice>,
}

impl Sinks {
    pub fn track(&self, source: Source) -> &SyncSender<Feed> {
        match source {
            Source::Mic => &self.mic,
            Source::System => &self.system,
        }
    }
}

/// A running capture. Dropping it stops capture and releases the devices;
/// the track channels close once every sender is gone.
pub trait Capture: Send {
    /// The format each track started with. Buffers carry their own format,
    /// which can change when the device does.
    fn format(&self, source: Source) -> Format;
}

/// Starts captures.
pub trait CaptureSource: Send + Sync {
    /// Starts capturing. Buffers are stamped on the meeting clock whose zero
    /// is `origin`. `from` is where on that clock this capture begins: zero
    /// for a new recording, or the pause point when one resumes (see
    /// [`crate::clock`]). Nothing from before `from` is sent.
    fn start(
        &self,
        origin: Instant,
        from: Duration,
        sinks: Sinks,
    ) -> Result<Box<dyn Capture>, BoxError>;

    /// Starts capturing the microphone alone, for dictation, on a
    /// clock whose zero is `origin`. Only the mic track is read; a source
    /// that cannot leave the other out may send it audio too.
    fn start_mic(&self, origin: Instant, sinks: Sinks) -> Result<Box<dyn Capture>, BoxError> {
        self.start(origin, Duration::ZERO, sinks)
    }
}
