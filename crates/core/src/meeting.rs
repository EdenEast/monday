//! The data model from ARCHITECTURE "Data model".
//!
//! All times inside a meeting are offsets from the meeting start, on one
//! shared clock (see "Timeline"). Wall-clock times use [`SystemTime`].

use std::fmt;
use std::num::NonZeroU32;
use std::path::PathBuf;
use std::time::{Duration, SystemTime};

macro_rules! id_type {
    ($(#[$doc:meta])* $name:ident) => {
        $(#[$doc])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
        pub struct $name(u64);

        impl $name {
            pub const fn new(raw: u64) -> Self {
                Self(raw)
            }

            pub const fn get(self) -> u64 {
                self.0
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                self.0.fmt(f)
            }
        }
    };
}

id_type!(
    /// Identifies one meeting.
    MeetingId
);
id_type!(
    /// Identifies one transcript segment.
    SegmentId
);
id_type!(
    /// Identifies one remote speaker within a meeting.
    SpeakerId
);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Meeting {
    pub id: MeetingId,
    /// `None` until the user names the meeting.
    pub title: Option<String>,
    pub started_at: SystemTime,
    pub state: MeetingState,
}

/// Where a meeting is in its lifecycle (ARCHITECTURE "Meeting lifecycle").
///
/// The end time lives in the states that have one, so a recording meeting
/// cannot carry an end time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MeetingState {
    Recording,
    /// The app stopped while recording, for example in a crash. The end time
    /// is not known until the meeting is finalised from its audio.
    Interrupted,
    /// Recording ended; diarization is running.
    Processing {
        ended_at: SystemTime,
    },
    Ready {
        ended_at: SystemTime,
    },
    /// Processing failed. Retrying moves it back to `Processing`.
    Failed {
        ended_at: SystemTime,
    },
}

/// Which capture stream audio came from (ARCHITECTURE D2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Source {
    /// The local microphone. Its speaker is always "Me".
    Mic,
    /// System output (loopback). Holds the remote speakers.
    System,
}

/// One recorded audio file of a meeting.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Track {
    pub meeting: MeetingId,
    pub source: Source,
    pub audio_path: PathBuf,
    pub sample_rate_hz: NonZeroU32,
}

/// A time range within a meeting, as a start plus a length so it cannot end
/// before it starts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Span {
    /// Offset from the meeting start.
    pub start: Duration,
    pub len: Duration,
}

impl Span {
    pub fn end(self) -> Duration {
        self.start + self.len
    }
}

/// One transcript line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Segment {
    pub id: SegmentId,
    pub meeting: MeetingId,
    pub span: Span,
    pub text: String,
    pub voice: Voice,
}

/// Who spoke a segment. Mic segments are "Me" and never get a speaker id.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Voice {
    Me,
    /// A system-track segment. `None` until diarization assigns a speaker.
    Remote(Option<SpeakerId>),
}

impl Voice {
    pub fn source(self) -> Source {
        match self {
            Voice::Me => Source::Mic,
            Voice::Remote(_) => Source::System,
        }
    }
}

/// A remote speaker found by diarization. Speakers are per meeting (D7).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Speaker {
    pub id: SpeakerId,
    pub meeting: MeetingId,
    /// 1-based, as in "Speaker 1".
    pub ordinal: NonZeroU32,
    /// `None` until the user names the speaker.
    pub name: Option<String>,
}
