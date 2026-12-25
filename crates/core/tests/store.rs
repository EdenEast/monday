//! Store round trips, observed through its public API.

use std::num::{NonZeroU16, NonZeroU32};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use monday_core::data_dir::DataDir;
use monday_core::meeting::{
    MeetingId, MeetingState, Pause, SegmentId, Source, Span, SpeakerId, Track, Voice, Word,
};
use monday_core::notes::{Author, NewNote, ProviderKind, Section, TemplateId};
use monday_core::search::Query;
use monday_core::store::{Place, Processed, Relabel, Store, StoreError, join_words};
use monday_core::word_list::{NewRule, RuleKind};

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
fn meeting_lifecycle_reopen_and_newest_first_listing() {
    let (_dir, data, store) = open();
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

    // Reopening keeps data and does not rerun migrations.
    drop(store);
    let store = Store::open(&data).unwrap();
    assert_eq!(store.meetings().unwrap().len(), 1);
    assert!(store.meeting(id).unwrap().is_some());

    // Meetings are listed newest first.
    let newer = store.create_meeting(at(2_000)).unwrap();
    let ids: Vec<_> = store.meetings().unwrap().iter().map(|m| m.id).collect();
    assert_eq!(ids, [newer, id]);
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

/// Each meeting the search finds, with what its hits point to.
fn search(store: &Store, query: &str) -> Vec<(MeetingId, Vec<Place>)> {
    store
        .find(&Query::parse(query), 50)
        .unwrap()
        .into_iter()
        .map(|found| (found.meeting, found.hits.iter().map(|h| h.place).collect()))
        .collect()
}

fn line(segment: &monday_core::meeting::Segment) -> Place {
    Place::Line {
        segment: segment.id,
        start: segment.span.start,
    }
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

    let found = store.find(&Query::parse("budg approved"), 10).unwrap();
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].meeting, one);
    assert_eq!(found[0].hits[0].place, line(&budget));
    let snippet = &found[0].hits[0].snippet;
    assert!(snippet.contains("[budget]"), "{snippet}");

    assert_eq!(search(&store, "dinner"), []);
    // Nothing to find and nothing to filter: every meeting, newest first.
    assert_eq!(search(&store, "\""), [(two, vec![]), (one, vec![])]);
}

#[test]
fn a_phrase_matches_whole_words_in_order() {
    let (_dir, _data, store) = open();
    let id = store.create_meeting(at(1)).unwrap();
    let span = Span::between(secs(0.0), secs(1.0));
    let said = store
        .insert_segment(id, Source::Mic, span, "Plan for next quarter now.", &[])
        .unwrap();
    assert_eq!(
        search(&store, "\"next quarter\""),
        [(id, vec![line(&said)])]
    );
    assert_eq!(search(&store, "\"quarter next\""), []);
    assert_eq!(search(&store, "\"next quart\""), []);
    assert_eq!(search(&store, "\"next\" quart"), [(id, vec![line(&said)])]);
}

#[test]
fn search_finds_titles_first_then_lines_and_notes() {
    let (_dir, _data, store) = open();
    let titled = store.create_meeting(at(1)).unwrap();
    store
        .rename_meeting(titled, Some("Roadmap review"))
        .unwrap();
    let noted = store.create_meeting(at(2)).unwrap();
    let span = Span::between(secs(0.0), secs(1.0));
    let said = store
        .insert_segment(noted, Source::Mic, span, "We looked at the roadmap.", &[])
        .unwrap();
    let author = Author {
        provider: ProviderKind::Ollama,
        model: None,
    };
    let written = [
        note(summary(), "Nothing new.", &[]),
        note(decision(), "Keep the roadmap.", &[said.id]),
    ];
    store
        .replace_notes(noted, &author, None, at(3), &written)
        .unwrap();
    let items = store.notes(noted).unwrap().unwrap().items;
    let decision = items[1].id;

    assert_eq!(
        search(&store, "roadmap"),
        [
            (titled, vec![]),
            (noted, vec![line(&said), Place::Note(decision)])
        ]
    );
    let found = store.find(&Query::parse("keep"), 10).unwrap();
    assert_eq!(found[0].hits[0].snippet, "[Keep] the roadmap.");

    // Edits and removals reach the index.
    store.edit_note(decision, "Drop it.").unwrap();
    assert_eq!(search(&store, "keep"), []);
    assert_eq!(
        search(&store, "drop"),
        [(noted, vec![Place::Note(decision)])]
    );
    store
        .replace_notes(noted, &author, None, at(4), &[])
        .unwrap();
    assert_eq!(search(&store, "drop"), []);
}

#[test]
fn search_filters_by_tag_date_and_speaker() {
    let (_dir, _data, store) = open();
    // Midday on 2026-03-10 and 2026-04-10, UTC: that day or the next in any
    // time zone.
    let march = store.create_meeting(at(1_773_144_000)).unwrap();
    let april = store.create_meeting(at(1_775_822_400)).unwrap();
    let span = |s: f64| Span::between(secs(s), secs(s + 1.0));
    let mine = store
        .insert_segment(march, Source::Mic, span(0.0), "Budget first.", &[])
        .unwrap();
    let theirs = store
        .insert_segment(march, Source::System, span(2.0), "Budget second.", &[])
        .unwrap();
    let april_line = store
        .insert_segment(april, Source::Mic, span(0.0), "Budget again.", &[])
        .unwrap();
    let processed = Processed {
        relabels: vec![Relabel::Whole {
            segment: theirs.id,
            speaker: ordinal(1),
        }],
        duplicates: vec![],
    };
    store
        .finish_processing(march, &processed, at(1_773_147_600))
        .unwrap();
    let ada = store.speakers(march).unwrap()[0].id;
    store.rename_speaker(ada, Some("Ada Lovelace")).unwrap();
    let theirs = Place::Line {
        segment: theirs.id,
        start: secs(2.0),
    };
    store.tag_meeting(march, "Acme").unwrap();
    store.tag_meeting(april, "acme").unwrap();
    store.tag_meeting(april, "Hiring").unwrap();

    assert_eq!(search(&store, "tag:hiring"), [(april, vec![])]);
    assert_eq!(
        search(&store, "budget tag:ACME tag:\"hiring\""),
        [(april, vec![line(&april_line)])]
    );
    assert_eq!(
        search(&store, "tag:acme"),
        [(april, vec![]), (march, vec![])]
    );
    assert_eq!(search(&store, "tag:nobody"), []);

    assert_eq!(search(&store, "to:2026-03"), [(march, vec![])]);
    assert_eq!(search(&store, "from:2026-04-10 to:2026"), [(april, vec![])]);
    assert_eq!(search(&store, "from:2026-03-12 to:2026-04-08"), []);

    assert_eq!(
        search(&store, "budget speaker:lovelace"),
        [(march, vec![theirs])]
    );
    assert_eq!(search(&store, "speaker:\"ada l\""), [(march, vec![])]);
    let mut mine_only = search(&store, "budget speaker:You");
    mine_only.sort_by_key(|(meeting, _)| meeting.get());
    assert_eq!(
        mine_only,
        [(march, vec![line(&mine)]), (april, vec![line(&april_line)])]
    );
    // "me" is the microphone, not a name that contains it.
    store.rename_speaker(ada, Some("James")).unwrap();
    let mut mine_only = search(&store, "budget speaker:me");
    mine_only.sort_by_key(|(meeting, _)| meeting.get());
    assert_eq!(
        mine_only,
        [(march, vec![line(&mine)]), (april, vec![line(&april_line)])]
    );
    assert_eq!(search(&store, "speaker:jam"), [(march, vec![])]);
    // Before it was named, a speaker is "Speaker N".
    store.rename_speaker(ada, None).unwrap();
    assert_eq!(search(&store, "speaker:\"speaker 1\""), [(march, vec![])]);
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
    let found = search(&store, "bravo");
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].1.len(), 1);
    assert_ne!(found[0].1[0], line(&segment));

    store.delete_meeting(id).unwrap();
    assert_eq!(search(&store, "bravo"), []);
}

#[test]
fn tags_ignore_case_and_go_with_their_meeting() {
    let (_dir, _data, store) = open();
    let one = store.create_meeting(at(1)).unwrap();
    let two = store.create_meeting(at(2)).unwrap();
    store.tag_meeting(one, "  Acme ").unwrap();
    store.tag_meeting(two, "ACME").unwrap();
    store.tag_meeting(two, "acme").unwrap();
    store.tag_meeting(two, "beta").unwrap();
    assert_eq!(store.meeting(two).unwrap().unwrap().tags, ["Acme", "beta"]);
    let listed: Vec<_> = store
        .meetings()
        .unwrap()
        .into_iter()
        .map(|m| m.tags)
        .collect();
    assert_eq!(listed, [vec!["Acme", "beta"], vec!["Acme"]]);
    assert_eq!(
        store.tags().unwrap(),
        [("Acme".into(), 2), ("beta".into(), 1)]
    );

    store.untag_meeting(two, "ACME").unwrap();
    store.untag_meeting(two, "never").unwrap();
    assert_eq!(store.meeting_tags(two).unwrap(), ["beta"]);
    assert!(matches!(
        store.tag_meeting(one, "  "),
        Err(StoreError::Invalid(_))
    ));
    let gone = MeetingId::new(99);
    assert!(matches!(
        store.tag_meeting(gone, "x"),
        Err(StoreError::NotFound(_))
    ));
    assert!(matches!(
        store.untag_meeting(gone, "x"),
        Err(StoreError::NotFound(_))
    ));

    store.delete_meeting(two).unwrap();
    assert_eq!(store.tags().unwrap(), [("Acme".into(), 1)]);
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

fn summary() -> Section {
    Section::new("Summary", false)
}

fn decision() -> Section {
    Section::new("Decisions", false)
}

fn action() -> Section {
    Section::new("Action items", true)
}

fn note(section: Section, text: &str, sources: &[SegmentId]) -> NewNote {
    NewNote {
        section,
        text: text.into(),
        sources: sources.to_vec(),
    }
}

#[test]
fn notes_round_trip_in_their_sections_and_are_replaced_whole() {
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
    // Kept in the order given, which is the template's.
    store
        .replace_notes(
            id,
            &author,
            Some(TemplateId::Own(7)),
            at(1_100),
            &[
                note(action(), "Ada: send it.", &[budget]),
                note(summary(), "They met.", &[budget, hello]),
                note(summary(), "Budget is fine.", &[]),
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
        .map(|n| (n.section.clone(), n.text.as_str(), n.sources.clone()))
        .collect();
    assert_eq!(
        items,
        [
            (action(), "Ada: send it.", vec![budget]),
            (summary(), "They met.", vec![hello, budget]),
            (summary(), "Budget is fine.", vec![]),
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
            &[note(decision(), "Ship.", &[])],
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
                note(summary(), "One.", &[line]),
                note(summary(), "Two.", &[]),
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

#[test]
fn an_edited_line_keeps_its_text_through_the_word_list() {
    let (_dir, _data, store) = open();
    let meeting = store.create_meeting(at(1)).unwrap();
    let span = Span::between(secs(1.0), secs(2.0));
    let heard = store
        .insert_segment(
            meeting,
            Source::Mic,
            span,
            "ship the cube ernetes change",
            &[],
        )
        .unwrap();

    // Not while the meeting records: processing may still split the line.
    assert!(matches!(
        store.edit_segment(heard.id, "Ship it."),
        Err(StoreError::Invalid(_))
    ));
    store
        .finish_processing(meeting, &Processed::default(), at(10))
        .unwrap();
    assert!(matches!(
        store.edit_segment(heard.id, "   "),
        Err(StoreError::Invalid(_))
    ));
    assert_eq!(
        store
            .edit_segment(heard.id, "  Ship the Kubernetes change today. ")
            .unwrap(),
        meeting
    );
    let edited = &store.transcript(meeting).unwrap()[0];
    assert_eq!(
        (edited.id, edited.text.as_str()),
        (heard.id, "Ship the Kubernetes change today.")
    );
    // Search finds the new words.
    assert_eq!(search(&store, "today"), [(meeting, vec![line(edited)])]);

    // A new rule for what the model heard leaves the edit alone.
    store
        .add_word_rule(&NewRule {
            kind: RuleKind::Fix,
            heard: vec!["cube ernetes".into()],
            write: "K8s".into(),
        })
        .unwrap();
    assert_eq!(store.stale_lines(meeting).unwrap(), 0);
    assert_eq!(store.refix(None).unwrap(), 0);
    assert_eq!(
        store
            .find_heard(&["cube ernetes".into()], 10)
            .unwrap()
            .matches,
        0
    );
    assert_eq!(
        store.transcript(meeting).unwrap()[0].text,
        "Ship the Kubernetes change today."
    );
}

#[test]
fn speakers_found_again_keep_names_where_matched() {
    let (_dir, _data, store) = open();
    let (id, segments) = labelled_meeting(&store);
    let old = store.speakers(id).unwrap();
    store.rename_speaker(old[0].id, Some("Ana")).unwrap();

    // Both lines are now heard as one voice, matched to Ana; a third voice
    // the old speakers never had takes no line here.
    let relabels = [
        Relabel::Whole {
            segment: segments[0].id,
            speaker: ordinal(7),
        },
        Relabel::Whole {
            segment: segments[1].id,
            speaker: ordinal(7),
        },
    ];
    store
        .relabel_lines(id, &relabels, &[(NonZeroU32::new(7).unwrap(), old[0].id)])
        .unwrap();
    let speakers = store.speakers(id).unwrap();
    assert_eq!(speakers.len(), 1, "the speaker left without lines is gone");
    assert_eq!(
        (speakers[0].id, speakers[0].name.as_deref()),
        (old[0].id, Some("Ana"))
    );

    // A voice matched to nobody becomes a new speaker after the others.
    store
        .relabel_lines(
            id,
            &[Relabel::Whole {
                segment: segments[1].id,
                speaker: ordinal(1),
            }],
            &[],
        )
        .unwrap();
    let speakers = store.speakers(id).unwrap();
    assert_eq!(speakers.len(), 2);
    assert_eq!(speakers[1].ordinal.get(), 2);
    assert_eq!(speakers[1].name, None);

    // Only a ready meeting.
    let recording = store.create_meeting(at(5)).unwrap();
    assert!(matches!(
        store.relabel_lines(recording, &[], &[]),
        Err(StoreError::Invalid(_))
    ));
}

/// A ready meeting at `started` with these lines, each a speaker ordinal
/// (0 for the mic) and its text, one second apart. Returns the meeting, its
/// segments in order, and its speakers by ordinal.
fn spoken(
    store: &Store,
    started: u64,
    lines: &[(u32, &str)],
) -> (MeetingId, Vec<SegmentId>, Vec<SpeakerId>) {
    let meeting = store.create_meeting(at(started)).unwrap();
    let mut segments = Vec::new();
    let mut relabels = Vec::new();
    for (i, &(who, text)) in (0u32..).zip(lines) {
        let span = Span::between(secs(f64::from(i)), secs(f64::from(i) + 0.5));
        let source = if who == 0 {
            Source::Mic
        } else {
            Source::System
        };
        let segment = store
            .insert_segment(meeting, source, span, text, &[])
            .unwrap();
        if who > 0 {
            relabels.push(Relabel::Whole {
                segment: segment.id,
                speaker: ordinal(who),
            });
        }
        segments.push(segment.id);
    }
    let processed = Processed {
        relabels,
        duplicates: vec![],
    };
    store
        .finish_processing(meeting, &processed, at(started + 60))
        .unwrap();
    let speakers = store
        .speakers(meeting)
        .unwrap()
        .iter()
        .map(|s| s.id)
        .collect();
    (meeting, segments, speakers)
}

#[test]
fn people_are_labels_matched_without_capitals_or_spaces() {
    let (_dir, _data, store) = open();
    let (older, _, old) = spoken(&store, 1_000, &[(1, "Hello."), (2, "Hi."), (3, "Hey.")]);
    let (newer, _, new) = spoken(&store, 2_000, &[(1, "Morning."), (2, "Yes.")]);
    store.rename_speaker(old[0], Some("priya  shah")).unwrap();
    store.rename_speaker(old[1], Some("Priya S.")).unwrap();
    store.rename_speaker(new[0], Some("Priya Shah")).unwrap();

    let people = store.people().unwrap();
    let names: Vec<_> = people
        .everyone
        .iter()
        .map(|p| (p.name.as_str(), p.meetings, p.last))
        .collect();
    // Named as typed in the newest meeting; "Speaker N" is never a person.
    assert_eq!(
        names,
        [("Priya S.", 1, at(1_000)), ("Priya Shah", 2, at(2_000))]
    );
    assert_eq!(people.similar.len(), 1);
    assert_eq!(people.similar[0].from, "Priya S.");
    assert_eq!(people.similar[0].into, "Priya Shah");
    // Speaker 3 in the older meeting and speaker 2 in the newer one.
    assert_eq!(people.unnamed, 2);
    assert_eq!(people.unnamed_meetings, [newer, older]);
}

#[test]
fn a_person_has_their_lines_newest_meeting_first_with_the_line_before() {
    let (_dir, _data, store) = open();
    let (older, old_lines, old) = spoken(
        &store,
        1_000,
        &[
            (0, "Where are we?"),
            (1, "On the emulator."),
            (1, "Not a phone yet."),
            (2, "Okay."),
        ],
    );
    let (newer, new_lines, new) = spoken(&store, 2_000, &[(1, "Morning.")]);
    store.rename_speaker(old[0], Some("Priya Shah")).unwrap();
    store.rename_speaker(new[0], Some("PRIYA SHAH")).unwrap();

    let meetings = store.person("priya shah").unwrap();
    let ids: Vec<_> = meetings.iter().map(|m| m.meeting.id).collect();
    assert_eq!(ids, [newer, older]);
    assert_eq!(meetings[0].lines.len(), 1);
    assert_eq!(meetings[0].lines[0].segment.id, new_lines[0]);
    assert_eq!(meetings[0].lines[0].before, None);

    let lines = &meetings[1].lines;
    let said: Vec<_> = lines.iter().map(|l| l.segment.id).collect();
    assert_eq!(said, [old_lines[1], old_lines[2]]);
    // The line before is someone else's, so a run of theirs adds nothing.
    assert_eq!(lines[0].before.as_ref().map(|b| b.id), Some(old_lines[0]));
    assert_eq!(lines[0].before.as_ref().map(|b| b.voice), Some(Voice::Me));
    assert_eq!(lines[1].before, None);

    assert!(store.person("Priya").unwrap().is_empty());
}

#[test]
fn a_person_has_the_actions_that_name_them() {
    let (_dir, _data, store) = open();
    let (meeting, lines, speakers) = spoken(
        &store,
        1_000,
        &[
            (1, "I'll own the labels."),
            (2, "Fine."),
            (1, "By the twentieth."),
        ],
    );
    store
        .rename_speaker(speakers[0], Some("Priya Shah"))
        .unwrap();
    store
        .rename_speaker(speakers[1], Some("Tom Ellis"))
        .unwrap();
    let author = Author {
        provider: ProviderKind::Ollama,
        model: None,
    };
    let written = [
        note(action(), "Priya to build labels.", &[lines[2], lines[0]]),
        note(action(), "Priya Shah sends the build.", &[]),
        note(action(), "I'll send it.", &[lines[0]]),
        note(action(), "Tom reviews it.", &[]),
        note(decision(), "Priya owns labels.", &[]),
    ];
    store
        .replace_notes(meeting, &author, None, at(2_000), &written)
        .unwrap();

    let actions: Vec<_> = store.person("Priya Shah").unwrap()[0]
        .actions
        .iter()
        .map(|a| (a.text.clone(), a.at))
        .collect();
    assert_eq!(
        actions,
        [
            ("Priya to build labels.".to_owned(), Some(secs(0.0))),
            ("Priya Shah sends the build.".to_owned(), None),
        ]
    );

    // With two Priyas in the meeting, the first name alone is no one's.
    store
        .rename_speaker(speakers[1], Some("Priya Rao"))
        .unwrap();
    let actions: Vec<_> = store.person("Priya Shah").unwrap()[0]
        .actions
        .iter()
        .map(|a| a.text.clone())
        .collect();
    assert_eq!(actions, ["Priya Shah sends the build."]);
}

#[test]
fn rename_speakers_renames_across_meetings_and_can_be_undone() {
    let (_dir, _data, store) = open();
    let (first, _, a) = spoken(&store, 1_000, &[(1, "One.")]);
    let (second, _, b) = spoken(&store, 2_000, &[(1, "Two.")]);
    store.rename_speaker(a[0], Some("Priya S.")).unwrap();
    store.rename_speaker(b[0], Some("priya s.")).unwrap();

    let renamed = store
        .rename_speakers(&[
            (a[0], Some("Priya Shah".into())),
            (b[0], Some("Priya Shah".into())),
        ])
        .unwrap();
    assert_eq!(renamed, [first, second]);
    assert_eq!(store.person("Priya Shah").unwrap().len(), 2);
    assert!(store.person("Priya S.").unwrap().is_empty());

    store
        .rename_speakers(&[
            (a[0], Some("Priya S.".into())),
            (b[0], Some("priya s.".into())),
        ])
        .unwrap();
    let names: Vec<_> = [first, second]
        .iter()
        .map(|&m| store.speakers(m).unwrap()[0].name.clone())
        .collect();
    assert_eq!(
        names,
        [Some("Priya S.".to_owned()), Some("priya s.".to_owned())]
    );
}

#[test]
fn rename_meeting_if_untitled_sets_once_and_keeps_manual_title() {
    let (_dir, _data, store) = open();
    let id = store.create_meeting(at(1)).unwrap();

    assert!(
        store
            .rename_meeting_if_untitled(id, "Weekly Standup")
            .unwrap()
    );
    assert_eq!(
        store.meeting(id).unwrap().unwrap().title.as_deref(),
        Some("Weekly Standup")
    );

    // Second call does not overwrite an existing title.
    assert!(!store.rename_meeting_if_untitled(id, "Other Title").unwrap());
    assert_eq!(
        store.meeting(id).unwrap().unwrap().title.as_deref(),
        Some("Weekly Standup")
    );
}

#[test]
fn my_notes_survive_reopening_and_writing_the_notes_again() {
    let (_dir, data, store) = open();
    let id = store.create_meeting(at(1)).unwrap();
    assert_eq!(store.my_notes(id).unwrap(), "");

    store.set_my_notes(id, "- Ask about launch\n").unwrap();
    store.set_my_notes(id, "- Ask about launch\n").unwrap();
    drop(store);

    let store = Store::open(&data).unwrap();
    assert_eq!(store.my_notes(id).unwrap(), "- Ask about launch\n");

    store.set_my_notes(id, " \n").unwrap();
    assert_eq!(store.my_notes(id).unwrap(), "");
    assert!(store.set_my_notes(MeetingId::new(999), "lost").is_err());
}

#[test]
fn search_finds_my_notes_as_they_change() {
    let (_dir, _data, store) = open();
    let id = store.create_meeting(at(1)).unwrap();
    store.set_my_notes(id, "Ask about the café").unwrap();
    assert_eq!(search(&store, "cafe"), [(id, vec![Place::MyNotes])]);
    assert_eq!(search(&store, "cafe speaker:me"), []);

    store.set_my_notes(id, "Ask about the launch").unwrap();
    assert_eq!(search(&store, "cafe"), []);
    assert_eq!(search(&store, "launch"), [(id, vec![Place::MyNotes])]);

    store.set_my_notes(id, "").unwrap();
    assert_eq!(search(&store, "launch"), []);

    store.set_my_notes(id, "Ask about the launch").unwrap();
    store.delete_meeting(id).unwrap();
    assert_eq!(search(&store, "launch"), []);
}

/// Takes note items back to the three kinds they had before templates
/// declared sections, as those builds left them, and returns the schema
/// version before the sections migration.
fn age_note_sections(conn: &rusqlite::Connection) -> i64 {
    let version: i64 = conn
        .query_row("PRAGMA user_version", [], |row| row.get(0))
        .unwrap();
    conn.pragma_update(None, "foreign_keys", false).unwrap();
    conn.execute_batch(
        "CREATE TABLE note_items_old (
             id         INTEGER PRIMARY KEY,
             meeting_id INTEGER NOT NULL REFERENCES notes(meeting_id) ON DELETE CASCADE,
             kind       TEXT NOT NULL CHECK (kind IN ('summary', 'decision', 'action')),
             position   INTEGER NOT NULL,
             text       TEXT NOT NULL
         ) STRICT;
         INSERT INTO note_items_old (id, meeting_id, kind, position, text)
             SELECT id, meeting_id,
                 CASE WHEN tasks THEN 'action' WHEN heading = 'Decisions' THEN 'decision' ELSE 'summary' END,
                 position, text
             FROM note_items;
         DROP TABLE note_items;
         ALTER TABLE note_items_old RENAME TO note_items;
         CREATE INDEX note_items_by_meeting ON note_items (meeting_id, position);
         CREATE TRIGGER note_items_ai AFTER INSERT ON note_items BEGIN
             INSERT INTO note_items_fts (rowid, text) VALUES (new.id, new.text);
         END;
         CREATE TRIGGER note_items_ad AFTER DELETE ON note_items BEGIN
             INSERT INTO note_items_fts (note_items_fts, rowid, text) VALUES ('delete', old.id, old.text);
         END;
         CREATE TRIGGER note_items_au AFTER UPDATE OF text ON note_items BEGIN
             INSERT INTO note_items_fts (note_items_fts, rowid, text) VALUES ('delete', old.id, old.text);
             INSERT INTO note_items_fts (rowid, text) VALUES (new.id, new.text);
         END;",
    )
    .unwrap();
    conn.pragma_update(None, "user_version", version - 1)
        .unwrap();
    version - 1
}

#[test]
fn an_older_database_keeps_its_notes_as_sections() {
    let (_dir, data, store) = open();
    let id = store.create_meeting(at(1)).unwrap();
    let line = store
        .insert_segment(
            id,
            Source::Mic,
            Span::between(secs(0.0), secs(1.0)),
            "Budget.",
            &[],
        )
        .unwrap()
        .id;
    let author = Author {
        provider: ProviderKind::Ollama,
        model: None,
    };
    store
        .replace_notes(
            id,
            &author,
            None,
            at(2),
            &[
                note(summary(), "The budget is fine.", &[line]),
                // Checkboxes a model wrote, which the migration drops.
                note(decision(), "[x] Ship on Friday.", &[]),
                note(action(), "[ ] Ada: send the budget.", &[line]),
            ],
        )
        .unwrap();
    drop(store);
    let old = rusqlite::Connection::open(data.database()).unwrap();
    age_note_sections(&old);
    drop(old);

    let store = Store::open(&data).unwrap();
    let kept = store.notes(id).unwrap().unwrap();
    let items: Vec<_> = kept
        .items
        .iter()
        .map(|n| (n.section.clone(), n.text.as_str(), n.sources.clone()))
        .collect();
    assert_eq!(
        items,
        [
            (summary(), "The budget is fine.", vec![line]),
            (decision(), "Ship on Friday.", vec![]),
            (action(), "Ada: send the budget.", vec![line]),
        ]
    );
    // Still searchable, and an edit is still indexed.
    let found = |query| -> Vec<MeetingId> {
        search(&store, query)
            .into_iter()
            .map(|(meeting, _)| meeting)
            .collect()
    };
    assert_eq!(found("friday"), [id]);
    store
        .edit_note(kept.items[1].id, "Ship on Monday.")
        .unwrap();
    assert_eq!(found("friday"), []);
    assert_eq!(found("monday"), [id]);
    // Deleting the meeting still takes its items and sources.
    store.delete_meeting(id).unwrap();
    drop(store);
    let conn = rusqlite::Connection::open(data.database()).unwrap();
    let left: i64 = conn
        .query_row(
            "SELECT (SELECT count(*) FROM note_items) + (SELECT count(*) FROM note_sources)",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(left, 0);
}

/// Takes a database back to the schema before my notes (`typed` false) or
/// before searching them (`typed` true), as those builds left it. The notes
/// table keeps its newer form, which rebuilding it again leaves as it is.
fn age_database(data: &DataDir, typed: bool) {
    let conn = rusqlite::Connection::open(data.database()).unwrap();
    let version = age_note_sections(&conn);
    // Undo the migrations after the my notes ones first: the voice model
    // columns. The notes rebuild between them runs again harmlessly.
    conn.execute_batch(
        "ALTER TABLE meetings DROP COLUMN speech_model;
         ALTER TABLE meetings DROP COLUMN transcribed_again_at_ms;
         DROP TABLE moments;
         DROP TRIGGER my_notes_ai; DROP TRIGGER my_notes_ad; DROP TRIGGER my_notes_au;
         DROP TABLE my_notes_fts;",
    )
    .unwrap();
    if !typed {
        conn.execute_batch("ALTER TABLE meetings DROP COLUMN my_notes;")
            .unwrap();
    }
    conn.pragma_update(None, "user_version", version - if typed { 4 } else { 5 })
        .unwrap();
}

/// Takes the notes table back to the CHECK that refused Gemini, as those
/// builds left it. The voice model columns came later, so they go too.
fn age_notes(data: &DataDir) {
    let conn = rusqlite::Connection::open(data.database()).unwrap();
    let version = age_note_sections(&conn);
    conn.pragma_update(None, "foreign_keys", false).unwrap();
    conn.execute_batch(
        "CREATE TABLE notes_old (
             meeting_id    INTEGER PRIMARY KEY REFERENCES meetings(id) ON DELETE CASCADE,
             provider      TEXT NOT NULL CHECK (provider IN ('ollama', 'claude', 'codex')),
             model         TEXT,
             written_at_ms INTEGER NOT NULL,
             edited        INTEGER NOT NULL DEFAULT 0 CHECK (edited IN (0, 1)),
             template      TEXT
         ) STRICT;
         INSERT INTO notes_old SELECT * FROM notes;
         DROP TABLE notes;
         ALTER TABLE notes_old RENAME TO notes;
         ALTER TABLE meetings DROP COLUMN speech_model;
         ALTER TABLE meetings DROP COLUMN transcribed_again_at_ms;",
    )
    .unwrap();
    conn.pragma_update(None, "user_version", version - 2)
        .unwrap();
}

#[test]
fn an_older_database_keeps_its_notes_and_takes_gemini_ones() {
    let (_dir, data, store) = open();
    let id = store.create_meeting(at(1)).unwrap();
    let line = store
        .insert_segment(
            id,
            Source::Mic,
            Span::between(secs(0.0), secs(1.0)),
            "Budget.",
            &[],
        )
        .unwrap()
        .id;
    let ollama = Author {
        provider: ProviderKind::Ollama,
        model: Some("qwen3.5:2b".into()),
    };
    store
        .replace_notes(
            id,
            &ollama,
            Some(TemplateId::Own(7)),
            at(2),
            &[note(summary(), "Budget is fine.", &[line])],
        )
        .unwrap();
    store
        .edit_note(store.notes(id).unwrap().unwrap().items[0].id, "Edited")
        .unwrap();
    drop(store);
    age_notes(&data);
    let old = rusqlite::Connection::open(data.database()).unwrap();
    assert!(
        old.execute("UPDATE notes SET provider = 'gemini'", [])
            .is_err(),
        "the old schema refuses Gemini"
    );
    drop(old);

    let store = Store::open(&data).unwrap();
    let kept = store.notes(id).unwrap().unwrap();
    assert_eq!(kept.author, ollama);
    assert_eq!(kept.template, Some(TemplateId::Own(7)));
    assert!(kept.edited);
    assert_eq!(kept.items.len(), 1);
    assert_eq!(kept.items[0].text, "Edited");
    assert_eq!(kept.items[0].sources, [line]);

    let gemini = Author {
        provider: ProviderKind::Gemini,
        model: Some("gemini-helium-low".into()),
    };
    store
        .replace_notes(
            id,
            &gemini,
            None,
            at(3),
            &[note(decision(), "Ship.", &[line])],
        )
        .unwrap();
    assert_eq!(store.notes(id).unwrap().unwrap().author, gemini);
    // Foreign keys still hold after the rebuild: deleting the meeting takes
    // its notes, items and sources with it.
    store.delete_meeting(id).unwrap();
    assert!(store.notes(id).unwrap().is_none());
    drop(store);
    let conn = rusqlite::Connection::open(data.database()).unwrap();
    let items: i64 = conn
        .query_row("SELECT count(*) FROM note_items", [], |row| row.get(0))
        .unwrap();
    assert_eq!(items, 0);
}

#[test]
fn an_older_database_gains_my_notes_and_keeps_its_meetings() {
    for typed in [false, true] {
        let (_dir, data, store) = open();
        let id = store.create_meeting(at(1)).unwrap();
        store.rename_meeting(id, Some("Standup")).unwrap();
        store
            .insert_segment(
                id,
                Source::Mic,
                Span::between(secs(0.0), secs(1.0)),
                "Budget.",
                &[],
            )
            .unwrap();
        if typed {
            store.set_my_notes(id, "Ask about launch").unwrap();
        }
        drop(store);
        age_database(&data, typed);

        let store = Store::open(&data).unwrap();
        let meeting = store.meeting(id).unwrap().unwrap();
        assert_eq!(meeting.title.as_deref(), Some("Standup"));
        assert_eq!(store.transcript(id).unwrap().len(), 1);
        assert_eq!(search(&store, "budget").len(), 1);
        assert_eq!(search(&store, "launch").len(), usize::from(typed));

        store.set_my_notes(id, "Ask about hiring").unwrap();
        assert_eq!(search(&store, "hiring"), [(id, vec![Place::MyNotes])]);
        assert_eq!(search(&store, "launch"), []);
    }
}

#[test]
fn a_database_from_a_newer_monday_is_refused_and_left_alone() {
    let (_dir, data, store) = open();
    store.create_meeting(at(1)).unwrap();
    drop(store);
    let conn = rusqlite::Connection::open(data.database()).unwrap();
    conn.pragma_update(None, "user_version", 10_000).unwrap();
    assert!(matches!(Store::open(&data), Err(StoreError::Invalid(_))));
    let (version, meetings): (i64, i64) = conn
        .query_row(
            "SELECT (SELECT user_version FROM pragma_user_version), count(*) FROM meetings",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    assert_eq!((version, meetings), (10_000, 1));
}

#[test]
fn moments_are_stored_ordered_and_deleted() {
    let (_dir, _data, store) = open();
    let meeting = store.create_meeting(at(1)).unwrap();
    assert!(store.moments(meeting).unwrap().is_empty());

    let late = store.add_moment(meeting, secs(45.5)).unwrap();
    let early = store.add_moment(meeting, secs(12.0)).unwrap();
    let dup = store.add_moment(meeting, secs(12.0)).unwrap();
    assert_eq!(store.moments(meeting).unwrap(), [early, dup, late]);

    assert_eq!(store.delete_moment(dup.id).unwrap(), meeting);
    assert_eq!(store.moments(meeting).unwrap(), [early, late]);
    assert!(matches!(
        store.delete_moment(dup.id),
        Err(StoreError::NotFound("moment"))
    ));

    store.delete_meeting(meeting).unwrap();
    assert!(store.moments(meeting).unwrap().is_empty());
    assert!(matches!(
        store.add_moment(meeting, secs(5.0)),
        Err(StoreError::NotFound("meeting"))
    ));
}

#[test]
fn words_are_joined_as_their_language_is_written() {
    let joined = |texts: &[&str]| {
        let words: Vec<Word> = texts.iter().map(|text| word(text, 0.0, 1.0)).collect();
        join_words(&words)
    };
    assert_eq!(joined(&["Hello,", "world."]), "Hello, world.");
    assert_eq!(joined(&["今日", "は", "晴れ。"]), "今日は晴れ。");
    assert_eq!(joined(&["用", "Monday", "开会"]), "用 Monday 开会");
}
