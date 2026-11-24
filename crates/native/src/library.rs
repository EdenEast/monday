//! The meetings as the window shows them: the list, the selected meeting
//! with its transcript and speakers, and search results. Read straight from
//! the store (ARCHITECTURE "Core API"); plain Rust, so it is unit-tested.

use std::path::{Path, PathBuf};

use monday_core::data_dir::DataDir;
use monday_core::meeting::{Meeting, MeetingId, Pause, Segment, Speaker, Track, Voice};
use monday_core::notes::Notes;
use monday_core::store::{SearchHit, Store, StoreError};
use monday_core::transcript::{self, Format, Loaded, Transcript, meeting_title};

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
    pub notes: Option<Notes>,
}

impl Detail {
    /// "Me", the speaker's name, or "Speaker N".
    pub fn voice_name(&self, voice: Voice) -> String {
        transcript::voice_name(&self.speakers, voice)
    }

    /// The meeting as copied or saved.
    pub fn transcript(&self) -> Transcript<'_> {
        Transcript {
            meeting: &self.meeting,
            segments: &self.segments,
            speakers: &self.speakers,
            pauses: &self.pauses,
            notes: self.notes.as_ref(),
        }
    }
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
                    notes: self.store.notes(id)?,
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

    /// Saves a meeting as Markdown into `folder`, as after each meeting
    /// becomes ready. Returns the file's path.
    pub fn save_markdown(
        &self,
        meeting: MeetingId,
        folder: &Path,
    ) -> Result<PathBuf, Box<dyn std::error::Error>> {
        let loaded = Loaded::load(&self.store, meeting)?;
        Ok(loaded.transcript().save_into(folder, Format::Markdown)?)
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

    use monday_core::meeting::{Source, Span};
    use monday_core::store::{Processed, Relabel};

    use super::*;

    fn span(a: u64) -> Span {
        Span::between(Duration::from_secs(a), Duration::from_secs(a + 1))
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
