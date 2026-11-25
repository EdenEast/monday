//! Store round trips, observed through its public API.

use std::num::{NonZeroU16, NonZeroU32};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use monday_core::data_dir::DataDir;
use monday_core::meeting::{MeetingState, Pause, SegmentId, Source, Span, Track, Voice, Word};
use monday_core::notes::{Author, NewNote, NoteKind, ProviderKind, TemplateId};
use monday_core::store::{Processed, Relabel, Store, StoreError};

fn secs(s: f64) -> Duration {
    Duration::from_secs_f64(s)
}

fn word(text: &str, start: f64, end: f64) -> Word {
    Word {
        text: text.into(),
        span: Span::between(secs(start), secs(end)),
    }
}

fn at(unix_s: u64) -> SystemTime {
    UNIX_EPOCH + Duration::from_secs(unix_s)
}

fn ordinal(n: u32) -> Option<NonZeroU32> {
    NonZeroU32::new(n)
}

fn open() -> (tempfile::TempDir, DataDir, Store) {
    let dir = tempfile::tempdir().unwrap();
    let data = DataDir::new(dir.path());
    let store = Store::open(&data).unwrap();
    (dir, data, store)
}

#[test]
fn meeting_lifecycle_round_trips() {
    let (_dir, _data, store) = open();
    let id = store.create_meeting(at(1_000)).unwrap();
    let meeting = store.meeting(id).unwrap().unwrap();
    assert_eq!(meeting.state, MeetingState::Recording);
    assert_eq!(meeting.started_at, at(1_000));
    assert_eq!(meeting.title, None);

    let failed = MeetingState::Failed {
        ended_at: at(1_060),
        error: "diarizer crashed".into(),
    };
    store.set_state(id, &failed).unwrap();
    assert_eq!(store.meeting(id).unwrap().unwrap().state, failed);

    store.rename_meeting(id, Some("Standup")).unwrap();
    assert_eq!(
        store.meeting(id).unwrap().unwrap().title.as_deref(),
        Some("Standup")
    );
}

#[test]
fn reopening_keeps_data_and_does_not_rerun_migrations() {
    let (_dir, data, store) = open();
    let id = store.create_meeting(at(5)).unwrap();
    drop(store);
    let store = Store::open(&data).unwrap();
    assert_eq!(store.meetings().unwrap().len(), 1);
    assert!(store.meeting(id).unwrap().is_some());
}

#[test]
fn meetings_are_listed_newest_first() {
    let (_dir, _data, store) = open();
    let old = store.create_meeting(at(100)).unwrap();
    let new = store.create_meeting(at(200)).unwrap();
    let ids: Vec<_> = store.meetings().unwrap().iter().map(|m| m.id).collect();
    assert_eq!(ids, [new, old]);
}

#[test]
fn recover_interrupts_recordings_and_reports_unfinished_processing() {
    let (_dir, _data, store) = open();
    let recording = store.create_meeting(at(1)).unwrap();
    let processing = store.create_meeting(at(2)).unwrap();
    store
        .set_state(processing, &MeetingState::Processing { ended_at: at(3) })
        .unwrap();
    let ready = store.create_meeting(at(4)).unwrap();
    store
        .set_state(ready, &MeetingState::Ready { ended_at: at(5) })
        .unwrap();

    let recovery = store.recover().unwrap();

    assert_eq!(recovery.interrupted, [recording]);
    assert_eq!(recovery.unfinished, [processing]);
    let state = |id| store.meeting(id).unwrap().unwrap().state;
    assert_eq!(state(recording), MeetingState::Interrupted);
    assert_eq!(
        state(processing),
        MeetingState::Processing { ended_at: at(3) }
    );
    assert_eq!(state(ready), MeetingState::Ready { ended_at: at(5) });
    // Running it again finds nothing new.
    assert_eq!(store.recover().unwrap().interrupted, []);
}

#[test]
fn transcript_interleaves_tracks_by_time() {
    let (_dir, _data, store) = open();
    let id = store.create_meeting(at(1)).unwrap();
    let span = |a, b| Span::between(secs(a), secs(b));
    store
        .insert_segment(id, Source::System, span(2.0, 3.0), "Second.", &[])
        .unwrap();
    store
        .insert_segment(id, Source::Mic, span(0.5, 1.5), "First.", &[])
        .unwrap();

    let transcript = store.transcript(id).unwrap();
    let lines: Vec<_> = transcript
        .iter()
        .map(|s| (s.text.as_str(), s.voice, s.span))
        .collect();
    assert_eq!(
        lines,
        [
            ("First.", Voice::Me, span(0.5, 1.5)),
            ("Second.", Voice::Remote(None), span(2.0, 3.0)),
        ]
    );
}

#[test]
fn tracks_are_stored_relative_and_returned_absolute() {
    let (_dir, data, store) = open();
    let id = store.create_meeting(at(1)).unwrap();
    let path = monday_core::store::track_path(&data, id, Source::Mic);
    let track = Track {
        meeting: id,
        source: Source::Mic,
        audio_path: path.clone(),
        sample_rate_hz: NonZeroU32::new(48_000).unwrap(),
        channels: NonZeroU16::new(2).unwrap(),
    };
    store.add_track(&track).unwrap();
    assert_eq!(store.tracks(id).unwrap(), [track]);
    assert!(path.starts_with(data.root()));
}

#[test]
fn finish_processing_labels_splits_dedupes_and_readies_at_once() {
    let (_dir, _data, store) = open();
    let id = store.create_meeting(at(1)).unwrap();
    let whole_words = [word("Hello", 0.0, 0.4), word("there.", 0.4, 0.8)];
    let whole = store
        .insert_segment(
            id,
            Source::System,
            Span::between(secs(0.0), secs(0.8)),
            "Hello there.",
            &whole_words,
        )
        .unwrap();
    let split_words = [
        word("Yes.", 2.0, 2.3),
        word("No,", 2.5, 2.8),
        word("never.", 2.8, 3.2),
    ];
    let split = store
        .insert_segment(
            id,
            Source::System,
            Span::between(secs(2.0), secs(3.2)),
            "Yes. No, never.",
            &split_words,
        )
        .unwrap();
    let echo = store
        .insert_segment(
            id,
            Source::Mic,
            Span::between(secs(0.1), secs(0.9)),
            "hello there",
            &[],
        )
        .unwrap();

    let processed = Processed {
        relabels: vec![
            Relabel::Whole {
                segment: whole.id,
                speaker: ordinal(1),
            },
            Relabel::Split {
                segment: split.id,
                pieces: vec![
                    (ordinal(1), split_words[..1].to_vec()),
                    (ordinal(2), split_words[1..].to_vec()),
                ],
            },
        ],
        duplicates: vec![echo.id],
    };
    store.finish_processing(id, &processed, at(9)).unwrap();

    assert_eq!(
        store.meeting(id).unwrap().unwrap().state,
        MeetingState::Ready { ended_at: at(9) }
    );
    let speakers = store.speakers(id).unwrap();
    let ordinals: Vec<_> = speakers.iter().map(|s| s.ordinal.get()).collect();
    assert_eq!(ordinals, [1, 2]);
    let speaker = |n: usize| Voice::Remote(Some(speakers[n].id));
    let lines: Vec<_> = store
        .transcript(id)
        .unwrap()
        .into_iter()
        .map(|s| (s.text, s.voice, s.span))
        .collect();
    assert_eq!(
        lines,
        [
            (
                "Hello there.".into(),
                speaker(0),
                Span::between(secs(0.0), secs(0.8))
            ),
            (
                "Yes.".into(),
                speaker(0),
                Span::between(secs(2.0), secs(2.3))
            ),
            (
                "No, never.".into(),
                speaker(1),
                Span::between(secs(2.5), secs(3.2))
            ),
        ]
    );
    // Split pieces keep their words for later processing.
    let pieces = store.system_segments(id).unwrap();
    assert_eq!(pieces[2].words, split_words[1..]);
}

#[test]
fn a_failed_finish_changes_nothing() {
    let (_dir, _data, store) = open();
    let id = store.create_meeting(at(1)).unwrap();
    let segment = store
        .insert_segment(
            id,
            Source::System,
            Span::between(secs(0.0), secs(1.0)),
            "Hi.",
            &[],
        )
        .unwrap();
    store
        .set_state(id, &MeetingState::Processing { ended_at: at(2) })
        .unwrap();
    let processed = Processed {
        relabels: vec![
            Relabel::Whole {
                segment: segment.id,
                speaker: ordinal(1),
            },
            // A segment that does not exist makes the transaction fail.
            Relabel::Whole {
                segment: monday_core::meeting::SegmentId::new(999),
                speaker: ordinal(2),
            },
        ],
        duplicates: vec![],
    };
    assert!(matches!(
        store.finish_processing(id, &processed, at(2)),
        Err(StoreError::NotFound(_))
    ));
    assert_eq!(store.speakers(id).unwrap(), []);
    assert_eq!(store.transcript(id).unwrap()[0].voice, Voice::Remote(None));
    assert_eq!(
        store.meeting(id).unwrap().unwrap().state,
        MeetingState::Processing { ended_at: at(2) }
    );
}

/// A meeting with two diarized speakers and one segment each.
fn labelled_meeting(
    store: &Store,
) -> (
    monday_core::meeting::MeetingId,
    Vec<monday_core::meeting::Segment>,
) {
    let id = store.create_meeting(at(1)).unwrap();
    let a = store
        .insert_segment(
            id,
            Source::System,
            Span::between(secs(0.0), secs(1.0)),
            "One.",
            &[],
        )
        .unwrap();
    let b = store
        .insert_segment(
            id,
            Source::System,
            Span::between(secs(1.0), secs(2.0)),
            "Two.",
            &[],
        )
        .unwrap();
    let processed = Processed {
        relabels: vec![
            Relabel::Whole {
                segment: a.id,
                speaker: ordinal(1),
            },
            Relabel::Whole {
                segment: b.id,
                speaker: ordinal(2),
            },
        ],
        duplicates: vec![],
    };
    store.finish_processing(id, &processed, at(3)).unwrap();
    (id, store.transcript(id).unwrap())
}

#[test]
fn rename_merge_and_move_speakers() {
    let (_dir, _data, store) = open();
    let (id, segments) = labelled_meeting(&store);
    let speakers = store.speakers(id).unwrap();
    let (first, second) = (speakers[0].id, speakers[1].id);

    store.rename_speaker(first, Some("  Ada ")).unwrap();
    assert_eq!(store.speakers(id).unwrap()[0].name.as_deref(), Some("Ada"));
    store.rename_speaker(first, Some("")).unwrap();
    assert_eq!(store.speakers(id).unwrap()[0].name, None);

    store.move_segment(segments[1].id, first).unwrap();
    assert_eq!(
        store.transcript(id).unwrap()[1].voice,
        Voice::Remote(Some(first))
    );
    store.move_segment(segments[1].id, second).unwrap();

    store.merge_speakers(second, first).unwrap();
    let voices: Vec<_> = store
        .transcript(id)
        .unwrap()
        .iter()
        .map(|s| s.voice)
        .collect();
    assert_eq!(
        voices,
        [Voice::Remote(Some(first)), Voice::Remote(Some(first))]
    );
    assert_eq!(store.speakers(id).unwrap().len(), 1);
}

#[test]
fn labelling_rejects_cross_meeting_and_mic_changes() {
    let (_dir, _data, store) = open();
    let (one, _) = labelled_meeting(&store);
    let (two, two_segments) = labelled_meeting(&store);
    let one_speaker = store.speakers(one).unwrap()[0].id;
    let two_speaker = store.speakers(two).unwrap()[0].id;

    assert!(matches!(
        store.merge_speakers(one_speaker, two_speaker),
        Err(StoreError::Invalid(_))
    ));
    assert!(matches!(
        store.move_segment(two_segments[0].id, one_speaker),
        Err(StoreError::Invalid(_))
    ));
    let mic = store
        .insert_segment(
            two,
            Source::Mic,
            Span::between(secs(5.0), secs(6.0)),
            "Me.",
            &[],
        )
        .unwrap();
    assert!(matches!(
        store.move_segment(mic.id, two_speaker),
        Err(StoreError::Invalid(_))
    ));
}

#[test]
fn search_finds_words_and_prefixes_across_meetings() {
    let (_dir, _data, store) = open();
    let one = store.create_meeting(at(1)).unwrap();
    let two = store.create_meeting(at(2)).unwrap();
    let span = Span::between(secs(4.0), secs(5.0));
    let budget = store
        .insert_segment(one, Source::Mic, span, "The budget is approved.", &[])
        .unwrap();
    store
        .insert_segment(two, Source::System, span, "Lunch is at noon.", &[])
        .unwrap();

    let hits = store.search("budg approved", 10).unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!((hits[0].meeting, hits[0].segment), (one, budget.id));
    assert_eq!(hits[0].start, secs(4.0));
    assert!(hits[0].snippet.contains("[budget]"), "{}", hits[0].snippet);

    assert_eq!(store.search("dinner", 10).unwrap(), []);
    assert_eq!(store.search("\"", 10).unwrap(), []);
}

#[test]
fn search_follows_splits_and_deletes() {
    let (_dir, _data, store) = open();
    let id = store.create_meeting(at(1)).unwrap();
    let words = [word("Alpha", 0.0, 0.5), word("bravo.", 1.0, 1.5)];
    let segment = store
        .insert_segment(
            id,
            Source::System,
            Span::between(secs(0.0), secs(1.5)),
            "Alpha bravo.",
            &words,
        )
        .unwrap();
    let processed = Processed {
        relabels: vec![Relabel::Split {
            segment: segment.id,
            pieces: vec![
                (ordinal(1), words[..1].to_vec()),
                (ordinal(2), words[1..].to_vec()),
            ],
        }],
        duplicates: vec![],
    };
    store.finish_processing(id, &processed, at(2)).unwrap();
    let hits = store.search("bravo", 10).unwrap();
    assert_eq!(hits.len(), 1);
    assert_ne!(hits[0].segment, segment.id);

    store.delete_meeting(id).unwrap();
    assert_eq!(store.search("bravo", 10).unwrap(), []);
}

#[test]
fn delete_removes_rows_and_audio_and_orphans_are_swept() {
    let (_dir, data, store) = open();
    let (id, _) = labelled_meeting(&store);
    let audio = data.meeting_audio(id);
    std::fs::create_dir_all(&audio).unwrap();
    std::fs::write(audio.join("mic.opus"), b"x").unwrap();

    store.delete_meeting(id).unwrap();
    assert!(store.meeting(id).unwrap().is_none());
    assert_eq!(store.transcript(id).unwrap(), []);
    assert_eq!(store.speakers(id).unwrap(), []);
    assert!(!audio.exists());
    assert!(matches!(
        store.delete_meeting(id),
        Err(StoreError::NotFound(_))
    ));

    // A folder left behind by a failed delete is swept; others are kept.
    let kept = store.create_meeting(at(9)).unwrap();
    for name in ["77", &kept.to_string(), "notes"] {
        std::fs::create_dir_all(data.audio().join(name)).unwrap();
    }
    assert_eq!(store.remove_orphan_audio().unwrap(), 1);
    assert!(!data.audio().join("77").exists());
    assert!(data.meeting_audio(kept).exists());
    assert!(data.audio().join("notes").exists());
}

#[test]
fn pauses_round_trip_and_go_with_their_meeting() {
    let (_dir, _data, store) = open();
    let id = store.create_meeting(at(1)).unwrap();
    let other = store.create_meeting(at(2)).unwrap();
    // No pause is open yet.
    assert!(matches!(
        store.end_pause(id, secs(1.0)),
        Err(StoreError::NotFound(_))
    ));
    store.start_pause(id, secs(10.0)).unwrap();
    store.end_pause(id, secs(65.0)).unwrap();
    store.start_pause(id, secs(42.5)).unwrap();
    // Only one pause can be open at a time.
    assert!(store.start_pause(id, secs(50.0)).is_err());
    store.start_pause(other, secs(3.0)).unwrap();
    assert_eq!(
        store.pauses(id).unwrap(),
        [
            Pause {
                at: secs(10.0),
                length: Some(secs(65.0)),
            },
            // Still open, as after a crash during a pause.
            Pause {
                at: secs(42.5),
                length: None,
            },
        ]
    );
    store.delete_meeting(id).unwrap();
    assert_eq!(store.pauses(id).unwrap(), []);
    assert_eq!(store.pauses(other).unwrap().len(), 1);
}

#[test]
fn many_connections_can_open_a_new_database_at_once() {
    // At startup the engine, processor and UI each open their own
    // connection. Before the migration took the write lock first, two of
    // them could fail with "database is locked".
    for _ in 0..20 {
        let dir = tempfile::tempdir().unwrap();
        let data = DataDir::new(dir.path());
        let barrier = std::sync::Barrier::new(8);
        std::thread::scope(|scope| {
            let opens: Vec<_> = (0..8)
                .map(|_| {
                    scope.spawn(|| {
                        barrier.wait();
                        Store::open(&data).map(drop)
                    })
                })
                .collect();
            for open in opens {
                open.join().unwrap().unwrap();
            }
        });
    }
}

fn note(kind: NoteKind, text: &str, sources: &[SegmentId]) -> NewNote {
    NewNote {
        kind,
        text: text.into(),
        sources: sources.to_vec(),
    }
}

#[test]
fn notes_round_trip_grouped_by_kind_and_are_replaced_whole() {
    let (_dir, _data, store) = open();
    let id = store.create_meeting(at(1_000)).unwrap();
    assert_eq!(store.notes(id).unwrap(), None);
    let hello = store
        .insert_segment(
            id,
            Source::Mic,
            Span::between(secs(0.0), secs(1.0)),
            "Hello",
            &[],
        )
        .unwrap()
        .id;
    let budget = store
        .insert_segment(
            id,
            Source::Mic,
            Span::between(secs(2.0), secs(3.0)),
            "Budget",
            &[],
        )
        .unwrap()
        .id;
    let author = Author {
        provider: ProviderKind::Ollama,
        model: Some("qwen3.5:2b".into()),
    };
    // Out of order: an action before the summary.
    store
        .replace_notes(
            id,
            &author,
            Some(TemplateId::Own(7)),
            at(1_100),
            &[
                note(NoteKind::Action, "Ada: send it.", &[budget]),
                note(NoteKind::Summary, "They met.", &[budget, hello]),
                note(NoteKind::Summary, "Budget is fine.", &[]),
            ],
        )
        .unwrap();
    let notes = store.notes(id).unwrap().unwrap();
    assert_eq!(notes.author, author);
    assert_eq!(notes.template, Some(TemplateId::Own(7)));
    assert_eq!(notes.written_at, at(1_100));
    assert!(!notes.edited);
    let items: Vec<_> = notes
        .items
        .iter()
        .map(|n| (n.kind, n.text.as_str(), n.sources.clone()))
        .collect();
    assert_eq!(
        items,
        [
            (NoteKind::Summary, "They met.", vec![hello, budget]),
            (NoteKind::Summary, "Budget is fine.", vec![]),
            (NoteKind::Action, "Ada: send it.", vec![budget]),
        ]
    );

    // Rewriting replaces every item, and forgets the edit.
    store.edit_note(notes.items[0].id, "Edited").unwrap();
    let codex = Author {
        provider: ProviderKind::Codex,
        model: None,
    };
    store
        .replace_notes(
            id,
            &codex,
            None,
            at(1_200),
            &[note(NoteKind::Decision, "Ship.", &[])],
        )
        .unwrap();
    let notes = store.notes(id).unwrap().unwrap();
    assert_eq!(notes.author, codex);
    assert_eq!(notes.template, None);
    assert!(!notes.edited);
    assert_eq!(notes.items.len(), 1);
    assert_eq!(notes.items[0].text, "Ship.");
}

#[test]
fn editing_a_note_keeps_its_sources_and_blank_text_removes_it() {
    let (_dir, _data, store) = open();
    let id = store.create_meeting(at(1_000)).unwrap();
    let line = store
        .insert_segment(
            id,
            Source::Mic,
            Span::between(secs(0.0), secs(1.0)),
            "Hi",
            &[],
        )
        .unwrap()
        .id;
    let author = Author {
        provider: ProviderKind::Claude,
        model: None,
    };
    store
        .replace_notes(
            id,
            &author,
            None,
            at(1_100),
            &[
                note(NoteKind::Summary, "One.", &[line]),
                note(NoteKind::Summary, "Two.", &[]),
            ],
        )
        .unwrap();
    let items = store.notes(id).unwrap().unwrap().items;
    assert_eq!(store.edit_note(items[0].id, "  One, better. ").unwrap(), id);
    store.edit_note(items[1].id, "   ").unwrap();
    let notes = store.notes(id).unwrap().unwrap();
    assert!(notes.edited);
    assert_eq!(notes.items.len(), 1);
    assert_eq!(notes.items[0].text, "One, better.");
    assert_eq!(notes.items[0].sources, [line]);
    assert!(matches!(
        store.edit_note(items[1].id, "gone"),
        Err(StoreError::NotFound(_))
    ));

    // Notes go with their meeting.
    store.delete_meeting(id).unwrap();
    assert_eq!(store.notes(id).unwrap(), None);
}
