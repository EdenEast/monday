//! People: every meeting where a speaker was labelled with a name, and what
//! they said there. Labels match on text only ([`crate::people`]).

use std::collections::HashSet;
use std::time::{Duration, SystemTime};

use rusqlite::params;

use super::{Result, Store, collect, from_unix_ms, meeting_row, speaker_meeting};
use crate::meeting::{Meeting, MeetingId, Segment, Speaker, SpeakerId, Voice};
use crate::notes::NoteKind;
use crate::people::{self, Similar};

/// Everyone named in the library.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct People {
    /// Sorted by name, ignoring capitals.
    pub everyone: Vec<Person>,
    /// Labels that may be one person; see [`people::similar`].
    pub similar: Vec<Similar>,
    /// Speakers with lines but no name yet.
    pub unnamed: usize,
    /// The meetings they are in, newest first.
    pub unnamed_meetings: Vec<MeetingId>,
}

/// One label, however it was capitalised or spaced.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Person {
    /// As typed in the newest meeting.
    pub name: String,
    pub meetings: usize,
    pub last: SystemTime,
    /// Every speaker with this label, with the label as typed there.
    pub speakers: Vec<(SpeakerId, String)>,
}

/// A meeting where someone was labelled, with what they said.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PersonMeeting {
    pub meeting: Meeting,
    /// Every speaker in the meeting, to name the line before theirs.
    pub speakers: Vec<Speaker>,
    /// Their lines, in time order.
    pub lines: Vec<PersonLine>,
    /// Actions in the meeting's notes that name them.
    pub actions: Vec<Mention>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PersonLine {
    pub segment: Segment,
    /// The line just before, when someone else said it. Dictation is skipped.
    pub before: Option<Segment>,
}

/// An action that names the person, in the note's own words.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mention {
    pub text: String,
    /// The start of its earliest source line still in the transcript.
    pub at: Option<Duration>,
}

impl Store {
    /// Everyone named in the library, with how many meetings each is in.
    pub fn people(&self) -> Result<People> {
        let mut stmt = self.conn.prepare(
            "SELECT s.id, s.name, m.id, m.started_at_ms FROM speakers s
             JOIN meetings m ON m.id = s.meeting_id
             WHERE s.name IS NOT NULL
             ORDER BY m.started_at_ms DESC, m.id DESC, s.ordinal",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok((
                row.get::<_, SpeakerId>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, MeetingId>(2)?,
                from_unix_ms(row.get(3)?),
            ))
        })?;
        let mut people: Vec<(String, Person, HashSet<MeetingId>)> = Vec::new();
        for (speaker, name, meeting, started) in collect(rows)? {
            let key = people::key(&name);
            if key.is_empty() {
                continue;
            }
            let at = if let Some(at) = people.iter().position(|(k, ..)| *k == key) {
                at
            } else {
                let person = Person {
                    name: name.clone(),
                    meetings: 0,
                    last: started,
                    speakers: Vec::new(),
                };
                people.push((key, person, HashSet::new()));
                people.len() - 1
            };
            let (_, person, meetings) = &mut people[at];
            person.speakers.push((speaker, name));
            if meetings.insert(meeting) {
                person.meetings += 1;
            }
        }
        let mut people: Vec<Person> = people.into_iter().map(|(_, person, _)| person).collect();
        people.sort_by_key(|person| people::key(&person.name));
        let labels: Vec<(&str, usize)> = people
            .iter()
            .map(|person| (person.name.as_str(), person.meetings))
            .collect();
        let similar = people::similar(&labels);

        let mut stmt = self.conn.prepare(
            "SELECT s.meeting_id FROM speakers s JOIN meetings m ON m.id = s.meeting_id
             WHERE s.name IS NULL
               AND EXISTS (SELECT 1 FROM segments g WHERE g.speaker_id = s.id)
             ORDER BY m.started_at_ms DESC, m.id DESC",
        )?;
        let unnamed: Vec<MeetingId> = collect(stmt.query_map([], |row| row.get(0))?)?;
        let mut unnamed_meetings = unnamed.clone();
        unnamed_meetings.dedup();
        Ok(People {
            everyone: people,
            similar,
            unnamed: unnamed.len(),
            unnamed_meetings,
        })
    }

    /// Every meeting where a speaker was labelled `name`, ignoring capitals
    /// and extra spaces, newest first, with their lines and the actions
    /// that name them.
    pub fn person(&self, name: &str) -> Result<Vec<PersonMeeting>> {
        let key = people::key(name);
        let mut stmt = self.conn.prepare(
            "SELECT DISTINCT m.id, m.title, m.started_at_ms, m.state, m.ended_at_ms, m.error
             FROM meetings m JOIN speakers s ON s.meeting_id = m.id
             WHERE s.name IS NOT NULL
             ORDER BY m.started_at_ms DESC, m.id DESC",
        )?;
        let candidates = collect(stmt.query_map([], meeting_row)?)?;
        let mut found = Vec::new();
        for mut meeting in candidates {
            let speakers = self.speakers(meeting.id)?;
            let theirs: Vec<SpeakerId> = speakers
                .iter()
                .filter(|s| s.name.as_deref().is_some_and(|n| people::key(n) == key))
                .map(|s| s.id)
                .collect();
            if theirs.is_empty() {
                continue;
            }
            meeting.tags = self.meeting_tags(meeting.id)?;
            let transcript: Vec<Segment> = self
                .transcript(meeting.id)?
                .into_iter()
                .filter(|segment| !segment.dictation)
                .collect();
            let is_theirs = |segment: &Segment| matches!(segment.voice, Voice::Remote(Some(id)) if theirs.contains(&id));
            let lines = transcript
                .iter()
                .enumerate()
                .filter(|(_, segment)| is_theirs(segment))
                .map(|(at, segment)| PersonLine {
                    segment: segment.clone(),
                    before: at
                        .checked_sub(1)
                        .map(|before| &transcript[before])
                        .filter(|before| !is_theirs(before))
                        .cloned(),
                })
                .collect();
            let actions = self.mentions(meeting.id, name, &speakers, &transcript)?;
            found.push(PersonMeeting {
                meeting,
                speakers,
                lines,
                actions,
            });
        }
        Ok(found)
    }

    /// The meeting's actions that name `name` in full, or by first name when
    /// only one named speaker there has it.
    fn mentions(
        &self,
        meeting: MeetingId,
        name: &str,
        speakers: &[Speaker],
        transcript: &[Segment],
    ) -> Result<Vec<Mention>> {
        let Some(notes) = self.notes(meeting)? else {
            return Ok(Vec::new());
        };
        let first = people::first_name(name);
        let named: HashSet<String> = speakers
            .iter()
            .filter_map(|s| s.name.as_deref())
            .map(people::key)
            .collect();
        let first_is_theirs = named
            .iter()
            .filter(|key| people::first_name(key) == first)
            .count()
            == 1;
        Ok(notes
            .of_kind(NoteKind::Action)
            .filter(|note| {
                people::names(&note.text, name)
                    || (first_is_theirs && people::names(&note.text, &first))
            })
            .map(|note| Mention {
                text: note.text.clone(),
                at: transcript
                    .iter()
                    .filter(|segment| note.sources.contains(&segment.id))
                    .map(|segment| segment.span.start)
                    .min(),
            })
            .collect())
    }

    /// Names several speakers at once, as [`Store::rename_speaker`] does
    /// each. Returns their meetings, each once.
    pub fn rename_speakers(&self, names: &[(SpeakerId, Option<String>)]) -> Result<Vec<MeetingId>> {
        let tx = self.conn.unchecked_transaction()?;
        let mut meetings = Vec::new();
        for (speaker, name) in names {
            let name = name
                .as_deref()
                .map(str::trim)
                .filter(|name| !name.is_empty());
            let meeting = speaker_meeting(&tx, *speaker)?;
            tx.execute(
                "UPDATE speakers SET name = ?2 WHERE id = ?1",
                params![speaker, name],
            )?;
            if !meetings.contains(&meeting) {
                meetings.push(meeting);
            }
        }
        tx.commit()?;
        Ok(meetings)
    }
}
