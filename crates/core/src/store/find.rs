//! Search: which meetings a [`Query`] finds, and where its words are in
//! their transcripts, notes and the person's own notes.

use std::time::Duration;

use rusqlite::params_from_iter;
use rusqlite::types::Value;

use super::{Result, Store, collect, ms_to_duration, to_unix_ms};
use crate::meeting::{MeetingId, NoteId, SegmentId};
use crate::search::Query;

/// A meeting a search found, with its matches.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    pub meeting: MeetingId,
    /// Transcript lines in time order, then notes in their order, then the
    /// person's own notes.
    pub hits: Vec<SearchHit>,
}

/// Where a search's words are.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchHit {
    pub place: Place,
    /// The text around the match, with each match wrapped in `[` and `]`.
    pub snippet: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    Line {
        segment: SegmentId,
        start: Duration,
    },
    Note(NoteId),
    /// What the person typed about the meeting.
    MyNotes,
}

/// SQL conditions on meetings `m`, with their values in order.
#[derive(Default)]
struct Filter {
    sql: String,
    values: Vec<Value>,
}

impl Filter {
    fn and(&mut self, sql: &str, values: impl IntoIterator<Item = Value>) {
        self.sql.push_str(" AND ");
        self.sql.push_str(sql);
        self.values.extend(values);
    }

    /// The query's dates and tags.
    fn meetings(query: &Query) -> Self {
        let mut filter = Self {
            sql: "1".into(),
            values: Vec::new(),
        };
        if let Some(from) = query.from {
            filter.and("m.started_at_ms >= ?", [to_unix_ms(from).into()]);
        }
        if let Some(until) = query.until {
            filter.and("m.started_at_ms < ?", [to_unix_ms(until).into()]);
        }
        for tag in &query.tags {
            filter.and(
                "EXISTS (SELECT 1 FROM meeting_tags t WHERE t.meeting_id = m.id AND t.tag = ?)",
                [tag.trim().to_owned().into()],
            );
        }
        filter
    }

    /// Keeps segments `alias` said by `speaker`: "me" and "you" are the
    /// microphone; anyone else is a remote speaker found by part of their
    /// name or by "Speaker N". `lower` folds ASCII only.
    fn said_by(&mut self, alias: &str, speaker: &str) {
        if speaker.eq_ignore_ascii_case("me") || speaker.eq_ignore_ascii_case("you") {
            self.and(&format!("{alias}.source = 'mic'"), []);
        } else {
            self.and(
                &format!(
                    "{alias}.source <> 'mic' AND coalesce((
                         SELECT instr(lower(coalesce(name, 'Speaker ' || ordinal)), lower(?)) > 0
                         FROM speakers WHERE id = {alias}.speaker_id), 0)"
                ),
                [speaker.to_owned().into()],
            );
        }
    }
}

impl Store {
    /// The meetings `query` finds, best first, with their matches.
    ///
    /// Without words to find, every meeting its filters keep matches,
    /// newest first. With them, a meeting matches if its title holds every
    /// term, or a line, a note or the person's own notes do. Meetings found
    /// by title come first, newest first, then the rest by their best match.
    /// Reads at most `limit` of each kind.
    pub fn find(&self, query: &Query, limit: usize) -> Result<Vec<Found>> {
        let mut meetings = Filter::meetings(query);
        let mut lines = Filter::meetings(query);
        if let Some(speaker) = &query.speaker {
            let mut said = Filter::default();
            said.said_by("s", speaker);
            meetings.and(
                &format!(
                    "EXISTS (SELECT 1 FROM segments s WHERE s.meeting_id = m.id{})",
                    said.sql
                ),
                said.values,
            );
            lines.said_by("s", speaker);
        }

        let mut stmt = self.conn.prepare(&format!(
            "SELECT m.id, m.title FROM meetings m WHERE {}
             ORDER BY m.started_at_ms DESC, m.id DESC",
            meetings.sql
        ))?;
        let rows = stmt.query_map(params_from_iter(&meetings.values), |row| {
            Ok((
                row.get::<_, MeetingId>(0)?,
                row.get::<_, Option<String>>(1)?,
            ))
        })?;
        let candidates = collect(rows)?;
        let Some(fts) = query.fts() else {
            return Ok(candidates
                .into_iter()
                .map(|(meeting, _)| Found {
                    meeting,
                    hits: Vec::new(),
                })
                .collect());
        };

        let ranked = self.ranked_hits(query, &fts, &lines, limit)?;

        let mut found: Vec<Found> = candidates
            .iter()
            .filter(|(_, title)| title.as_deref().is_some_and(|t| query.matches_title(t)))
            .map(|&(meeting, _)| Found {
                meeting,
                hits: Vec::new(),
            })
            .collect();
        for (_, meeting, hit) in ranked {
            match found.iter_mut().find(|f| f.meeting == meeting) {
                Some(entry) => entry.hits.push(hit),
                None => found.push(Found {
                    meeting,
                    hits: vec![hit],
                }),
            }
        }
        for entry in &mut found {
            entry.hits.sort_by_key(|hit| match hit.place {
                Place::Line { start, segment } => (0, start, segment.get()),
                Place::Note(note) => (1, Duration::ZERO, note.get()),
                Place::MyNotes => (2, Duration::ZERO, 0),
            });
        }
        Ok(found)
    }

    /// Lines that `lines` keeps, notes and the person's own notes, best
    /// first, with their BM25 rank (lowest best) and meeting. At most
    /// `limit` of each.
    fn ranked_hits(
        &self,
        query: &Query,
        fts: &str,
        lines: &Filter,
        limit: usize,
    ) -> Result<Vec<(f64, MeetingId, SearchHit)>> {
        let limit = i64::try_from(limit).unwrap_or(i64::MAX);
        // Ranks from every table are BM25 scores, lowest best.
        let mut ranked = Vec::new();
        let values = |filter: &Filter| {
            let mut values = vec![Value::from(fts.to_owned())];
            values.extend(filter.values.iter().cloned());
            values.push(limit.into());
            values
        };
        let mut stmt = self.conn.prepare(&format!(
            "SELECT rank, s.meeting_id, s.id, s.start_ms,
                    snippet(segments_fts, 0, '[', ']', '…', 12)
             FROM segments_fts
             JOIN segments s ON s.id = segments_fts.rowid
             JOIN meetings m ON m.id = s.meeting_id
             WHERE segments_fts MATCH ? AND {}
             ORDER BY rank LIMIT ?",
            lines.sql
        ))?;
        let rows = stmt.query_map(params_from_iter(values(lines)), |row| {
            Ok((
                row.get(0)?,
                row.get(1)?,
                SearchHit {
                    place: Place::Line {
                        segment: row.get(2)?,
                        start: ms_to_duration(row.get(3)?),
                    },
                    snippet: row.get(4)?,
                },
            ))
        })?;
        ranked.extend(collect(rows)?);
        // Neither kind of note has a speaker, so a speaker filter leaves
        // both out.
        if query.speaker.is_none() {
            let notes = Filter::meetings(query);
            let mut stmt = self.conn.prepare(&format!(
                "SELECT rank, n.meeting_id, n.id,
                        snippet(note_items_fts, 0, '[', ']', '…', 12)
                 FROM note_items_fts
                 JOIN note_items n ON n.id = note_items_fts.rowid
                 JOIN meetings m ON m.id = n.meeting_id
                 WHERE note_items_fts MATCH ? AND {}
                 ORDER BY rank LIMIT ?",
                notes.sql
            ))?;
            let rows = stmt.query_map(params_from_iter(values(&notes)), |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    SearchHit {
                        place: Place::Note(row.get(2)?),
                        snippet: row.get(3)?,
                    },
                ))
            })?;
            ranked.extend(collect(rows)?);
            let mut stmt = self.conn.prepare(&format!(
                "SELECT rank, m.id, snippet(my_notes_fts, 0, '[', ']', '…', 12)
                 FROM my_notes_fts
                 JOIN meetings m ON m.id = my_notes_fts.rowid
                 WHERE my_notes_fts MATCH ? AND {}
                 ORDER BY rank LIMIT ?",
                notes.sql
            ))?;
            let rows = stmt.query_map(params_from_iter(values(&notes)), |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    SearchHit {
                        place: Place::MyNotes,
                        snippet: row.get(2)?,
                    },
                ))
            })?;
            ranked.extend(collect(rows)?);
        }
        ranked.sort_by(|a: &(f64, MeetingId, SearchHit), b| a.0.total_cmp(&b.0));
        Ok(ranked)
    }
}
