//! People and what each said, as the People area shows them.

use monday_core::meeting::{Speaker, Voice};
use monday_core::store::{self, PersonMeeting};
use monday_core::transcript;
use serde::Serialize;
#[cfg(test)]
use ts_rs::TS;

use super::{MeetingItem, ms, unix_ms};

/// Everyone named when labelling speakers.
#[derive(Debug, Clone, Serialize)]
#[cfg_attr(test, derive(TS))]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, ts(export, export_to = "../../src/bindings.ts"))]
pub struct People {
    /// Sorted by name, ignoring capitals.
    pub everyone: Vec<PersonItem>,
    /// Labels that may be one person, the kept one in most meetings first.
    pub similar: Vec<SimilarName>,
    /// Speakers with lines and no name yet.
    pub unnamed: u32,
    /// The meetings they are in, newest first.
    #[cfg_attr(test, ts(type = "number[]"))]
    pub unnamed_meetings: Vec<u64>,
}

#[derive(Debug, Clone, Serialize)]
#[cfg_attr(test, derive(TS))]
#[cfg_attr(test, ts(export, export_to = "../../src/bindings.ts"))]
pub struct PersonItem {
    /// As typed in the newest meeting.
    pub name: String,
    pub meetings: u32,
    /// When the newest of them started, since 1970, UTC.
    #[cfg_attr(test, ts(type = "number"))]
    pub last: u64,
    /// Every speaker with this label, to rename them together.
    pub speakers: Vec<Labelled>,
}

/// A speaker and its label as typed, so a rename can be undone exactly.
#[derive(Debug, Clone, Serialize)]
#[cfg_attr(test, derive(TS))]
#[cfg_attr(test, ts(export, export_to = "../../src/bindings.ts"))]
pub struct Labelled {
    #[cfg_attr(test, ts(type = "number"))]
    pub id: u64,
    pub name: String,
}

/// Rename `from` to `into` to make them one person.
#[derive(Debug, Clone, Serialize)]
#[cfg_attr(test, derive(TS))]
#[cfg_attr(test, ts(export, export_to = "../../src/bindings.ts"))]
pub struct SimilarName {
    pub from: String,
    pub into: String,
}

/// A meeting where the person was labelled, with what they said.
#[derive(Debug, Clone, Serialize)]
#[cfg_attr(test, derive(TS))]
#[cfg_attr(test, ts(export, export_to = "../../src/bindings.ts"))]
pub struct PersonMeetingView {
    pub meeting: MeetingItem,
    /// How long their lines last together.
    #[cfg_attr(test, ts(type = "number"))]
    pub talk: u64,
    pub lines: Vec<PersonLine>,
    /// Actions in the notes that name them.
    pub actions: Vec<PersonAction>,
}

#[derive(Debug, Clone, Serialize)]
#[cfg_attr(test, derive(TS))]
#[cfg_attr(test, ts(export, export_to = "../../src/bindings.ts"))]
pub struct PersonLine {
    #[cfg_attr(test, ts(type = "number"))]
    pub id: u64,
    #[cfg_attr(test, ts(type = "number"))]
    pub at: u64,
    pub text: String,
    /// The line just before, when someone else said it.
    pub before: Option<BeforeLine>,
}

#[derive(Debug, Clone, Serialize)]
#[cfg_attr(test, derive(TS))]
#[cfg_attr(test, ts(export, export_to = "../../src/bindings.ts"))]
pub struct BeforeLine {
    /// "You", a speaker's name, "Speaker N", or "Others" before speakers
    /// are told apart.
    pub name: String,
    #[cfg_attr(test, ts(type = "number"))]
    pub at: u64,
    pub text: String,
}

#[derive(Debug, Clone, Serialize)]
#[cfg_attr(test, derive(TS))]
#[cfg_attr(test, ts(export, export_to = "../../src/bindings.ts"))]
pub struct PersonAction {
    pub text: String,
    /// Where its earliest source line starts, if it is still there.
    #[cfg_attr(test, ts(type = "number | null"))]
    pub at: Option<u64>,
}

impl People {
    pub fn new(people: store::People) -> Self {
        Self {
            everyone: people
                .everyone
                .into_iter()
                .map(|person| PersonItem {
                    name: person.name,
                    meetings: u32::try_from(person.meetings).unwrap_or(u32::MAX),
                    last: unix_ms(person.last),
                    speakers: person
                        .speakers
                        .into_iter()
                        .map(|(id, name)| Labelled { id: id.get(), name })
                        .collect(),
                })
                .collect(),
            similar: people
                .similar
                .into_iter()
                .map(|similar| SimilarName {
                    from: similar.from,
                    into: similar.into,
                })
                .collect(),
            unnamed: u32::try_from(people.unnamed).unwrap_or(u32::MAX),
            unnamed_meetings: people.unnamed_meetings.iter().map(|id| id.get()).collect(),
        }
    }
}

impl PersonMeetingView {
    pub fn new(found: &PersonMeeting) -> Self {
        Self {
            meeting: MeetingItem::new(&found.meeting),
            talk: ms(found.lines.iter().map(|line| line.segment.span.len).sum()),
            lines: found
                .lines
                .iter()
                .map(|line| PersonLine {
                    id: line.segment.id.get(),
                    at: ms(line.segment.span.start),
                    text: line.segment.text.clone(),
                    before: line.before.as_ref().map(|before| BeforeLine {
                        name: who(&found.speakers, before.voice),
                        at: ms(before.span.start),
                        text: before.text.clone(),
                    }),
                })
                .collect(),
            actions: found
                .actions
                .iter()
                .map(|action| PersonAction {
                    text: action.text.clone(),
                    at: action.at.map(ms),
                })
                .collect(),
        }
    }
}

/// The name a line is shown under on this page.
fn who(speakers: &[Speaker], voice: Voice) -> String {
    match voice {
        Voice::Me => "You".into(),
        Voice::Remote(Some(id)) => speakers
            .iter()
            .find(|speaker| speaker.id == id)
            .map_or_else(|| "Others".into(), transcript::speaker_name),
        Voice::Remote(None) => "Others".into(),
    }
}
