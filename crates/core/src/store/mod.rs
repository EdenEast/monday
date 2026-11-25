//! The SQLite store (D11): meetings, tracks, segments, words, speakers,
//! pauses and notes, with FTS5 full-text search over segment text.
//!
//! Each actor opens its own [`Store`] (one connection each) on the same file.
//! The database runs in WAL mode, so readers never block the writer, and a
//! busy timeout covers the short moments two writers meet. Every segment is
//! committed as soon as it is transcribed (D14).
//!
//! Schema changes go in [`schema::MIGRATIONS`]. `PRAGMA user_version`
//! records how many have run, and [`Store::open`] runs the rest in one
//! transaction.

use std::fmt;
use std::io;
use std::num::{NonZeroU16, NonZeroU32};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use rusqlite::types::{FromSql, FromSqlError, FromSqlResult, ToSqlOutput, ValueRef};
use rusqlite::{Connection, OptionalExtension, Row, ToSql, TransactionBehavior, params};

use crate::data_dir::DataDir;
use crate::meeting::{
    Meeting, MeetingId, MeetingState, NoteId, Pause, Segment, SegmentId, Source, Span, Speaker,
    SpeakerId, Track, Voice, Word,
};
use crate::notes::{Author, NewNote, Note, NoteKind, Notes, ProviderKind, TemplateId};

mod schema;

use schema::MIGRATIONS;

#[derive(Debug)]
pub enum StoreError {
    Sqlite(rusqlite::Error),
    Io(io::Error),
    /// The meeting, segment or speaker does not exist.
    NotFound(&'static str),
    /// The request breaks a rule, such as merging speakers of two meetings.
    Invalid(String),
}

impl fmt::Display for StoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Sqlite(error) => write!(f, "database error: {error}"),
            Self::Io(error) => write!(f, "file error: {error}"),
            Self::NotFound(what) => write!(f, "{what} not found"),
            Self::Invalid(why) => f.write_str(why),
        }
    }
}

impl std::error::Error for StoreError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Sqlite(error) => Some(error),
            Self::Io(error) => Some(error),
            Self::NotFound(_) | Self::Invalid(_) => None,
        }
    }
}

impl From<rusqlite::Error> for StoreError {
    fn from(error: rusqlite::Error) -> Self {
        Self::Sqlite(error)
    }
}

impl From<io::Error> for StoreError {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

pub type Result<T> = std::result::Result<T, StoreError>;

/// Ids are SQLite row ids: positive `i64`s.
macro_rules! sql_id {
    ($($id:ty),*) => {$(
        impl ToSql for $id {
            fn to_sql(&self) -> rusqlite::Result<ToSqlOutput<'_>> {
                i64::try_from(self.get())
                    .map(ToSqlOutput::from)
                    .map_err(|error| rusqlite::Error::ToSqlConversionFailure(Box::new(error)))
            }
        }

        impl FromSql for $id {
            fn column_result(value: ValueRef<'_>) -> FromSqlResult<Self> {
                let raw = i64::column_result(value)?;
                u64::try_from(raw)
                    .map(Self::new)
                    .map_err(|error| FromSqlError::Other(Box::new(error)))
            }
        }
    )*};
}

sql_id!(MeetingId, SegmentId, SpeakerId, NoteId);

/// A system segment with its words, as diarization needs it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WordedSegment {
    pub id: SegmentId,
    pub span: Span,
    pub text: String,
    pub words: Vec<Word>,
}

/// A transcript line before it is stored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewSegment {
    pub span: Span,
    pub text: String,
    pub words: Vec<Word>,
}

/// A transcribed file, ready to become a meeting (#16).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Import<'a> {
    /// The file name, as a start; the user can rename it.
    pub title: Option<&'a str>,
    pub started_at: SystemTime,
    pub ended_at: SystemTime,
    /// The finished mono Ogg Opus track, inside the data folder. It is
    /// moved into the meeting's audio folder.
    pub audio: &'a Path,
    /// Its transcript, in order.
    pub segments: &'a [NewSegment],
}

/// The speaker for one stored system segment, decided after diarization.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Relabel {
    /// Keep the segment whole, with this speaker ordinal (`None`: unknown).
    Whole {
        segment: SegmentId,
        speaker: Option<NonZeroU32>,
    },
    /// The speaker changes inside the segment. Replace it with these pieces,
    /// split at word boundaries. Each piece holds at least one word.
    Split {
        segment: SegmentId,
        pieces: Vec<(Option<NonZeroU32>, Vec<Word>)>,
    },
}

/// Everything processing changes, applied in one transaction.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Processed {
    pub relabels: Vec<Relabel>,
    /// Mic segments that repeat remote speech (D16).
    pub duplicates: Vec<SegmentId>,
}

/// A full-text search match.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchHit {
    pub meeting: MeetingId,
    pub segment: SegmentId,
    pub start: Duration,
    /// Segment text with the matches wrapped in `[` and `]`.
    pub snippet: String,
}

/// What [`Store::recover`] found left over from a previous run.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Recovery {
    /// Were `Recording`; now `Interrupted` (D14).
    pub interrupted: Vec<MeetingId>,
    /// Still `Processing`: the app quit or crashed mid-processing. They
    /// should be processed again.
    pub unfinished: Vec<MeetingId>,
}

/// One connection to the database.
pub struct Store {
    conn: Connection,
    data_dir: DataDir,
}

/// How long a connection waits for another's lock.
const BUSY_TIMEOUT: Duration = Duration::from_secs(5);

/// Switches the database to WAL mode, which then stays set in the file.
/// The switch needs an exclusive lock, and SQLite returns "database is
/// locked" at once instead of waiting for it, so this retries. On a new
/// database, several connections opening together race for it.
fn use_wal(conn: &Connection) -> Result<()> {
    let deadline = std::time::Instant::now() + BUSY_TIMEOUT;
    loop {
        match conn.pragma_update(None, "journal_mode", "WAL") {
            Err(rusqlite::Error::SqliteFailure(error, _))
                if error.code == rusqlite::ErrorCode::DatabaseBusy
                    && std::time::Instant::now() < deadline =>
            {
                std::thread::sleep(Duration::from_millis(10));
            }
            result => return Ok(result?),
        }
    }
}

impl Store {
    /// Opens (creating if needed) the database in `data_dir` and brings its
    /// schema up to date.
    pub fn open(data_dir: &DataDir) -> Result<Self> {
        std::fs::create_dir_all(data_dir.root())?;
        let conn = Connection::open(data_dir.database())?;
        conn.busy_timeout(BUSY_TIMEOUT)?;
        use_wal(&conn)?;
        // WAL with NORMAL survives an app crash; only power loss can lose
        // the last commits.
        conn.pragma_update(None, "synchronous", "NORMAL")?;
        conn.pragma_update(None, "foreign_keys", true)?;
        let mut store = Self {
            conn,
            data_dir: data_dir.clone(),
        };
        store.migrate()?;
        Ok(store)
    }

    /// Several connections open at startup, one per actor. The migration
    /// takes the write lock first (`BEGIN IMMEDIATE`), so they wait for each
    /// other. A deferred transaction would read, then fail with "database is
    /// locked" without waiting when two of them upgrade to writing at once.
    fn migrate(&mut self) -> Result<()> {
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let version: i64 = tx.query_row("PRAGMA user_version", [], |row| row.get(0))?;
        let version = usize::try_from(version).unwrap_or(usize::MAX);
        if version > MIGRATIONS.len() {
            return Err(StoreError::Invalid(format!(
                "the database is from a newer Monday (schema {version}, this build knows {})",
                MIGRATIONS.len()
            )));
        }
        for sql in &MIGRATIONS[version..] {
            tx.execute_batch(sql)?;
        }
        tx.pragma_update(
            None,
            "user_version",
            i64::try_from(MIGRATIONS.len()).unwrap_or(i64::MAX),
        )?;
        tx.commit()?;
        Ok(())
    }

    // ---- lifecycle -------------------------------------------------------

    pub fn create_meeting(&self, started_at: SystemTime) -> Result<MeetingId> {
        self.conn.execute(
            "INSERT INTO meetings (started_at_ms, state) VALUES (?1, 'recording')",
            params![to_unix_ms(started_at)],
        )?;
        Ok(MeetingId::new(id_from_rowid(self.conn.last_insert_rowid())))
    }

    /// Adds an imported file as a `Processing` meeting with one system track,
    /// so diarization separates all of its speakers (#16). The meeting, its
    /// track and its transcript appear together or not at all.
    pub fn add_import(&self, import: &Import<'_>) -> Result<MeetingId> {
        let tx = self.conn.unchecked_transaction()?;
        tx.execute(
            "INSERT INTO meetings (title, started_at_ms, state, ended_at_ms)
             VALUES (?1, ?2, 'processing', ?3)",
            params![
                import.title,
                to_unix_ms(import.started_at),
                to_unix_ms(import.ended_at)
            ],
        )?;
        let meeting = MeetingId::new(id_from_rowid(tx.last_insert_rowid()));
        let track = Track {
            meeting,
            source: Source::System,
            audio_path: track_path(&self.data_dir, meeting, Source::System),
            sample_rate_hz: crate::pipeline::TRACK_RATE,
            channels: NonZeroU16::MIN,
        };
        let folder = self.data_dir.meeting_audio(meeting);
        let added = (|| {
            std::fs::create_dir_all(&folder)?;
            std::fs::rename(import.audio, &track.audio_path)?;
            insert_track(&tx, &self.data_dir, &track)?;
            for line in import.segments {
                let NewSegment { span, text, words } = line;
                insert_segment(&tx, meeting, Source::System, *span, text, None, words)?;
            }
            Ok(())
        })();
        // On failure the rows roll back. The folder goes first, while the
        // transaction holds the write lock, so no new meeting can take this
        // id meanwhile. If removing it fails, the next start sweeps it.
        if let Err(error) = added {
            let _ = std::fs::remove_dir_all(&folder);
            return Err(error);
        }
        if let Err(error) = tx.commit() {
            let _ = std::fs::remove_dir_all(&folder);
            return Err(error.into());
        }
        Ok(meeting)
    }

    /// Records a track. `audio_path` must be inside the data directory.
    pub fn add_track(&self, track: &Track) -> Result<()> {
        insert_track(&self.conn, &self.data_dir, track)
    }

    pub fn set_state(&self, meeting: MeetingId, state: &MeetingState) -> Result<()> {
        let (name, ended_at, error) = state_columns(state);
        let changed = self.conn.execute(
            "UPDATE meetings SET state = ?2, ended_at_ms = ?3, error = ?4 WHERE id = ?1",
            params![meeting, name, ended_at, error],
        )?;
        found(changed, "meeting")
    }

    /// Run once at startup, before anything records: marks meetings left in
    /// `Recording` as `Interrupted`, and reports meetings left in
    /// `Processing`.
    pub fn recover(&self) -> Result<Recovery> {
        let tx = self.conn.unchecked_transaction()?;
        let ids = |state: &str| -> Result<Vec<MeetingId>> {
            let mut stmt = tx.prepare("SELECT id FROM meetings WHERE state = ?1 ORDER BY id")?;
            let rows = stmt.query_map([state], |row| row.get(0))?;
            collect(rows)
        };
        let recovery = Recovery {
            interrupted: ids("recording")?,
            unfinished: ids("processing")?,
        };
        tx.execute(
            "UPDATE meetings SET state = 'interrupted' WHERE state = 'recording'",
            [],
        )?;
        tx.commit()?;
        Ok(recovery)
    }

    // ---- pauses ----------------------------------------------------------

    /// Records that the recording paused at `at` on the meeting clock.
    pub fn start_pause(&self, meeting: MeetingId, at: Duration) -> Result<()> {
        self.conn.execute(
            "INSERT INTO pauses (meeting_id, at_ms) VALUES (?1, ?2)",
            params![meeting, duration_to_ms(at)],
        )?;
        Ok(())
    }

    /// Records how long the open pause lasted, when the recording resumes
    /// or stops. A meeting has at most one open pause (`one_open_pause`).
    pub fn end_pause(&self, meeting: MeetingId, length: Duration) -> Result<()> {
        let changed = self.conn.execute(
            "UPDATE pauses SET length_ms = ?2 WHERE meeting_id = ?1 AND length_ms IS NULL",
            params![meeting, duration_to_ms(length)],
        )?;
        found(changed, "open pause")
    }

    /// The meeting's pauses, in order.
    pub fn pauses(&self, meeting: MeetingId) -> Result<Vec<Pause>> {
        let mut stmt = self.conn.prepare(
            "SELECT at_ms, length_ms FROM pauses WHERE meeting_id = ?1 ORDER BY at_ms, rowid",
        )?;
        let rows = stmt.query_map(params![meeting], |row| {
            Ok(Pause {
                at: ms_to_duration(row.get(0)?),
                length: row.get::<_, Option<i64>>(1)?.map(ms_to_duration),
            })
        })?;
        collect(rows)
    }

    // ---- transcript ------------------------------------------------------

    /// Commits one transcribed segment and its words. Mic segments are "Me";
    /// system segments start without a speaker.
    pub fn insert_segment(
        &self,
        meeting: MeetingId,
        source: Source,
        span: Span,
        text: &str,
        words: &[Word],
    ) -> Result<Segment> {
        let tx = self.conn.unchecked_transaction()?;
        let id = insert_segment(&tx, meeting, source, span, text, None, words)?;
        tx.commit()?;
        Ok(Segment {
            id,
            meeting,
            span,
            text: text.to_owned(),
            voice: match source {
                Source::Mic => Voice::Me,
                Source::System => Voice::Remote(None),
            },
        })
    }

    /// Applies diarization and dedupe and marks the meeting `Ready`, all in
    /// one transaction, so a failure leaves the meeting as it was.
    ///
    /// Speakers are created for the ordinals the relabels use. Any speakers
    /// from an earlier attempt are replaced.
    pub fn finish_processing(
        &self,
        meeting: MeetingId,
        processed: &Processed,
        ended_at: SystemTime,
    ) -> Result<()> {
        let tx = self.conn.unchecked_transaction()?;
        tx.execute(
            "DELETE FROM speakers WHERE meeting_id = ?1",
            params![meeting],
        )?;
        let mut speakers: Vec<(NonZeroU32, SpeakerId)> = Vec::new();
        let mut speaker_id = |ordinal: Option<NonZeroU32>| -> Result<Option<SpeakerId>> {
            let Some(ordinal) = ordinal else {
                return Ok(None);
            };
            if let Some(&(_, id)) = speakers.iter().find(|(o, _)| *o == ordinal) {
                return Ok(Some(id));
            }
            tx.execute(
                "INSERT INTO speakers (meeting_id, ordinal) VALUES (?1, ?2)",
                params![meeting, ordinal.get()],
            )?;
            let id = SpeakerId::new(id_from_rowid(tx.last_insert_rowid()));
            speakers.push((ordinal, id));
            Ok(Some(id))
        };
        for relabel in &processed.relabels {
            match relabel {
                Relabel::Whole { segment, speaker } => {
                    let speaker = speaker_id(*speaker)?;
                    let changed = tx.execute(
                        "UPDATE segments SET speaker_id = ?3
                         WHERE id = ?1 AND meeting_id = ?2 AND source = 'system'",
                        params![segment, meeting, speaker],
                    )?;
                    found(changed, "system segment")?;
                }
                Relabel::Split { segment, pieces } => {
                    let changed = tx.execute(
                        "DELETE FROM segments
                         WHERE id = ?1 AND meeting_id = ?2 AND source = 'system'",
                        params![segment, meeting],
                    )?;
                    found(changed, "system segment")?;
                    for (speaker, words) in pieces {
                        let (Some(first), Some(last)) = (words.first(), words.last()) else {
                            return Err(StoreError::Invalid("a split piece has no words".into()));
                        };
                        let span = Span::between(first.span.start, last.span.end());
                        let text = join_words(words);
                        let speaker = speaker_id(*speaker)?;
                        insert_segment(&tx, meeting, Source::System, span, &text, speaker, words)?;
                    }
                }
            }
        }
        for segment in &processed.duplicates {
            tx.execute(
                "DELETE FROM segments WHERE id = ?1 AND meeting_id = ?2 AND source = 'mic'",
                params![segment, meeting],
            )?;
        }
        let ready = MeetingState::Ready { ended_at };
        let (name, ended_at, error) = state_columns(&ready);
        tx.execute(
            "UPDATE meetings SET state = ?2, ended_at_ms = ?3, error = ?4 WHERE id = ?1",
            params![meeting, name, ended_at, error],
        )?;
        tx.commit()?;
        Ok(())
    }

    // ---- labelling (D7) --------------------------------------------------

    pub fn rename_meeting(&self, meeting: MeetingId, title: Option<&str>) -> Result<()> {
        let changed = self.conn.execute(
            "UPDATE meetings SET title = ?2 WHERE id = ?1",
            params![meeting, title],
        )?;
        found(changed, "meeting")
    }

    /// Names a speaker; `None` or blank clears the name back to "Speaker N".
    /// Returns the speaker's meeting.
    pub fn rename_speaker(&self, speaker: SpeakerId, name: Option<&str>) -> Result<MeetingId> {
        let name = name.map(str::trim).filter(|name| !name.is_empty());
        let meeting = speaker_meeting(&self.conn, speaker)?;
        self.conn.execute(
            "UPDATE speakers SET name = ?2 WHERE id = ?1",
            params![speaker, name],
        )?;
        Ok(meeting)
    }

    /// Moves every segment of `from` to `into` and deletes `from`. Both must
    /// belong to the same meeting, which is returned.
    pub fn merge_speakers(&self, from: SpeakerId, into: SpeakerId) -> Result<MeetingId> {
        if from == into {
            return Err(StoreError::Invalid(
                "cannot merge a speaker into itself".into(),
            ));
        }
        let tx = self.conn.unchecked_transaction()?;
        let from_meeting = speaker_meeting(&tx, from)?;
        if speaker_meeting(&tx, into)? != from_meeting {
            return Err(StoreError::Invalid(
                "the speakers belong to different meetings".into(),
            ));
        }
        tx.execute(
            "UPDATE segments SET speaker_id = ?2 WHERE speaker_id = ?1",
            params![from, into],
        )?;
        tx.execute("DELETE FROM speakers WHERE id = ?1", params![from])?;
        tx.commit()?;
        Ok(from_meeting)
    }

    /// Gives one system segment to another speaker of the same meeting,
    /// which is returned.
    pub fn move_segment(&self, segment: SegmentId, speaker: SpeakerId) -> Result<MeetingId> {
        let tx = self.conn.unchecked_transaction()?;
        let (meeting, source): (MeetingId, String) = tx
            .query_row(
                "SELECT meeting_id, source FROM segments WHERE id = ?1",
                params![segment],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?
            .ok_or(StoreError::NotFound("segment"))?;
        if source != "system" {
            return Err(StoreError::Invalid(
                "only remote segments have speakers; mic segments are always \"Me\"".into(),
            ));
        }
        if speaker_meeting(&tx, speaker)? != meeting {
            return Err(StoreError::Invalid(
                "the speaker belongs to another meeting".into(),
            ));
        }
        tx.execute(
            "UPDATE segments SET speaker_id = ?2 WHERE id = ?1",
            params![segment, speaker],
        )?;
        tx.commit()?;
        Ok(meeting)
    }

    /// Deletes the meeting's rows (segments, words, speakers, tracks,
    /// pauses, notes), then its audio folder. If removing the folder fails, the
    /// rows are already gone and [`Store::remove_orphan_audio`] removes the
    /// folder later.
    pub fn delete_meeting(&self, meeting: MeetingId) -> Result<()> {
        let changed = self
            .conn
            .execute("DELETE FROM meetings WHERE id = ?1", params![meeting])?;
        found(changed, "meeting")?;
        let dir = self.data_dir.meeting_audio(meeting);
        match std::fs::remove_dir_all(&dir) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error.into()),
            _ => Ok(()),
        }
    }

    /// Removes audio folders whose meeting no longer exists, left behind
    /// when a delete could not remove its folder. Only touches folders named
    /// like a meeting id. Returns how many it removed.
    pub fn remove_orphan_audio(&self) -> Result<usize> {
        let entries = match std::fs::read_dir(self.data_dir.audio()) {
            Ok(entries) => entries,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(0),
            Err(error) => return Err(error.into()),
        };
        let mut removed = 0;
        for entry in entries {
            let entry = entry?;
            let Some(id) = entry
                .file_name()
                .to_str()
                .and_then(|n| n.parse::<u64>().ok())
            else {
                continue;
            };
            if entry.file_type()?.is_dir() && self.meeting(MeetingId::new(id))?.is_none() {
                std::fs::remove_dir_all(entry.path())?;
                removed += 1;
            }
        }
        Ok(removed)
    }

    // ---- notes ----------------------------------------------------------

    /// Stores a meeting's notes, replacing any it had, edits included.
    /// They are kept grouped by kind, each kind in the given order.
    pub fn replace_notes(
        &self,
        meeting: MeetingId,
        author: &Author,
        template: Option<TemplateId>,
        written_at: SystemTime,
        notes: &[NewNote],
    ) -> Result<()> {
        let tx = self.conn.unchecked_transaction()?;
        // Removes the old items and their sources too.
        tx.execute("DELETE FROM notes WHERE meeting_id = ?1", params![meeting])?;
        tx.execute(
            "INSERT INTO notes (meeting_id, provider, model, written_at_ms, template) \
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![
                meeting,
                author.provider.key(),
                author.model,
                to_unix_ms(written_at),
                template.map(String::from)
            ],
        )?;
        let mut ordered: Vec<&NewNote> = notes.iter().collect();
        ordered.sort_by_key(|note| NoteKind::ALL.iter().position(|&kind| kind == note.kind));
        for (position, note) in ordered.into_iter().enumerate() {
            tx.execute(
                "INSERT INTO note_items (meeting_id, kind, position, text) VALUES (?1, ?2, ?3, ?4)",
                params![
                    meeting,
                    note.kind.key(),
                    i64::try_from(position).unwrap_or(i64::MAX),
                    note.text
                ],
            )?;
            let id = NoteId::new(id_from_rowid(tx.last_insert_rowid()));
            for segment in &note.sources {
                tx.execute(
                    "INSERT OR IGNORE INTO note_sources (note_id, segment_id) VALUES (?1, ?2)",
                    params![id, segment],
                )?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    /// The meeting's notes, if any were written.
    pub fn notes(&self, meeting: MeetingId) -> Result<Option<Notes>> {
        let header = self
            .conn
            .query_row(
                "SELECT provider, model, written_at_ms, edited, template \
                 FROM notes WHERE meeting_id = ?1",
                params![meeting],
                |row| {
                    let provider: String = row.get(0)?;
                    let provider = ProviderKind::from_key(&provider).ok_or_else(|| {
                        rusqlite::Error::InvalidColumnType(
                            0,
                            format!("provider {provider}"),
                            rusqlite::types::Type::Text,
                        )
                    })?;
                    Ok((
                        Author {
                            provider,
                            model: row.get(1)?,
                        },
                        from_unix_ms(row.get(2)?),
                        row.get::<_, i64>(3)? != 0,
                        // One this build does not know counts as unknown.
                        row.get::<_, Option<String>>(4)?
                            .and_then(|id| id.parse().ok()),
                    ))
                },
            )
            .optional()?;
        let Some((author, written_at, edited, template)) = header else {
            return Ok(None);
        };
        let mut stmt = self.conn.prepare(
            "SELECT id, kind, text FROM note_items WHERE meeting_id = ?1 ORDER BY position, id",
        )?;
        let rows = stmt.query_map(params![meeting], |row| {
            let kind: String = row.get(1)?;
            Ok(Note {
                id: row.get(0)?,
                kind: NoteKind::from_key(&kind).ok_or_else(|| {
                    rusqlite::Error::InvalidColumnType(
                        1,
                        format!("note kind {kind}"),
                        rusqlite::types::Type::Text,
                    )
                })?,
                text: row.get(2)?,
                sources: Vec::new(),
            })
        })?;
        let mut items = collect(rows)?;
        let mut sources = self.conn.prepare(
            "SELECT segment_id FROM note_sources WHERE note_id = ?1 ORDER BY segment_id",
        )?;
        for item in &mut items {
            item.sources = collect(sources.query_map(params![item.id], |row| row.get(0))?)?;
        }
        Ok(Some(Notes {
            author,
            template,
            written_at,
            edited,
            items,
        }))
    }

    /// Changes one note's text, or removes the note if `text` is blank.
    /// Its sources stay. Marks the notes edited and returns their meeting.
    pub fn edit_note(&self, note: NoteId, text: &str) -> Result<MeetingId> {
        let tx = self.conn.unchecked_transaction()?;
        let meeting: MeetingId = tx
            .query_row(
                "SELECT meeting_id FROM note_items WHERE id = ?1",
                params![note],
                |row| row.get(0),
            )
            .optional()?
            .ok_or(StoreError::NotFound("note"))?;
        let text = text.trim();
        if text.is_empty() {
            tx.execute("DELETE FROM note_items WHERE id = ?1", params![note])?;
        } else {
            tx.execute(
                "UPDATE note_items SET text = ?2 WHERE id = ?1",
                params![note, text],
            )?;
        }
        tx.execute(
            "UPDATE notes SET edited = 1 WHERE meeting_id = ?1",
            params![meeting],
        )?;
        tx.commit()?;
        Ok(meeting)
    }

    // ---- reads -----------------------------------------------------------

    /// Every meeting, newest first.
    pub fn meetings(&self) -> Result<Vec<Meeting>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, title, started_at_ms, state, ended_at_ms, error
             FROM meetings ORDER BY started_at_ms DESC, id DESC",
        )?;
        let rows = stmt.query_map([], meeting_row)?;
        collect(rows)
    }

    pub fn meeting(&self, meeting: MeetingId) -> Result<Option<Meeting>> {
        Ok(self
            .conn
            .query_row(
                "SELECT id, title, started_at_ms, state, ended_at_ms, error
                 FROM meetings WHERE id = ?1",
                params![meeting],
                meeting_row,
            )
            .optional()?)
    }

    pub fn tracks(&self, meeting: MeetingId) -> Result<Vec<Track>> {
        let mut stmt = self.conn.prepare(
            "SELECT source, audio_path, sample_rate, channels
             FROM tracks WHERE meeting_id = ?1 ORDER BY source",
        )?;
        let rows = stmt.query_map(params![meeting], |row| {
            Ok(Track {
                meeting,
                source: source_column(row, 0)?,
                audio_path: self.data_dir.root().join(row.get::<_, String>(1)?),
                sample_rate_hz: NonZeroU32::new(row.get(2)?).unwrap_or(NonZeroU32::MIN),
                channels: NonZeroU16::new(row.get(3)?).unwrap_or(NonZeroU16::MIN),
            })
        })?;
        collect(rows)
    }

    /// The meeting's transcript, both tracks interleaved by start time.
    pub fn transcript(&self, meeting: MeetingId) -> Result<Vec<Segment>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, source, start_ms, end_ms, text, speaker_id
             FROM segments WHERE meeting_id = ?1 ORDER BY start_ms, id",
        )?;
        let rows = stmt.query_map(params![meeting], |row| {
            let source = source_column(row, 1)?;
            let speaker: Option<SpeakerId> = row.get(5)?;
            Ok(Segment {
                id: row.get(0)?,
                meeting,
                span: span_columns(row, 2, 3)?,
                text: row.get(4)?,
                voice: match source {
                    Source::Mic => Voice::Me,
                    Source::System => Voice::Remote(speaker),
                },
            })
        })?;
        collect(rows)
    }

    /// The meeting's system segments with their words, in time order.
    pub fn system_segments(&self, meeting: MeetingId) -> Result<Vec<WordedSegment>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, start_ms, end_ms, text FROM segments
             WHERE meeting_id = ?1 AND source = 'system' ORDER BY start_ms, id",
        )?;
        let rows = stmt.query_map(params![meeting], |row| {
            Ok(WordedSegment {
                id: row.get(0)?,
                span: span_columns(row, 1, 2)?,
                text: row.get(3)?,
                words: Vec::new(),
            })
        })?;
        let mut segments = collect(rows)?;
        let mut words = self.conn.prepare(
            "SELECT start_ms, end_ms, text FROM words WHERE segment_id = ?1 ORDER BY idx",
        )?;
        for segment in &mut segments {
            let rows = words.query_map(params![segment.id], |row| {
                Ok(Word {
                    span: span_columns(row, 0, 1)?,
                    text: row.get(2)?,
                })
            })?;
            segment.words = collect(rows)?;
        }
        Ok(segments)
    }

    pub fn speakers(&self, meeting: MeetingId) -> Result<Vec<Speaker>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, ordinal, name FROM speakers WHERE meeting_id = ?1 ORDER BY ordinal",
        )?;
        let rows = stmt.query_map(params![meeting], |row| {
            Ok(Speaker {
                id: row.get(0)?,
                meeting,
                ordinal: NonZeroU32::new(row.get(1)?).unwrap_or(NonZeroU32::MIN),
                name: row.get(2)?,
            })
        })?;
        collect(rows)
    }

    /// Full-text search over every transcript, best matches first. Each word
    /// of `query` must appear, as a whole word or a word prefix.
    pub fn search(&self, query: &str, limit: usize) -> Result<Vec<SearchHit>> {
        let Some(query) = fts_query(query) else {
            return Ok(Vec::new());
        };
        let mut stmt = self.conn.prepare(
            "SELECT s.meeting_id, s.id, s.start_ms,
                    snippet(segments_fts, 0, '[', ']', '…', 12)
             FROM segments_fts JOIN segments s ON s.id = segments_fts.rowid
             WHERE segments_fts MATCH ?1
             ORDER BY rank LIMIT ?2",
        )?;
        let rows = stmt.query_map(
            params![query, i64::try_from(limit).unwrap_or(i64::MAX)],
            |row| {
                Ok(SearchHit {
                    meeting: row.get(0)?,
                    segment: row.get(1)?,
                    start: ms_to_duration(row.get(2)?),
                    snippet: row.get(3)?,
                })
            },
        )?;
        collect(rows)
    }
}

/// Turns free text into an FTS5 query: every word must match, as a prefix.
/// Each word is quoted, so FTS5 operators in the input are plain text.
fn fts_query(input: &str) -> Option<String> {
    let terms: Vec<String> = input
        .split(|c: char| !c.is_alphanumeric() && c != '\'')
        .filter(|word| word.chars().any(char::is_alphanumeric))
        .map(|word| format!("\"{}\"*", word.replace('"', "\"\"")))
        .collect();
    (!terms.is_empty()).then(|| terms.join(" "))
}

/// Joins words that already carry their punctuation.
pub fn join_words(words: &[Word]) -> String {
    let mut text = String::new();
    for word in words {
        if !text.is_empty() {
            text.push(' ');
        }
        text.push_str(&word.text);
    }
    text
}

fn insert_track(conn: &Connection, data_dir: &DataDir, track: &Track) -> Result<()> {
    let relative = track
        .audio_path
        .strip_prefix(data_dir.root())
        .map_err(|_| StoreError::Invalid("track audio is outside the data folder".into()))?;
    conn.execute(
        "INSERT INTO tracks (meeting_id, source, audio_path, sample_rate, channels)
         VALUES (?1, ?2, ?3, ?4, ?5)",
        params![
            track.meeting,
            track.source.name(),
            relative.to_string_lossy().replace('\\', "/"),
            track.sample_rate_hz.get(),
            track.channels.get(),
        ],
    )?;
    Ok(())
}

fn insert_segment(
    conn: &Connection,
    meeting: MeetingId,
    source: Source,
    span: Span,
    text: &str,
    speaker: Option<SpeakerId>,
    words: &[Word],
) -> Result<SegmentId> {
    conn.execute(
        "INSERT INTO segments (meeting_id, source, start_ms, end_ms, text, speaker_id)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![
            meeting,
            source.name(),
            duration_to_ms(span.start),
            duration_to_ms(span.end()),
            text,
            speaker,
        ],
    )?;
    let id = SegmentId::new(id_from_rowid(conn.last_insert_rowid()));
    let mut stmt = conn.prepare_cached(
        "INSERT INTO words (segment_id, idx, start_ms, end_ms, text) VALUES (?1, ?2, ?3, ?4, ?5)",
    )?;
    for (idx, word) in words.iter().enumerate() {
        stmt.execute(params![
            id,
            i64::try_from(idx).unwrap_or(i64::MAX),
            duration_to_ms(word.span.start),
            duration_to_ms(word.span.end()),
            word.text,
        ])?;
    }
    Ok(id)
}

fn speaker_meeting(conn: &Connection, speaker: SpeakerId) -> Result<MeetingId> {
    conn.query_row(
        "SELECT meeting_id FROM speakers WHERE id = ?1",
        params![speaker],
        |row| row.get(0),
    )
    .optional()?
    .ok_or(StoreError::NotFound("speaker"))
}

fn found(changed: usize, what: &'static str) -> Result<()> {
    if changed == 0 {
        Err(StoreError::NotFound(what))
    } else {
        Ok(())
    }
}

fn collect<T>(rows: impl Iterator<Item = rusqlite::Result<T>>) -> Result<Vec<T>> {
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

fn state_columns(state: &MeetingState) -> (&'static str, Option<i64>, Option<&str>) {
    let ended = state.ended_at().map(to_unix_ms);
    match state {
        MeetingState::Recording => ("recording", ended, None),
        MeetingState::Interrupted => ("interrupted", ended, None),
        MeetingState::Processing { .. } => ("processing", ended, None),
        MeetingState::Ready { .. } => ("ready", ended, None),
        MeetingState::Failed { error, .. } => ("failed", ended, Some(error)),
    }
}

/// Columns: `id, title, started_at_ms, state, ended_at_ms, error`.
fn meeting_row(row: &Row<'_>) -> rusqlite::Result<Meeting> {
    let state: String = row.get(3)?;
    let ended_at = row.get::<_, Option<i64>>(4)?.map(from_unix_ms);
    let error: Option<String> = row.get(5)?;
    // The table's CHECK constraints guarantee the end time and error match
    // the state, so the fallbacks below never apply.
    let ended_at_or_start = || ended_at.unwrap_or(UNIX_EPOCH);
    let state = match state.as_str() {
        "recording" => MeetingState::Recording,
        "interrupted" => MeetingState::Interrupted,
        "processing" => MeetingState::Processing {
            ended_at: ended_at_or_start(),
        },
        "ready" => MeetingState::Ready {
            ended_at: ended_at_or_start(),
        },
        "failed" => MeetingState::Failed {
            ended_at: ended_at_or_start(),
            error: error.unwrap_or_default(),
        },
        other => {
            return Err(rusqlite::Error::InvalidColumnType(
                3,
                format!("state {other}"),
                rusqlite::types::Type::Text,
            ));
        }
    };
    Ok(Meeting {
        id: row.get(0)?,
        title: row.get(1)?,
        started_at: from_unix_ms(row.get(2)?),
        state,
    })
}

fn source_column(row: &Row<'_>, index: usize) -> rusqlite::Result<Source> {
    match row.get::<_, String>(index)?.as_str() {
        "mic" => Ok(Source::Mic),
        "system" => Ok(Source::System),
        other => Err(rusqlite::Error::InvalidColumnType(
            index,
            format!("source {other}"),
            rusqlite::types::Type::Text,
        )),
    }
}

fn span_columns(row: &Row<'_>, start: usize, end: usize) -> rusqlite::Result<Span> {
    Ok(Span::between(
        ms_to_duration(row.get(start)?),
        ms_to_duration(row.get(end)?),
    ))
}

/// SQLite row ids are positive, so this never changes the value.
fn id_from_rowid(id: i64) -> u64 {
    u64::try_from(id).unwrap_or_default()
}

fn duration_to_ms(duration: Duration) -> i64 {
    i64::try_from(duration.as_millis()).unwrap_or(i64::MAX)
}

fn ms_to_duration(ms: i64) -> Duration {
    Duration::from_millis(u64::try_from(ms).unwrap_or_default())
}

fn to_unix_ms(time: SystemTime) -> i64 {
    time.duration_since(UNIX_EPOCH).map_or(0, duration_to_ms)
}

fn from_unix_ms(ms: i64) -> SystemTime {
    UNIX_EPOCH + ms_to_duration(ms)
}

/// Where a track's audio goes, as an absolute path.
pub fn track_path(data_dir: &DataDir, meeting: MeetingId, source: Source) -> PathBuf {
    data_dir
        .root()
        .join(DataDir::track_relative(meeting, source))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fts_query_quotes_words_and_drops_operators() {
        assert_eq!(
            fts_query("budget OR q3"),
            Some(r#""budget"* "OR"* "q3"*"#.into())
        );
        assert_eq!(fts_query(r#"say "hi""#), Some(r#""say"* "hi"*"#.into()));
        assert_eq!(fts_query("  -*() "), None);
    }
}
