//! The data model from ARCHITECTURE "Data model".
//!
//! All times inside a meeting are offsets from the meeting start, on one
//! shared clock (see "Timeline"). Wall-clock times use [`SystemTime`].

use std::fmt;
use std::num::{NonZeroU16, NonZeroU32};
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
id_type!(
    /// Identifies one item of a meeting's notes.
    NoteId
);
id_type!(
    /// Identifies one marked moment within a meeting (#108).
    MomentId
);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Meeting {
    pub id: MeetingId,
    /// `None` until the user names the meeting.
    pub title: Option<String>,
    pub started_at: SystemTime,
    pub state: MeetingState,
    /// Its tags, such as a project or client, sorted without case.
    pub tags: Vec<String>,
}

/// Where a meeting is in its lifecycle (ARCHITECTURE "Meeting lifecycle").
///
/// The end time lives in the states that have one, so a recording meeting
/// cannot carry an end time.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MeetingState {
    Recording,
    /// The app stopped while recording, for example in a crash. The end time
    /// is not known until the meeting is finalised from its audio.
    Interrupted,
    /// Recording ended. Queued transcription finishes, then diarization runs.
    Processing {
        ended_at: SystemTime,
    },
    Ready {
        ended_at: SystemTime,
    },
    /// Processing failed. Retrying moves it back to `Processing`.
    Failed {
        ended_at: SystemTime,
        /// Why, for the user.
        error: String,
    },
}

impl MeetingState {
    pub fn ended_at(&self) -> Option<SystemTime> {
        match self {
            Self::Recording | Self::Interrupted => None,
            Self::Processing { ended_at }
            | Self::Ready { ended_at }
            | Self::Failed { ended_at, .. } => Some(*ended_at),
        }
    }

    /// Whether processing may be (re)started: finalising an interrupted
    /// meeting, or retrying a failed one.
    pub fn can_process(&self) -> bool {
        matches!(self, Self::Interrupted | Self::Failed { .. })
    }
}

/// Which capture stream audio came from (ARCHITECTURE D2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Source {
    /// The local microphone. Its speaker is always "Me".
    Mic,
    /// System output (loopback). Holds the remote speakers.
    System,
}

impl Source {
    pub const ALL: [Source; 2] = [Source::Mic, Source::System];

    /// Lower-case name, used in file names and the database.
    pub fn name(self) -> &'static str {
        match self {
            Source::Mic => "mic",
            Source::System => "system",
        }
    }
}

/// One recorded audio file of a meeting.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Track {
    pub meeting: MeetingId,
    pub source: Source,
    /// Absolute path of the Ogg Opus file.
    pub audio_path: PathBuf,
    pub sample_rate_hz: NonZeroU32,
    pub channels: NonZeroU16,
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
    /// The span from `start` to `end`, or an empty span at `start` if `end`
    /// is earlier.
    pub fn between(start: Duration, end: Duration) -> Self {
        Self {
            start,
            len: end.saturating_sub(start),
        }
    }

    pub fn end(self) -> Duration {
        self.start + self.len
    }

    /// How long the two spans overlap; zero if they do not.
    pub fn overlap(self, other: Span) -> Duration {
        self.end()
            .min(other.end())
            .saturating_sub(self.start.max(other.start))
    }
}

/// One recognised word, with punctuation attached.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Word {
    pub text: String,
    /// On the meeting clock, not relative to the chunk.
    pub span: Span,
}

/// One transcript line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Segment {
    pub id: SegmentId,
    pub meeting: MeetingId,
    pub span: Span,
    pub text: String,
    pub voice: Voice,
    /// Spoken while dictating during a recording (#64). Always `false` for
    /// remote speakers. Skipped by notes and exports.
    pub dictation: bool,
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

/// A span the user paused the recording for. Nothing was captured during
/// it, so it takes no time on the meeting clock: the audio and transcript
/// carry straight on from `at`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Pause {
    /// Where on the meeting clock the recording paused.
    pub at: Duration,
    /// How long it stayed paused, in wall-clock time. `None` while it is
    /// still paused, or if the app stopped during the pause (D14).
    pub length: Option<Duration>,
}

/// A moment the user marked during a recording (#108), on the meeting clock.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Moment {
    pub id: MomentId,
    /// Where on the meeting clock the moment was marked.
    pub at: Duration,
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

/// `YYYY-MM-DD HH:MM ±HH:MM` in the system time zone, for on-screen dates.
pub fn format_local(time: SystemTime) -> String {
    let date = time
        .duration_since(SystemTime::UNIX_EPOCH)
        .ok()
        .and_then(|elapsed| {
            chrono::DateTime::from_timestamp_secs(elapsed.as_secs().try_into().ok()?)
        });
    match date {
        Some(utc) => utc
            .with_timezone(&chrono::Local)
            .format("%Y-%m-%d %H:%M %:z")
            .to_string(),
        None => format_utc(time),
    }
}

/// `YYYY-MM-DD HH:MM UTC`, for exports and note prompts.
pub fn format_utc(time: SystemTime) -> String {
    let secs = time
        .duration_since(SystemTime::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    // Civil date from days since 1970 (Howard Hinnant's algorithm).
    let days = i64::try_from(secs / 86_400).unwrap_or(0);
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    let minutes = secs % 86_400 / 60;
    format!(
        "{year:04}-{month:02}-{day:02} {:02}:{:02} UTC",
        minutes / 60,
        minutes % 60
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn utc_dates() {
        let at = |secs| SystemTime::UNIX_EPOCH + Duration::from_secs(secs);
        assert_eq!(format_utc(at(0)), "1970-01-01 00:00 UTC");
        // 2024-02-29 13:37, a leap day.
        assert_eq!(format_utc(at(1_709_213_820)), "2024-02-29 13:37 UTC");
    }
}
