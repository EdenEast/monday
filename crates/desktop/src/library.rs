//! The meetings as the window shows them: the list, the selected meeting
//! with its transcript and speakers, and search results. Read straight from
//! the store (ARCHITECTURE "Core API"); plain Rust, so it is unit-tested.

use monday_core::data_dir::DataDir;
use monday_core::meeting::{Meeting, MeetingId, Pause, Segment, Speaker, Track, Voice};
use monday_core::store::{SearchHit, Store, StoreError};

/// Search results shown at most.
const HITS: usize = 50;

/// The selected meeting, fully loaded.
#[derive(Debug, Clone, PartialEq)]
pub struct Detail {
    pub meeting: Meeting,
    pub segments: Vec<Segment>,
    pub speakers: Vec<Speaker>,
    pub tracks: Vec<Track>,
    pub pauses: Vec<Pause>,
}

/// One row of a transcript as shown: a line, or a mark where the recording
/// paused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Row<'a> {
    Line(&'a Segment),
    Pause(Pause),
}

/// Lines and pauses in meeting-clock order. Both come sorted. A pause goes
/// before the lines that start at or after it: a line never spans a pause,
/// because a paused track ends its open line.
pub fn rows<'a>(segments: &'a [Segment], pauses: &[Pause]) -> Vec<Row<'a>> {
    let mut rows = Vec::with_capacity(segments.len() + pauses.len());
    let mut pauses = pauses.iter().peekable();
    for segment in segments {
        while let Some(pause) = pauses.next_if(|p| p.at <= segment.span.start) {
            rows.push(Row::Pause(*pause));
        }
        rows.push(Row::Line(segment));
    }
    rows.extend(pauses.map(|p| Row::Pause(*p)));
    rows
}

impl Detail {
    /// "Me", the speaker's name, or "Speaker N".
    pub fn voice_name(&self, voice: Voice) -> String {
        match voice {
            Voice::Me => "Me".into(),
            Voice::Remote(None) => "Remote".into(),
            Voice::Remote(Some(id)) => self
                .speakers
                .iter()
                .find(|s| s.id == id)
                .map_or_else(|| "Remote".into(), speaker_name),
        }
    }
}

pub fn speaker_name(speaker: &Speaker) -> String {
    speaker
        .name
        .clone()
        .unwrap_or_else(|| format!("Speaker {}", speaker.ordinal))
}

pub fn meeting_title(meeting: &Meeting) -> String {
    meeting
        .title
        .clone()
        .unwrap_or_else(|| format!("Meeting {}", meeting.id))
}

pub struct Library {
    store: Store,
    pub meetings: Vec<Meeting>,
    pub selected: Option<Detail>,
    pub query: String,
    pub hits: Vec<SearchHit>,
}

impl std::fmt::Debug for Library {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Library")
            .field("meetings", &self.meetings.len())
            .field("selected", &self.selected.as_ref().map(|d| d.meeting.id))
            .field("query", &self.query)
            .finish_non_exhaustive()
    }
}

impl Library {
    pub fn open(data_dir: &DataDir) -> Result<Self, StoreError> {
        let mut library = Self {
            store: Store::open(data_dir)?,
            meetings: Vec::new(),
            selected: None,
            query: String::new(),
            hits: Vec::new(),
        };
        library.reload()?;
        Ok(library)
    }

    /// Re-reads everything shown. A selected meeting that was deleted is
    /// deselected.
    pub fn reload(&mut self) -> Result<(), StoreError> {
        self.meetings = self.store.meetings()?;
        let selected = self.selected.as_ref().map(|d| d.meeting.id);
        self.select(selected)?;
        if !self.query.is_empty() {
            self.hits = self.store.search(&self.query, HITS)?;
        }
        Ok(())
    }

    pub fn select(&mut self, meeting: Option<MeetingId>) -> Result<(), StoreError> {
        self.selected = match meeting {
            None => None,
            Some(id) => match self.store.meeting(id)? {
                None => None,
                Some(meeting) => Some(Detail {
                    segments: self.store.transcript(id)?,
                    speakers: self.store.speakers(id)?,
                    tracks: self.store.tracks(id)?,
                    pauses: self.store.pauses(id)?,
                    meeting,
                }),
            },
        };
        Ok(())
    }

    pub fn selected_id(&self) -> Option<MeetingId> {
        self.selected.as_ref().map(|d| d.meeting.id)
    }

    pub fn search(&mut self, query: &str) -> Result<(), StoreError> {
        query.trim().clone_into(&mut self.query);
        self.hits = if self.query.is_empty() {
            Vec::new()
        } else {
            self.store.search(&self.query, HITS)?
        };
        Ok(())
    }

    /// The title of a meeting in the list, for search results.
    pub fn title_of(&self, meeting: MeetingId) -> String {
        self.meetings
            .iter()
            .find(|m| m.id == meeting)
            .map_or_else(|| format!("Meeting {meeting}"), meeting_title)
    }
}

#[cfg(test)]
mod tests {
    use std::num::NonZeroU32;
    use std::time::{Duration, UNIX_EPOCH};

    use monday_core::meeting::{SegmentId, Source, Span};
    use monday_core::store::{Processed, Relabel};

    use super::*;

    fn span(a: u64) -> Span {
        Span::between(Duration::from_secs(a), Duration::from_secs(a + 1))
    }

    #[test]
    fn pauses_sit_between_the_lines_around_them() {
        let line = |id: u64, start: u64| Segment {
            id: SegmentId::new(id),
            meeting: MeetingId::new(1),
            span: span(start),
            text: String::new(),
            voice: Voice::Me,
        };
        let pause = |at: u64| Pause {
            at: Duration::from_secs(at),
            length: None,
        };
        let segments = [line(1, 0), line(2, 5), line(3, 9)];
        let order: Vec<_> = rows(&segments, &[pause(0), pause(5), pause(12)])
            .into_iter()
            .map(|row| match row {
                Row::Line(s) => format!("line {}", s.id),
                Row::Pause(p) => format!("pause {}", p.at.as_secs()),
            })
            .collect();
        // A pause at the very start, one right before the line that starts
        // where it ended, and one after everything said.
        assert_eq!(
            order,
            [
                "pause 0", "line 1", "pause 5", "line 2", "line 3", "pause 12"
            ]
        );
        assert_eq!(rows(&segments, &[]).len(), 3);
    }

    #[test]
    fn selection_search_and_reload_follow_the_store() {
        let dir = tempfile::tempdir().unwrap();
        let data = DataDir::new(dir.path());
        let mut library = Library::open(&data).unwrap();
        assert!(library.meetings.is_empty());

        // Another connection writes, as the engine does.
        let writer = Store::open(&data).unwrap();
        let id = writer.create_meeting(UNIX_EPOCH).unwrap();
        writer
            .insert_segment(id, Source::Mic, span(0), "Hello there.", &[])
            .unwrap();
        writer.start_pause(id, Duration::from_secs(1)).unwrap();
        writer.end_pause(id, Duration::from_secs(30)).unwrap();
        let remote = writer
            .insert_segment(id, Source::System, span(2), "Budget is fine.", &[])
            .unwrap();
        writer
            .finish_processing(
                id,
                &Processed {
                    relabels: vec![Relabel::Whole {
                        segment: remote.id,
                        speaker: NonZeroU32::new(1),
                    }],
                    duplicates: vec![],
                },
                UNIX_EPOCH,
            )
            .unwrap();

        library.reload().unwrap();
        assert_eq!(library.meetings.len(), 1);
        library.select(Some(id)).unwrap();
        let detail = library.selected.as_ref().unwrap();
        let names: Vec<_> = detail
            .segments
            .iter()
            .map(|s| detail.voice_name(s.voice))
            .collect();
        assert_eq!(names, ["Me", "Speaker 1"]);
        assert_eq!(
            detail.pauses,
            [Pause {
                at: Duration::from_secs(1),
                length: Some(Duration::from_secs(30)),
            }]
        );

        writer
            .rename_speaker(detail.speakers[0].id, Some("Ada"))
            .unwrap();
        library.search("budg").unwrap();
        assert_eq!(library.hits.len(), 1);
        library.reload().unwrap();
        let detail = library.selected.as_ref().unwrap();
        assert_eq!(detail.voice_name(detail.segments[1].voice), "Ada");

        writer.delete_meeting(id).unwrap();
        library.reload().unwrap();
        assert_eq!(library.selected, None);
        assert!(library.hits.is_empty(), "search re-runs on reload");
    }
}
