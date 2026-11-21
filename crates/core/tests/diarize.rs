//! Attaching diarized speakers to transcript segments.

use std::num::NonZeroU32;
use std::time::Duration;

use monday_core::diarize::{Turn, attach, merge_turns};
use monday_core::meeting::{SegmentId, Span, Word};
use monday_core::store::{Relabel, WordedSegment};

fn span(a: f64, b: f64) -> Span {
    Span::between(Duration::from_secs_f64(a), Duration::from_secs_f64(b))
}

fn turn(speaker: u32, a: f64, b: f64) -> Turn {
    Turn {
        speaker: NonZeroU32::new(speaker).unwrap(),
        span: span(a, b),
    }
}

fn word(text: &str, a: f64, b: f64) -> Word {
    Word {
        text: text.into(),
        span: span(a, b),
    }
}

fn segment(id: u64, words: Vec<Word>) -> WordedSegment {
    let text = words
        .iter()
        .map(|w| w.text.as_str())
        .collect::<Vec<_>>()
        .join(" ");
    WordedSegment {
        id: SegmentId::new(id),
        span: span(
            words[0].span.start.as_secs_f64(),
            words.last().unwrap().span.end().as_secs_f64(),
        ),
        text,
        words,
    }
}

fn speaker(n: u32) -> Option<NonZeroU32> {
    NonZeroU32::new(n)
}

#[test]
fn a_segment_inside_one_turn_keeps_its_text_and_gets_that_speaker() {
    let segments = [segment(
        1,
        vec![word("Hi", 1.0, 1.3), word("all.", 1.3, 1.6)],
    )];
    let relabels = attach(&segments, &[turn(5, 0.5, 2.0)]);
    assert_eq!(
        relabels,
        [Relabel::Whole {
            segment: SegmentId::new(1),
            speaker: speaker(1)
        }]
    );
}

#[test]
fn speakers_are_numbered_by_first_appearance() {
    let segments = [
        segment(1, vec![word("First.", 0.0, 0.5)]),
        segment(2, vec![word("Second.", 1.0, 1.5)]),
        segment(3, vec![word("Again.", 2.0, 2.5)]),
    ];
    // The diarizer calls the first voice 3 and the second 1.
    let turns = [turn(3, 0.0, 0.6), turn(1, 0.9, 1.6), turn(3, 1.9, 2.6)];
    let speakers: Vec<_> = attach(&segments, &turns)
        .into_iter()
        .map(|r| match r {
            Relabel::Whole { speaker, .. } => speaker,
            Relabel::Split { .. } => panic!("no split expected"),
        })
        .collect();
    assert_eq!(speakers, [speaker(1), speaker(2), speaker(1)]);
}

#[test]
fn a_segment_spanning_a_speaker_change_is_split_at_the_word() {
    let words = vec![
        word("Is", 0.0, 0.2),
        word("it?", 0.2, 0.5),
        word("Yes,", 0.9, 1.2),
        word("it", 1.2, 1.3),
        word("is.", 1.3, 1.6),
    ];
    let segments = [segment(7, words.clone())];
    let turns = [turn(1, 0.0, 0.6), turn(2, 0.8, 1.7)];
    assert_eq!(
        attach(&segments, &turns),
        [Relabel::Split {
            segment: SegmentId::new(7),
            pieces: vec![
                (speaker(1), words[..2].to_vec()),
                (speaker(2), words[2..].to_vec()),
            ],
        }]
    );
}

#[test]
fn a_word_between_turns_follows_its_neighbours() {
    // "um" falls in a gap Sortformer left; it must not start a new piece.
    let words = vec![
        word("So", 0.0, 0.3),
        word("um", 0.7, 0.9),
        word("yes.", 1.3, 1.6),
    ];
    let segments = [segment(1, words)];
    let relabels = attach(&segments, &[turn(1, 0.0, 0.4), turn(1, 1.2, 1.7)]);
    assert!(matches!(relabels[0], Relabel::Whole { speaker: s, .. } if s == speaker(1)));
}

#[test]
fn a_segment_far_from_any_turn_has_no_speaker() {
    let segments = [segment(1, vec![word("Hello.", 10.0, 10.5)])];
    let relabels = attach(&segments, &[turn(1, 0.0, 2.0)]);
    assert_eq!(
        relabels,
        [Relabel::Whole {
            segment: SegmentId::new(1),
            speaker: None
        }]
    );
}

#[test]
fn turns_cut_at_window_edges_are_joined() {
    let merged = merge_turns(vec![
        turn(1, 0.0, 1.12),
        turn(2, 0.5, 0.9),
        turn(1, 1.12, 2.0),
        turn(1, 3.0, 4.0),
    ]);
    assert_eq!(
        merged,
        [turn(1, 0.0, 2.0), turn(2, 0.5, 0.9), turn(1, 3.0, 4.0)]
    );
}
