//! The SQLite store (D11): meetings, tracks, segments, words, speakers,
//! pauses, notes, tags and the word list, with FTS5 full-text search over
//! segment and note text.
//!
//! Every segment is stored with the word list applied to its text, so
//! search, notes and exports see the fixed words. The words keep what the
//! model wrote, and so does the segment's `heard` column when the list
//! changed its text. [`Store::refix`] applies a changed list again, except
//! to lines the user edited by hand ([`Store::edit_segment`]).
//!
//! Each actor opens its own [`Store`] (one connection each) on the same file.
//! The database runs in WAL mode, so readers never block the writer, and a
//! busy timeout covers the short moments two writers meet. Every segment is
//! committed as soon as it is transcribed (D14).
//!
//! Schema changes go in [`schema::MIGRATIONS`]. `PRAGMA user_version`
//! records how many have run, and [`Store::open`] runs the rest in one
//! transaction.

use std::collections::HashSet;
use std::fmt;
use std::io;
use std::num::{NonZeroU16, NonZeroU32};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use rusqlite::types::{Assign, FromSql, FromSqlError, FromSqlResult, ValueRef};
use rusqlite::{
    Connection, OptionalExtension, Row, ToSql, Transaction, TransactionBehavior, params,
};

use crate::data_dir::DataDir;
use crate::meeting::{
    Meeting, MeetingId, MeetingState, Moment, MomentId, NoteId, Pause, Segment, SegmentId, Source,
    Span, Speaker, SpeakerId, Track, Voice, Word,
};
use crate::models::SpeechModel;
use crate::notes::{Author, NewNote, Note, NoteKind, Notes, ProviderKind, TemplateId};
use crate::word_list::{self, NewRule, Rule, RuleId, RuleKind, Use, WordList};

mod find;
mod people;
mod schema;
mod vault;

pub use find::{Found, Place, SearchHit};
pub use people::{Mention, People, Person, PersonLine, PersonMeeting};
use schema::MIGRATIONS;
pub(crate) use vault::VaultNote;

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
            fn to_sql(&self, assign: Assign<'_>) -> rusqlite::Result<()> {
                let raw = i64::try_from(self.get())
                    .map_err(|error| rusqlite::Error::ToSqlConversionFailure(Box::new(error)))?;
                raw.to_sql(assign)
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

sql_id!(MeetingId, SegmentId, SpeakerId, NoteId, MomentId, RuleId);

/// A system segment with its words, as diarization needs it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WordedSegment {
    pub id: SegmentId,
    pub span: Span,
    pub text: String,
    pub words: Vec<Word>,
    /// The user edited its text, so it is never split: a split would
    /// rebuild the text from the words, as heard.
    pub edited: bool,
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
    /// The speech model that wrote the transcript.
    pub speech: SpeechModel,
}

/// The speech model that wrote new lines for [`Store::replace_lines`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Transcribed {
    pub speech: SpeechModel,
    /// The whole meeting was transcribed, not one stretch.
    pub whole: bool,
}

/// How a meeting's transcript was made (#31).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Transcription {
    /// The speech model that wrote it. `None` when not known, or when
    /// stretches of it came from different models.
    pub speech: Option<SpeechModel>,
    /// When it was last transcribed again, if ever.
    pub again_at: Option<SystemTime>,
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

/// A transcript line that takes the place of others, when part of a meeting
/// is transcribed again.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewLine {
    pub source: Source,
    /// The speaker of a system line; `None` if not known. Mic lines are
    /// always "Me" and ignore it.
    pub speaker: Option<SpeakerId>,
    /// A mic line spoken while dictating during the recording (#64).
    /// Ignored for system lines.
    pub dictation: bool,
    pub segment: NewSegment,
}

/// Everything processing changes, applied in one transaction.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Processed {
    pub relabels: Vec<Relabel>,
    /// Mic segments that repeat remote speech (D16).
    pub duplicates: Vec<SegmentId>,
}

/// Outcome of importing word rules into the store.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ImportedWordRules {
    pub added: usize,
    pub skipped: usize,
    pub removed: usize,
}

/// Where some phrases appear in stored lines, as the model wrote them.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HeardFound {
    /// How many times they appear.
    pub matches: usize,
    /// In how many meetings.
    pub meetings: usize,
    /// The first lines, newest meeting first.
    pub lines: Vec<HeardLine>,
}

/// A stored line where some phrases matched, as the model wrote it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HeardLine {
    pub meeting: MeetingId,
    pub segment: SegmentId,
    pub heard: String,
    /// Byte ranges of the matches in `heard`.
    pub matches: Vec<std::ops::Range<usize>>,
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
        let mut store = Self {
            conn,
            data_dir: data_dir.clone(),
        };
        // Foreign keys go on only after the migrations, so a migration can
        // rebuild a table that others reference without cascading deletes.
        // The bundled SQLite turns them on by default, so turn them off first.
        store.conn.pragma_update(None, "foreign_keys", false)?;
        store.migrate()?;
        store.conn.pragma_update(None, "foreign_keys", true)?;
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
        // Foreign keys are off here, so check that no migration broke one.
        let broken: i64 = if version < MIGRATIONS.len() {
            tx.query_row("SELECT count(*) FROM pragma_foreign_key_check", [], |row| {
                row.get(0)
            })?
        } else {
            0
        };
        if broken > 0 {
            return Err(StoreError::Invalid(format!(
                "upgrading the database left {broken} rows pointing nowhere"
            )));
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
            "INSERT INTO meetings (title, started_at_ms, state, ended_at_ms, speech_model)
             VALUES (?1, ?2, 'processing', ?3, ?4)",
            params![
                import.title,
                to_unix_ms(import.started_at),
                to_unix_ms(import.ended_at),
                import.speech.id()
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
            let list = word_list(&tx)?;
            for line in import.segments {
                let NewSegment { span, text, words } = line;
                let heard = Heard { text, words };
                insert_segment(
                    &tx,
                    &list,
                    meeting,
                    Source::System,
                    *span,
                    heard,
                    None,
                    false,
                )?;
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

    /// Records the speech model that transcribes a meeting as it is recorded
    /// (ARCHITECTURE D30).
    pub fn set_speech_model(&self, meeting: MeetingId, speech: SpeechModel) -> Result<()> {
        let changed = self.conn.execute(
            "UPDATE meetings SET speech_model = ?2 WHERE id = ?1",
            params![meeting, speech.id()],
        )?;
        if changed == 0 {
            return Err(StoreError::NotFound("meeting"));
        }
        Ok(())
    }

    /// Which speech model wrote the meeting's transcript, and when it was
    /// last transcribed again.
    pub fn transcription(&self, meeting: MeetingId) -> Result<Transcription> {
        self.conn
            .query_row(
                "SELECT speech_model, transcribed_again_at_ms FROM meetings WHERE id = ?1",
                params![meeting],
                |row| {
                    Ok(Transcription {
                        // One this build does not know counts as unknown.
                        speech: row
                            .get::<_, Option<String>>(0)?
                            .and_then(|id| id.parse().ok()),
                        again_at: row.get::<_, Option<i64>>(1)?.map(from_unix_ms),
                    })
                },
            )
            .optional()?
            .ok_or(StoreError::NotFound("meeting"))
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

    // ---- moments ---------------------------------------------------------

    /// Records a marked moment at `at` on the meeting clock (#108).
    pub fn add_moment(&self, meeting: MeetingId, at: Duration) -> Result<Moment> {
        if !meeting_exists(&self.conn, meeting)? {
            return Err(StoreError::NotFound("meeting"));
        }
        let at_ms = duration_to_ms(at);
        self.conn.execute(
            "INSERT INTO moments (meeting_id, at_ms) VALUES (?1, ?2)",
            params![meeting, at_ms],
        )?;
        let id = MomentId::new(id_from_rowid(self.conn.last_insert_rowid()));
        Ok(Moment {
            id,
            at: ms_to_duration(at_ms),
        })
    }

    /// The meeting's marked moments, in meeting-clock order.
    pub fn moments(&self, meeting: MeetingId) -> Result<Vec<Moment>> {
        let mut stmt = self
            .conn
            .prepare("SELECT id, at_ms FROM moments WHERE meeting_id = ?1 ORDER BY at_ms, id")?;
        let rows = stmt.query_map(params![meeting], |row| {
            Ok(Moment {
                id: row.get(0)?,
                at: ms_to_duration(row.get(1)?),
            })
        })?;
        collect(rows)
    }

    /// Removes one marked moment and returns the meeting it belonged to.
    pub fn delete_moment(&self, moment: MomentId) -> Result<MeetingId> {
        self.conn
            .query_row(
                "DELETE FROM moments WHERE id = ?1 RETURNING meeting_id",
                params![moment],
                |row| row.get(0),
            )
            .optional()?
            .ok_or(StoreError::NotFound("moment"))
    }

    // ---- transcript ------------------------------------------------------

    /// Commits one transcribed segment and its words, as the model wrote
    /// them, with the word list applied to its text. Mic segments are "Me";
    /// system segments start without a speaker.
    pub fn insert_segment(
        &self,
        meeting: MeetingId,
        source: Source,
        span: Span,
        text: &str,
        words: &[Word],
    ) -> Result<Segment> {
        self.insert_segment_inner(meeting, source, span, text, words, false)
    }

    /// Commits one mic segment spoken while dictating during a meeting (#64).
    pub fn insert_dictation_segment(
        &self,
        meeting: MeetingId,
        span: Span,
        text: &str,
        words: &[Word],
    ) -> Result<Segment> {
        self.insert_segment_inner(meeting, Source::Mic, span, text, words, true)
    }

    fn insert_segment_inner(
        &self,
        meeting: MeetingId,
        source: Source,
        span: Span,
        text: &str,
        words: &[Word],
        dictation: bool,
    ) -> Result<Segment> {
        let dictation = dictation && source == Source::Mic;
        let tx = self.conn.unchecked_transaction()?;
        let list = word_list(&tx)?;
        let heard = Heard { text, words };
        let (id, text) = insert_segment(&tx, &list, meeting, source, span, heard, None, dictation)?;
        tx.commit()?;
        Ok(Segment {
            id,
            meeting,
            span,
            text,
            voice: match source {
                Source::Mic => Voice::Me,
                Source::System => Voice::Remote(None),
            },
            dictation,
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
        let fixes = word_list(&tx)?;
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
        apply_relabels(&tx, &fixes, meeting, &processed.relabels, &mut speaker_id)?;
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

    /// Replaces lines of a `Ready` meeting with new ones, in one
    /// transaction, so a failure leaves the transcript as it was. Lines in
    /// `remove` that are already gone are skipped. A speaker that is gone,
    /// such as one merged away meanwhile, leaves its line without one.
    /// Notes keep their text, but lose links to the lines removed. The
    /// meeting keeps `by`'s speech model only if it wrote all of it.
    pub fn replace_lines(
        &self,
        meeting: MeetingId,
        remove: &[SegmentId],
        lines: &[NewLine],
        by: Transcribed,
    ) -> Result<()> {
        let tx = self.conn.unchecked_transaction()?;
        match meeting_state(&tx, meeting)?.as_deref() {
            None => return Err(StoreError::NotFound("meeting")),
            Some("ready") => {}
            Some(_) => {
                return Err(StoreError::Invalid(
                    "only a ready meeting can be transcribed again".into(),
                ));
            }
        }
        for segment in remove {
            tx.execute(
                "DELETE FROM segments WHERE id = ?1 AND meeting_id = ?2",
                params![segment, meeting],
            )?;
        }
        let list = word_list(&tx)?;
        for line in lines {
            let speaker = match (line.source, line.speaker) {
                (Source::System, Some(speaker)) => tx
                    .query_row(
                        "SELECT id FROM speakers WHERE id = ?1 AND meeting_id = ?2",
                        params![speaker, meeting],
                        |row| row.get(0),
                    )
                    .optional()?,
                _ => None,
            };
            let NewSegment { span, text, words } = &line.segment;
            let heard = Heard { text, words };
            let dictation = line.dictation && line.source == Source::Mic;
            insert_segment(
                &tx,
                &list,
                meeting,
                line.source,
                *span,
                heard,
                speaker,
                dictation,
            )?;
        }
        tx.execute(
            "UPDATE meetings SET transcribed_again_at_ms = ?2,
                 speech_model = CASE WHEN ?3 OR speech_model = ?4 THEN ?4 END
             WHERE id = ?1",
            params![
                meeting,
                to_unix_ms(SystemTime::now()),
                by.whole,
                by.speech.id()
            ],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Gives lines of a `Ready` meeting speakers found again, in one
    /// transaction, so a failure leaves them as they were.
    ///
    /// `known` matches some of the relabels' ordinals to speakers the
    /// meeting has, which keep their names. Each other ordinal gets a new
    /// speaker. Speakers left without lines are removed.
    pub fn relabel_lines(
        &self,
        meeting: MeetingId,
        relabels: &[Relabel],
        known: &[(NonZeroU32, SpeakerId)],
    ) -> Result<()> {
        let tx = self.conn.unchecked_transaction()?;
        match meeting_state(&tx, meeting)?.as_deref() {
            None => return Err(StoreError::NotFound("meeting")),
            Some("ready") => {}
            Some(_) => {
                return Err(StoreError::Invalid(
                    "only a ready meeting can have its speakers found again".into(),
                ));
            }
        }
        let fixes = word_list(&tx)?;
        let mut speakers: Vec<(NonZeroU32, SpeakerId)> = Vec::new();
        for &(ordinal, speaker) in known {
            // One merged away meanwhile is treated as new.
            if speaker_meeting(&tx, speaker).ok() == Some(meeting) {
                speakers.push((ordinal, speaker));
            }
        }
        let mut speaker_id = |ordinal: Option<NonZeroU32>| -> Result<Option<SpeakerId>> {
            let Some(ordinal) = ordinal else {
                return Ok(None);
            };
            if let Some(&(_, id)) = speakers.iter().find(|(o, _)| *o == ordinal) {
                return Ok(Some(id));
            }
            tx.execute(
                "INSERT INTO speakers (meeting_id, ordinal)
                 SELECT ?1, COALESCE(MAX(ordinal), 0) + 1 FROM speakers WHERE meeting_id = ?1",
                params![meeting],
            )?;
            let id = SpeakerId::new(id_from_rowid(tx.last_insert_rowid()));
            speakers.push((ordinal, id));
            Ok(Some(id))
        };
        apply_relabels(&tx, &fixes, meeting, relabels, &mut speaker_id)?;
        tx.execute(
            "DELETE FROM speakers WHERE meeting_id = ?1 AND id NOT IN
             (SELECT speaker_id FROM segments WHERE meeting_id = ?1 AND speaker_id IS NOT NULL)",
            params![meeting],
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

    /// Sets a meeting's title only when it is still untitled. Returns `true`
    /// if the title was written, leaving a manual title untouched.
    pub fn rename_meeting_if_untitled(&self, meeting: MeetingId, title: &str) -> Result<bool> {
        let changed = self.conn.execute(
            "UPDATE meetings SET title = ?2 WHERE id = ?1 AND title IS NULL",
            params![meeting, title],
        )?;
        Ok(changed > 0)
    }

    /// What the person typed about a meeting; empty if nothing.
    pub fn my_notes(&self, meeting: MeetingId) -> Result<String> {
        let text: Option<Option<String>> = self
            .conn
            .query_row(
                "SELECT my_notes FROM meetings WHERE id = ?1",
                params![meeting],
                |row| row.get(0),
            )
            .optional()?;
        Ok(text.flatten().unwrap_or_default())
    }

    /// Replaces what the person typed about a meeting. Safe to repeat.
    pub fn set_my_notes(&self, meeting: MeetingId, text: &str) -> Result<()> {
        let text = (!text.trim().is_empty()).then_some(text);
        let changed = self.conn.execute(
            "UPDATE meetings SET my_notes = ?2 WHERE id = ?1",
            params![meeting, text],
        )?;
        found(changed, "meeting")
    }

    /// Adds a tag to a meeting, trimmed. A tag that differs from one in use
    /// only by case is that tag. Adding a tag it has does nothing.
    pub fn tag_meeting(&self, meeting: MeetingId, tag: &str) -> Result<()> {
        let tag = tag.trim();
        if tag.is_empty() {
            return Err(StoreError::Invalid("a tag needs a name".into()));
        }
        // It reads, then writes: take the write lock first, so a write from
        // another connection in between cannot make the insert fail.
        let tx = Transaction::new_unchecked(&self.conn, TransactionBehavior::Immediate)?;
        if meeting_exists(&tx, meeting)? {
            let in_use: Option<String> = tx
                .query_row(
                    "SELECT tag FROM meeting_tags WHERE tag = ?1 LIMIT 1",
                    params![tag],
                    |row| row.get(0),
                )
                .optional()?;
            tx.execute(
                "INSERT OR IGNORE INTO meeting_tags (meeting_id, tag) VALUES (?1, ?2)",
                params![meeting, in_use.as_deref().unwrap_or(tag)],
            )?;
            tx.commit()?;
            Ok(())
        } else {
            Err(StoreError::NotFound("meeting"))
        }
    }

    /// Takes a tag off a meeting, ignoring case. Removing a tag it does not
    /// have does nothing.
    pub fn untag_meeting(&self, meeting: MeetingId, tag: &str) -> Result<()> {
        if !meeting_exists(&self.conn, meeting)? {
            return Err(StoreError::NotFound("meeting"));
        }
        self.conn.execute(
            "DELETE FROM meeting_tags WHERE meeting_id = ?1 AND tag = ?2",
            params![meeting, tag.trim()],
        )?;
        Ok(())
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

    /// Sets a line's text, as the user corrected it, in a `Ready` meeting.
    /// The line keeps its id, speaker and times. From now on the word list
    /// leaves it alone. Blank text is refused. Returns the line's meeting.
    pub fn edit_segment(&self, segment: SegmentId, text: &str) -> Result<MeetingId> {
        let text = text.trim();
        if text.is_empty() {
            return Err(StoreError::Invalid("a line needs some text".into()));
        }
        let tx = self.conn.unchecked_transaction()?;
        let (meeting, state): (MeetingId, String) = tx
            .query_row(
                "SELECT s.meeting_id, m.state FROM segments s
                 JOIN meetings m ON m.id = s.meeting_id WHERE s.id = ?1",
                params![segment],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?
            .ok_or(StoreError::NotFound("segment"))?;
        if state != "ready" {
            return Err(StoreError::Invalid(
                "a line can be edited once the meeting is ready".into(),
            ));
        }
        tx.execute(
            "UPDATE segments SET text = ?2, heard = NULL, edited = 1 WHERE id = ?1",
            params![segment, text],
        )?;
        tx.commit()?;
        Ok(meeting)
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
    /// pauses, notes, tags), then its audio folder. If removing the folder fails, the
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

    // ---- the word list (#19, #61) ----------------------------------------

    /// Every rule, oldest first.
    pub fn word_rules(&self) -> Result<Vec<Rule>> {
        word_rules(&self.conn)
    }

    /// The rules, ready to apply.
    pub fn word_list(&self) -> Result<WordList> {
        word_list(&self.conn)
    }

    /// Adds a rule, tidied by [`NewRule::tidy`]. A phrase another rule
    /// already has is refused.
    pub fn add_word_rule(&self, rule: &NewRule) -> Result<RuleId> {
        let rule = rule.tidy().map_err(StoreError::Invalid)?;
        let tx = Transaction::new_unchecked(&self.conn, TransactionBehavior::Immediate)?;
        tx.execute(
            "INSERT INTO word_rules (kind, replacement) VALUES (?1, ?2)",
            params![rule.kind.key(), rule.write],
        )?;
        let id = RuleId::new(id_from_rowid(tx.last_insert_rowid()));
        insert_heard(&tx, id, &rule.heard)?;
        tx.commit()?;
        Ok(id)
    }

    /// Replaces a rule, as [`Store::add_word_rule`] would add it.
    pub fn change_word_rule(&self, id: RuleId, rule: &NewRule) -> Result<()> {
        let rule = rule.tidy().map_err(StoreError::Invalid)?;
        let tx = Transaction::new_unchecked(&self.conn, TransactionBehavior::Immediate)?;
        let changed = tx.execute(
            "UPDATE word_rules SET kind = ?2, replacement = ?3 WHERE id = ?1",
            params![id, rule.kind.key(), rule.write],
        )?;
        found(changed, "word rule")?;
        tx.execute("DELETE FROM word_heard WHERE rule_id = ?1", params![id])?;
        insert_heard(&tx, id, &rule.heard)?;
        tx.commit()?;
        Ok(())
    }

    pub fn remove_word_rule(&self, id: RuleId) -> Result<()> {
        let changed = self
            .conn
            .execute("DELETE FROM word_rules WHERE id = ?1", params![id])?;
        found(changed, "word rule")
    }

    /// Imports word rules in a single transaction.
    ///
    /// With `replace`, all existing rules are removed first. Otherwise,
    /// existing rules stay and any phrase already claimed by an existing or
    /// earlier imported rule is dropped; rules left with no valid phrases are
    /// skipped.
    pub fn import_word_rules(&self, rules: &[NewRule], replace: bool) -> Result<ImportedWordRules> {
        let mut tidied_rules = Vec::with_capacity(rules.len());
        let mut skipped = 0;
        for raw in rules {
            match raw.tidy() {
                Ok(tidied) => tidied_rules.push(tidied),
                Err(_) => skipped += 1,
            }
        }
        if replace && !rules.is_empty() && tidied_rules.is_empty() {
            return Err(StoreError::Invalid(
                "No valid word rules were found in the import.".into(),
            ));
        }

        let tx = Transaction::new_unchecked(&self.conn, TransactionBehavior::Immediate)?;
        let removed = if replace {
            tx.execute("DELETE FROM word_rules", [])?
        } else {
            0
        };
        let mut taken: HashSet<String> = if replace {
            HashSet::new()
        } else {
            let mut stmt = tx.prepare("SELECT key FROM word_heard")?;
            let rows = stmt.query_map([], |row| row.get::<_, String>(0))?;
            collect(rows)?.into_iter().collect()
        };
        let mut added = 0;
        for tidied in tidied_rules {
            let mut kept: Vec<(String, String)> = Vec::new();
            for phrase in tidied.heard {
                let Some(key) = word_list::phrase_key(&phrase) else {
                    continue;
                };
                if !taken.contains(&key) {
                    kept.push((phrase, key));
                }
            }
            if kept.is_empty() {
                skipped += 1;
                continue;
            }
            tx.execute(
                "INSERT INTO word_rules (kind, replacement) VALUES (?1, ?2)",
                params![tidied.kind.key(), tidied.write],
            )?;
            let id = RuleId::new(id_from_rowid(tx.last_insert_rowid()));
            for (position, (phrase, key)) in kept.into_iter().enumerate() {
                tx.execute(
                    "INSERT INTO word_heard (rule_id, position, phrase, key) VALUES (?1, ?2, ?3, ?4)",
                    params![
                        id,
                        i64::try_from(position).unwrap_or(i64::MAX),
                        phrase,
                        key
                    ],
                )?;
                taken.insert(key);
            }
            added += 1;
        }
        tx.commit()?;
        Ok(ImportedWordRules {
            added,
            skipped,
            removed,
        })
    }

    /// Applies the current word list again to stored lines, of one meeting
    /// or of all of them, after the list changed. Returns how many lines
    /// changed. Their ids stay, so notes still point at them.
    pub fn refix(&self, meeting: Option<MeetingId>) -> Result<usize> {
        let tx = Transaction::new_unchecked(&self.conn, TransactionBehavior::Immediate)?;
        let list = word_list(&tx)?;
        let mut changed = 0;
        {
            let mut update =
                tx.prepare("UPDATE segments SET text = ?2, heard = ?3 WHERE id = ?1")?;
            for (id, text, heard) in stale_lines(&tx, &list, meeting)? {
                let kept = (text != heard).then_some(heard);
                update.execute(params![id, text, kept])?;
                changed += 1;
            }
        }
        tx.commit()?;
        Ok(changed)
    }

    /// How many of the meeting's lines the current word list would write
    /// differently, because the list changed since they were stored.
    pub fn stale_lines(&self, meeting: MeetingId) -> Result<usize> {
        let list = word_list(&self.conn)?;
        Ok(stale_lines(&self.conn, &list, Some(meeting))?.len())
    }

    /// Where any of `phrases` appears in what the model wrote, with the
    /// first `limit` lines. For showing what a new rule would change.
    pub fn find_heard(&self, phrases: &[String], limit: usize) -> Result<HeardFound> {
        let rule = Rule {
            id: RuleId::new(0),
            kind: RuleKind::Fix,
            heard: phrases.to_vec(),
            write: String::new(),
        };
        let list = WordList::new(&[rule]);
        let mut found = HeardFound::default();
        if list.is_empty() {
            return Ok(found);
        }
        let mut stmt = self.conn.prepare(
            "SELECT s.meeting_id, s.id, coalesce(s.heard, s.text)
             FROM segments s JOIN meetings m ON m.id = s.meeting_id
             WHERE s.edited = 0
             ORDER BY m.started_at_ms DESC, m.id DESC, s.start_ms, s.id",
        )?;
        let rows = stmt.query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?;
        let mut last_meeting = None;
        for row in rows {
            let (meeting, segment, heard): (MeetingId, SegmentId, String) = row?;
            let matches: Vec<_> = list
                .find(&heard, Use::Meeting)
                .into_iter()
                .map(|found| found.range)
                .collect();
            if matches.is_empty() {
                continue;
            }
            found.matches += matches.len();
            // Rows come grouped by meeting.
            if last_meeting != Some(meeting) {
                last_meeting = Some(meeting);
                found.meetings += 1;
            }
            if found.lines.len() < limit {
                found.lines.push(HeardLine {
                    meeting,
                    segment,
                    heard,
                    matches,
                });
            }
        }
        Ok(found)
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
        let mut meetings = collect(stmt.query_map([], meeting_row)?)?;
        let mut stmt = self
            .conn
            .prepare("SELECT meeting_id, tag FROM meeting_tags ORDER BY tag")?;
        let rows = stmt.query_map([], |row| Ok((row.get::<_, MeetingId>(0)?, row.get(1)?)))?;
        for (id, tag) in collect::<(MeetingId, String)>(rows)? {
            if let Some(meeting) = meetings.iter_mut().find(|m| m.id == id) {
                meeting.tags.push(tag);
            }
        }
        Ok(meetings)
    }

    pub fn meeting(&self, meeting: MeetingId) -> Result<Option<Meeting>> {
        let found = self
            .conn
            .query_row(
                "SELECT id, title, started_at_ms, state, ended_at_ms, error
                 FROM meetings WHERE id = ?1",
                params![meeting],
                meeting_row,
            )
            .optional()?;
        let Some(mut found) = found else {
            return Ok(None);
        };
        found.tags = self.meeting_tags(meeting)?;
        Ok(Some(found))
    }

    /// The meeting's tags, sorted without case.
    pub fn meeting_tags(&self, meeting: MeetingId) -> Result<Vec<String>> {
        let mut stmt = self
            .conn
            .prepare("SELECT tag FROM meeting_tags WHERE meeting_id = ?1 ORDER BY tag")?;
        collect(stmt.query_map(params![meeting], |row| row.get(0))?)
    }

    /// Every tag in use, sorted without case, with how many meetings have it.
    pub fn tags(&self) -> Result<Vec<(String, usize)>> {
        let mut stmt = self
            .conn
            .prepare("SELECT tag, count(*) FROM meeting_tags GROUP BY tag ORDER BY tag")?;
        let rows = stmt.query_map([], |row| {
            Ok((
                row.get(0)?,
                usize::try_from(row.get::<_, i64>(1)?).unwrap_or(0),
            ))
        })?;
        collect(rows)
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
            "SELECT id, source, start_ms, end_ms, text, speaker_id, dictation
             FROM segments WHERE meeting_id = ?1 ORDER BY start_ms, id",
        )?;
        let rows = stmt.query_map(params![meeting], |row| {
            let source = source_column(row, 1)?;
            let speaker: Option<SpeakerId> = row.get(5)?;
            let dictation: bool = row.get(6)?;
            Ok(Segment {
                id: row.get(0)?,
                meeting,
                span: span_columns(row, 2, 3)?,
                text: row.get(4)?,
                voice: match source {
                    Source::Mic => Voice::Me,
                    Source::System => Voice::Remote(speaker),
                },
                dictation: dictation && source == Source::Mic,
            })
        })?;
        collect(rows)
    }

    /// The meeting's system segments with their words, in time order.
    pub fn system_segments(&self, meeting: MeetingId) -> Result<Vec<WordedSegment>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, start_ms, end_ms, text, edited FROM segments
             WHERE meeting_id = ?1 AND source = 'system' ORDER BY start_ms, id",
        )?;
        let rows = stmt.query_map(params![meeting], |row| {
            Ok(WordedSegment {
                id: row.get(0)?,
                span: span_columns(row, 1, 2)?,
                text: row.get(3)?,
                words: Vec::new(),
                edited: row.get(4)?,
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
}

/// Gives system lines the speakers `relabels` names, splitting lines where
/// they say. `speaker_id` turns each ordinal into a speaker.
fn apply_relabels(
    tx: &Connection,
    fixes: &WordList,
    meeting: MeetingId,
    relabels: &[Relabel],
    speaker_id: &mut dyn FnMut(Option<NonZeroU32>) -> Result<Option<SpeakerId>>,
) -> Result<()> {
    for relabel in relabels {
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
                    // From the words as heard, so the list is applied
                    // to each piece as to any new line.
                    let text = join_words(words);
                    let heard = Heard { text: &text, words };
                    let speaker = speaker_id(*speaker)?;
                    insert_segment(
                        tx,
                        fixes,
                        meeting,
                        Source::System,
                        span,
                        heard,
                        speaker,
                        false,
                    )?;
                }
            }
        }
    }
    Ok(())
}

/// A meeting's state column; `None` if there is no such meeting.
fn meeting_state(conn: &Connection, meeting: MeetingId) -> Result<Option<String>> {
    Ok(conn
        .query_row(
            "SELECT state FROM meetings WHERE id = ?1",
            params![meeting],
            |row| row.get(0),
        )
        .optional()?)
}

/// Whether `c` belongs to Chinese or Japanese, which are written without
/// spaces between words.
pub(crate) fn unspaced(c: char) -> bool {
    // Punctuation and kana, characters, and full-width forms.
    matches!(
        u32::from(c),
        0x3000..=0x30ff | 0x3400..=0x9fff | 0xff00..=0xffef
    )
}

/// Joins words that already carry their punctuation. Chinese and Japanese
/// are written without spaces, so none goes between their characters.
pub fn join_words(words: &[Word]) -> String {
    let mut text = String::new();
    for word in words {
        let joined = text.chars().next_back().is_some_and(unspaced)
            && word.text.chars().next().is_some_and(unspaced);
        if !text.is_empty() && !joined {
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

/// A line as the model wrote it.
#[derive(Clone, Copy)]
struct Heard<'a> {
    text: &'a str,
    words: &'a [Word],
}

/// Stores a line with `list` applied to its text. Returns its id and text.
#[expect(clippy::too_many_arguments, reason = "one row's fields")]
fn insert_segment(
    conn: &Connection,
    list: &WordList,
    meeting: MeetingId,
    source: Source,
    span: Span,
    heard: Heard<'_>,
    speaker: Option<SpeakerId>,
    dictation: bool,
) -> Result<(SegmentId, String)> {
    let Heard { text: heard, words } = heard;
    let text = list.apply(heard, Use::Meeting);
    let dictation = dictation && source == Source::Mic;
    conn.execute(
        "INSERT INTO segments (meeting_id, source, start_ms, end_ms, text, speaker_id, heard, dictation)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        params![
            meeting,
            source.name(),
            duration_to_ms(span.start),
            duration_to_ms(span.end()),
            text,
            speaker,
            (text != heard).then_some(heard),
            dictation,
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
    Ok((id, text))
}

fn word_rules(conn: &Connection) -> Result<Vec<Rule>> {
    let mut stmt = conn.prepare("SELECT id, kind, replacement FROM word_rules ORDER BY id")?;
    let rows = stmt.query_map([], |row| {
        let kind: String = row.get(1)?;
        Ok(Rule {
            id: row.get(0)?,
            kind: RuleKind::from_key(&kind).ok_or_else(|| {
                rusqlite::Error::InvalidColumnType(
                    1,
                    format!("rule kind {kind}"),
                    rusqlite::types::Type::Text,
                )
            })?,
            heard: Vec::new(),
            write: row.get(2)?,
        })
    })?;
    let mut rules = collect(rows)?;
    let mut heard =
        conn.prepare("SELECT phrase FROM word_heard WHERE rule_id = ?1 ORDER BY position")?;
    for rule in &mut rules {
        rule.heard = collect(heard.query_map(params![rule.id], |row| row.get(0))?)?;
    }
    Ok(rules)
}

fn word_list(conn: &Connection) -> Result<WordList> {
    Ok(WordList::new(&word_rules(conn)?))
}

/// Stores a rule's phrases, already tidied. A phrase another rule has is
/// refused, naming that rule.
fn insert_heard(conn: &Connection, rule: RuleId, phrases: &[String]) -> Result<()> {
    for (position, phrase) in phrases.iter().enumerate() {
        let Some(key) = word_list::phrase_key(phrase) else {
            continue;
        };
        let taken: Option<String> = conn
            .query_row(
                "SELECT r.replacement FROM word_heard h JOIN word_rules r ON r.id = h.rule_id
                 WHERE h.key = ?1 AND h.rule_id <> ?2",
                params![key, rule],
                |row| row.get(0),
            )
            .optional()?;
        if let Some(write) = taken {
            let write = write.lines().next().unwrap_or_default();
            return Err(StoreError::Invalid(format!(
                "\u{201c}{phrase}\u{201d} is already used for \u{201c}{write}\u{201d}"
            )));
        }
        conn.execute(
            "INSERT INTO word_heard (rule_id, position, phrase, key) VALUES (?1, ?2, ?3, ?4)",
            params![
                rule,
                i64::try_from(position).unwrap_or(i64::MAX),
                phrase,
                key
            ],
        )?;
    }
    Ok(())
}

/// Lines that `list` would write differently from how they are stored, of
/// one meeting or all: each id with its new text and what the model wrote.
fn stale_lines(
    conn: &Connection,
    list: &WordList,
    meeting: Option<MeetingId>,
) -> Result<Vec<(SegmentId, String, String)>> {
    let mut stmt = conn.prepare(
        "SELECT id, text, coalesce(heard, text) FROM segments
         WHERE (?1 IS NULL OR meeting_id = ?1) AND edited = 0",
    )?;
    let rows = stmt.query_map(params![meeting], |row| {
        Ok((row.get(0)?, row.get(1)?, row.get(2)?))
    })?;
    let mut stale = Vec::new();
    for row in rows {
        let (id, text, heard): (SegmentId, String, String) = row?;
        let fixed = list.apply(&heard, Use::Meeting);
        if fixed != text {
            stale.push((id, fixed, heard));
        }
    }
    Ok(stale)
}

fn meeting_exists(conn: &Connection, meeting: MeetingId) -> Result<bool> {
    Ok(conn
        .query_row(
            "SELECT 1 FROM meetings WHERE id = ?1",
            params![meeting],
            |_| Ok(()),
        )
        .optional()?
        .is_some())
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
        tags: Vec::new(),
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
