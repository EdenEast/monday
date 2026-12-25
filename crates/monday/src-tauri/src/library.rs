//! The meetings as the window shows them, read straight from the store
//! (ARCHITECTURE "Core API").

use std::path::{Path, PathBuf};

use monday_core::data_dir::DataDir;
use monday_core::meeting::{Meeting, MeetingId, Moment, Pause, Segment, Speaker, Track, Voice};
use monday_core::notes::Notes;
use monday_core::store::{Store, StoreError, Transcription};
use monday_core::transcript::{self, Format, Loaded};

/// One meeting, fully loaded.
#[derive(Debug, Clone, PartialEq)]
pub struct Detail {
    pub meeting: Meeting,
    pub segments: Vec<Segment>,
    pub speakers: Vec<Speaker>,
    pub tracks: Vec<Track>,
    pub pauses: Vec<Pause>,
    pub moments: Vec<Moment>,
    pub notes: Option<Notes>,
    /// Which speech model wrote the transcript, and when it was last
    /// transcribed again.
    pub transcription: Transcription,
    /// What the person typed.
    pub my_notes: String,
    /// Lines the word list would now write differently.
    pub stale_lines: usize,
    /// Its Obsidian note, if it has one.
    pub note: Option<monday_core::obsidian::NoteLink>,
}

impl Detail {
    /// "Me", the speaker's name, or "Speaker N".
    pub fn voice_name(&self, voice: Voice) -> String {
        transcript::voice_name(&self.speakers, voice)
    }
}

/// Which meeting the library is showing.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Selection {
    /// Follow the default: the live recording, the last recorded meeting, or the newest.
    #[default]
    Auto,
    /// A specific meeting chosen by the user.
    Meeting(MeetingId),
    /// Explicitly closed; no meeting is selected so the default home view is shown.
    None,
}

pub struct Library {
    store: Store,
    pub meetings: Vec<Meeting>,
    /// Every tag in use, sorted without case, with how many meetings have it.
    pub tags: Vec<(String, usize)>,
    /// Which meeting the user has open, if any.
    pub selection: Selection,
}

impl std::fmt::Debug for Library {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Library")
            .field("meetings", &self.meetings.len())
            .field("selection", &self.selection)
            .finish_non_exhaustive()
    }
}

impl Library {
    pub fn open(data_dir: &DataDir) -> Result<Self, StoreError> {
        let mut library = Self {
            store: Store::open(data_dir)?,
            meetings: Vec::new(),
            tags: Vec::new(),
            selection: Selection::Auto,
        };
        library.reload()?;
        Ok(library)
    }

    /// Re-reads the list. A selected meeting that was deleted returns to auto selection.
    pub fn reload(&mut self) -> Result<(), StoreError> {
        self.meetings = self.store.meetings()?;
        self.tags = self.store.tags()?;
        if let Selection::Meeting(id) = self.selection
            && !self.contains(id)
        {
            self.selection = Selection::Auto;
        }
        Ok(())
    }

    pub fn contains(&self, id: MeetingId) -> bool {
        self.meetings.iter().any(|m| m.id == id)
    }

    /// Reads one meeting in full. `None` if it does not exist.
    pub fn load(&self, id: MeetingId) -> Result<Option<Detail>, StoreError> {
        let Some(meeting) = self.store.meeting(id)? else {
            return Ok(None);
        };
        Ok(Some(Detail {
            segments: self.store.transcript(id)?,
            speakers: self.store.speakers(id)?,
            tracks: self.store.tracks(id)?,
            pauses: self.store.pauses(id)?,
            moments: self.store.moments(id)?,
            notes: self.store.notes(id)?,
            transcription: self.store.transcription(id)?,
            my_notes: self.store.my_notes(id)?,
            stale_lines: self.store.stale_lines(id)?,
            note: self.store.note_link(id)?,
            meeting,
        }))
    }

    /// For reads beyond what is shown.
    pub fn store(&self) -> &Store {
        &self.store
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
    fn the_list_the_details_and_the_selection_follow_the_store() {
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
        library.selection = Selection::Meeting(id);
        let detail = library.load(id).unwrap().unwrap();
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
        library.reload().unwrap();
        assert_eq!(library.selection, Selection::Meeting(id));
        let detail = library.load(id).unwrap().unwrap();
        assert_eq!(detail.voice_name(detail.segments[1].voice), "Ada");

        writer.delete_meeting(id).unwrap();
        library.reload().unwrap();
        assert_eq!(library.selection, Selection::Auto);
        assert!(library.load(id).unwrap().is_none());
    }
}
