//! Which Obsidian note each meeting's block lives in, and what Stenna last
//! wrote there. Also which calendar event a meeting was recorded for.
//!
//! Desired vs applied, by comparison: nothing says "owed". A block needs
//! writing when the hash of the block rendered from the store now differs
//! from `sent_hash`, the hash `note.js` last confirmed. So a lost trigger,
//! a crash between "notes written" and "worker told", or a duplicate
//! trigger cannot lose or repeat a write.
//!
//! Single writer: the vault methods that write are `pub(crate)` and called
//! only from the Obsidian worker thread. The shell only reads.

use std::collections::BTreeMap;

use rusqlite::{OptionalExtension as _, params};

use super::{Result, Store, StoreError, collect};
use crate::meeting::MeetingId;
use crate::obsidian::NoteLink;

/// A row of `vault_notes`. Only the Obsidian worker interprets it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct VaultNote {
    pub id: i64,
    /// The hidden id in the note's `stenna-note` property.
    pub key: String,
    /// The vault's name, fixed when the note was made.
    pub vault: String,
    /// Where Stenna last saw the note: a hint, since the key finds it.
    pub path: String,
    /// The local date the note is for, `YYYY-MM-DD`.
    pub day: String,
    pub calendar_event: Option<String>,
    /// The file exists with `key` in it. `false`: the row was inserted
    /// before the file, and the create may not have happened yet.
    pub created: bool,
}

const NOTE_COLUMNS: &str = "n.id, n.key, n.vault, n.path, n.day, n.calendar_event, n.created";

fn note_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<VaultNote> {
    Ok(VaultNote {
        id: row.get(0)?,
        key: row.get(1)?,
        vault: row.get(2)?,
        path: row.get(3)?,
        day: row.get(4)?,
        calendar_event: row.get(5)?,
        created: row.get(6)?,
    })
}

/// Placeholders `?1, ?2, …` for an `IN` list.
fn placeholders(n: usize) -> String {
    (1..=n)
        .map(|i| format!("?{i}"))
        .collect::<Vec<_>>()
        .join(", ")
}

impl Store {
    // ---- calendar events -------------------------------------------------

    /// The calendar event occurrence the meeting was recorded for.
    pub fn calendar_event(&self, meeting: MeetingId) -> Result<Option<String>> {
        self.conn
            .query_row(
                "SELECT calendar_event FROM meetings WHERE id = ?1",
                params![meeting],
                |row| row.get(0),
            )
            .optional()?
            .ok_or(StoreError::NotFound("meeting"))
    }

    /// Links the meeting to an event unless it already has one. Returns
    /// whether it changed: the first link wins, so a later match never moves
    /// a meeting the user started from the calendar.
    pub fn set_calendar_event_if_unset(&self, meeting: MeetingId, event: &str) -> Result<bool> {
        let changed = self.conn.execute(
            "UPDATE meetings SET calendar_event = ?2 WHERE id = ?1 AND calendar_event IS NULL",
            params![meeting, event],
        )?;
        Ok(changed > 0)
    }

    /// Recordings per calendar event, oldest first, for the schedule.
    pub fn meetings_for_events(
        &self,
        events: &[String],
    ) -> Result<BTreeMap<String, Vec<MeetingId>>> {
        if events.is_empty() {
            return Ok(BTreeMap::new());
        }
        let mut stmt = self.conn.prepare(&format!(
            "SELECT calendar_event, id FROM meetings WHERE calendar_event IN ({})
             ORDER BY started_at_ms, id",
            placeholders(events.len())
        ))?;
        let rows = collect(stmt.query_map(rusqlite::params_from_iter(events), |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, MeetingId>(1)?))
        })?)?;
        let mut out: BTreeMap<String, Vec<MeetingId>> = BTreeMap::new();
        for (event, meeting) in rows {
            out.entry(event).or_default().push(meeting);
        }
        Ok(out)
    }

    // ---- notes, read by the shell ----------------------------------------

    /// What the meeting page shows. `None`: the meeting has no note.
    pub fn note_link(&self, meeting: MeetingId) -> Result<Option<NoteLink>> {
        Ok(self
            .conn
            .query_row(
                "SELECT n.vault, n.path, b.sent_hash, b.waiting FROM vault_blocks b
                 JOIN vault_notes n ON n.id = b.note_id WHERE b.meeting_id = ?1",
                params![meeting],
                |row| {
                    let (vault, path): (String, String) = (row.get(0)?, row.get(1)?);
                    let sent: Option<String> = row.get(2)?;
                    let waiting: Option<String> = row.get(3)?;
                    Ok(match (waiting, sent) {
                        (Some(reason), _) => NoteLink::Waiting {
                            vault,
                            path,
                            reason,
                        },
                        (None, None) => NoteLink::Waiting {
                            vault,
                            path,
                            reason: "Sending…".into(),
                        },
                        (None, Some(_)) => NoteLink::Sent { vault, path },
                    })
                },
            )
            .optional()?)
    }

    /// Notes prepped for these events: event → note path, so the schedule
    /// can offer "Open note" instead of "Prep note".
    pub fn notes_for_events(&self, events: &[String]) -> Result<BTreeMap<String, String>> {
        if events.is_empty() {
            return Ok(BTreeMap::new());
        }
        let mut stmt = self.conn.prepare(&format!(
            "SELECT calendar_event, path FROM vault_notes WHERE calendar_event IN ({})",
            placeholders(events.len())
        ))?;
        let rows = stmt.query_map(rusqlite::params_from_iter(events), |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })?;
        Ok(collect(rows)?.into_iter().collect())
    }

    // ---- notes, Obsidian worker only -------------------------------------

    pub(crate) fn vault_note_for_event(&self, event: &str) -> Result<Option<VaultNote>> {
        Ok(self
            .conn
            .query_row(
                &format!("SELECT {NOTE_COLUMNS} FROM vault_notes n WHERE n.calendar_event = ?1"),
                params![event],
                note_row,
            )
            .optional()?)
    }

    /// The note the meeting's block is bound to.
    pub(crate) fn vault_note_for_meeting(&self, meeting: MeetingId) -> Result<Option<VaultNote>> {
        Ok(self
            .conn
            .query_row(
                &format!(
                    "SELECT {NOTE_COLUMNS} FROM vault_blocks b
                     JOIN vault_notes n ON n.id = b.note_id WHERE b.meeting_id = ?1"
                ),
                params![meeting],
                note_row,
            )
            .optional()?)
    }

    /// Inserted with `created = 0`, before the file exists, so the one-note-
    /// per-event rule holds before anything is written to the vault.
    pub(crate) fn insert_vault_note(
        &self,
        key: &str,
        vault: &str,
        path: &str,
        day: &str,
        event: Option<&str>,
    ) -> Result<VaultNote> {
        self.conn.execute(
            "INSERT INTO vault_notes (key, vault, path, day, calendar_event)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![key, vault, path, day, event],
        )?;
        Ok(VaultNote {
            id: self.conn.last_insert_rowid(),
            key: key.into(),
            vault: vault.into(),
            path: path.into(),
            day: day.into(),
            calendar_event: event.map(Into::into),
            created: false,
        })
    }

    /// The create succeeded, or found the file already carrying the key.
    pub(crate) fn note_created(&self, note: i64, path: &str) -> Result<()> {
        self.conn.execute(
            "UPDATE vault_notes SET created = 1, path = ?2 WHERE id = ?1",
            params![note, path],
        )?;
        Ok(())
    }

    /// Another name, after a keyless file took the planned one. Only before
    /// the note is created.
    pub(crate) fn move_uncreated_note(&self, note: i64, path: &str) -> Result<()> {
        self.conn.execute(
            "UPDATE vault_notes SET path = ?2 WHERE id = ?1 AND created = 0",
            params![note, path],
        )?;
        Ok(())
    }

    /// Notes whose create is not confirmed: resumed on start.
    pub(crate) fn uncreated_notes(&self) -> Result<Vec<VaultNote>> {
        let mut stmt = self.conn.prepare(&format!(
            "SELECT {NOTE_COLUMNS} FROM vault_notes n WHERE n.created = 0 ORDER BY n.id"
        ))?;
        collect(stmt.query_map([], note_row)?)
    }

    /// Binds a meeting's block to a note. Idempotent; never moves a bound
    /// block to another note. Binding writes nothing to the vault.
    pub(crate) fn bind_block(&self, meeting: MeetingId, note: i64) -> Result<()> {
        self.conn.execute(
            "INSERT INTO vault_blocks (meeting_id, note_id) VALUES (?1, ?2)
             ON CONFLICT(meeting_id) DO NOTHING",
            params![meeting, note],
        )?;
        Ok(())
    }

    /// The hash of the block `note.js` last confirmed for this meeting,
    /// unless a later write is waiting: a waiting block is always written.
    pub(crate) fn confirmed_hash(&self, meeting: MeetingId) -> Result<Option<String>> {
        Ok(self
            .conn
            .query_row(
                "SELECT sent_hash FROM vault_blocks WHERE meeting_id = ?1 AND waiting IS NULL",
                params![meeting],
                |row| row.get(0),
            )
            .optional()?
            .flatten())
    }

    /// Written: store the hash, clear `waiting`, and keep the note's current
    /// path (after any rename) as the next hint.
    pub(crate) fn block_sent(&self, meeting: MeetingId, hash: &str, path: &str) -> Result<()> {
        let tx = self.conn.unchecked_transaction()?;
        tx.execute(
            "UPDATE vault_blocks SET sent_hash = ?2, waiting = NULL WHERE meeting_id = ?1",
            params![meeting, hash],
        )?;
        tx.execute(
            "UPDATE vault_notes SET path = ?2
             WHERE id = (SELECT note_id FROM vault_blocks WHERE meeting_id = ?1)",
            params![meeting, path],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// The last write did not happen, and why, for the meeting page.
    pub(crate) fn block_waiting(&self, meeting: MeetingId, reason: &str) -> Result<()> {
        self.conn.execute(
            "UPDATE vault_blocks SET waiting = ?2 WHERE meeting_id = ?1",
            params![meeting, reason],
        )?;
        Ok(())
    }

    /// Every bound meeting, oldest first, so blocks land in order.
    pub(crate) fn bound_meetings(&self) -> Result<Vec<MeetingId>> {
        let mut stmt = self
            .conn
            .prepare("SELECT meeting_id FROM vault_blocks ORDER BY meeting_id")?;
        collect(stmt.query_map([], |row| row.get(0))?)
    }

    /// Bound meetings whose last write did not happen.
    pub(crate) fn waiting_meetings(&self) -> Result<Vec<MeetingId>> {
        let mut stmt = self.conn.prepare(
            "SELECT meeting_id FROM vault_blocks WHERE waiting IS NOT NULL ORDER BY meeting_id",
        )?;
        collect(stmt.query_map([], |row| row.get(0))?)
    }

    /// The user deleted the note: forget it and its blocks, so the next
    /// Send makes a fresh one.
    pub(crate) fn forget_vault_note(&self, note: i64) -> Result<()> {
        self.conn
            .execute("DELETE FROM vault_notes WHERE id = ?1", params![note])?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, SystemTime};

    use super::*;
    use crate::data_dir::DataDir;

    fn open() -> (tempfile::TempDir, Store) {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(&DataDir::new(dir.path())).unwrap();
        (dir, store)
    }

    fn meeting(store: &Store, secs: u64) -> MeetingId {
        store
            .create_meeting(SystemTime::UNIX_EPOCH + Duration::from_secs(secs))
            .unwrap()
    }

    #[test]
    fn the_first_calendar_link_wins() {
        let (_dir, store) = open();
        let m = meeting(&store, 10);
        assert_eq!(store.calendar_event(m).unwrap(), None);
        assert!(store.set_calendar_event_if_unset(m, "e1").unwrap());
        assert!(!store.set_calendar_event_if_unset(m, "e2").unwrap());
        assert_eq!(store.calendar_event(m).unwrap().as_deref(), Some("e1"));
    }

    #[test]
    fn several_recordings_share_one_event() {
        let (_dir, store) = open();
        let (a, b, c) = (
            meeting(&store, 20),
            meeting(&store, 10),
            meeting(&store, 30),
        );
        for m in [a, b] {
            store.set_calendar_event_if_unset(m, "e1").unwrap();
        }
        store.set_calendar_event_if_unset(c, "e2").unwrap();
        let found = store
            .meetings_for_events(&["e1".into(), "missing".into()])
            .unwrap();
        assert_eq!(found, BTreeMap::from([("e1".to_owned(), vec![b, a])]));
    }

    #[test]
    fn an_event_has_at_most_one_note() {
        let (_dir, store) = open();
        store
            .insert_vault_note("k1", "Work", "a.md", "2026-12-18", Some("e1"))
            .unwrap();
        assert!(
            store
                .insert_vault_note("k2", "Work", "b.md", "2026-12-18", Some("e1"))
                .is_err()
        );
        store
            .insert_vault_note("k3", "Work", "c.md", "2026-12-18", None)
            .unwrap();
        store
            .insert_vault_note("k4", "Work", "d.md", "2026-12-18", None)
            .unwrap();
        assert_eq!(
            store.notes_for_events(&["e1".into()]).unwrap(),
            BTreeMap::from([("e1".to_owned(), "a.md".to_owned())])
        );
    }

    #[test]
    fn a_block_waits_until_sent_and_follows_renames() {
        let (_dir, store) = open();
        let m = meeting(&store, 10);
        assert_eq!(store.note_link(m).unwrap(), None);
        let note = store
            .insert_vault_note("k1", "Work", "a.md", "2026-12-18", None)
            .unwrap();
        assert_eq!(store.uncreated_notes().unwrap(), vec![note.clone()]);
        store.note_created(note.id, "a.md").unwrap();
        assert!(store.uncreated_notes().unwrap().is_empty());

        store.bind_block(m, note.id).unwrap();
        let waiting = |reason: &str| NoteLink::Waiting {
            vault: "Work".into(),
            path: "a.md".into(),
            reason: reason.into(),
        };
        assert_eq!(store.note_link(m).unwrap(), Some(waiting("Sending…")));
        store.block_waiting(m, "Obsidian is not running").unwrap();
        assert_eq!(
            store.note_link(m).unwrap(),
            Some(waiting("Obsidian is not running"))
        );
        assert_eq!(store.waiting_meetings().unwrap(), vec![m]);

        store.block_sent(m, "h1", "moved/a.md").unwrap();
        assert_eq!(
            store.note_link(m).unwrap(),
            Some(NoteLink::Sent {
                vault: "Work".into(),
                path: "moved/a.md".into()
            })
        );
        assert_eq!(store.confirmed_hash(m).unwrap().as_deref(), Some("h1"));
        store.block_waiting(m, "Obsidian is not running").unwrap();
        assert_eq!(store.confirmed_hash(m).unwrap(), None);
        store.block_sent(m, "h1", "moved/a.md").unwrap();
        assert!(store.waiting_meetings().unwrap().is_empty());
    }

    #[test]
    fn binding_never_moves_a_block_to_another_note() {
        let (_dir, store) = open();
        let m = meeting(&store, 10);
        let first = store
            .insert_vault_note("k1", "Work", "a.md", "2026-12-18", None)
            .unwrap();
        let second = store
            .insert_vault_note("k2", "Work", "b.md", "2026-12-18", None)
            .unwrap();
        store.bind_block(m, first.id).unwrap();
        store.bind_block(m, second.id).unwrap();
        assert_eq!(store.vault_note_for_meeting(m).unwrap().unwrap().key, "k1");
        assert_eq!(store.bound_meetings().unwrap(), vec![m]);
    }

    #[test]
    fn a_forgotten_note_drops_its_blocks() {
        let (_dir, store) = open();
        let m = meeting(&store, 10);
        let note = store
            .insert_vault_note("k1", "Work", "a.md", "2026-12-18", Some("e1"))
            .unwrap();
        store.bind_block(m, note.id).unwrap();
        store.forget_vault_note(note.id).unwrap();
        assert_eq!(store.note_link(m).unwrap(), None);
        assert_eq!(store.vault_note_for_event("e1").unwrap(), None);
    }

    #[test]
    fn deleting_a_meeting_drops_its_block_but_keeps_the_note() {
        let (_dir, store) = open();
        let m = meeting(&store, 10);
        let note = store
            .insert_vault_note("k1", "Work", "a.md", "2026-12-18", Some("e1"))
            .unwrap();
        store.bind_block(m, note.id).unwrap();
        store.delete_meeting(m).unwrap();
        assert!(store.bound_meetings().unwrap().is_empty());
        assert!(store.vault_note_for_event("e1").unwrap().is_some());
    }
}
