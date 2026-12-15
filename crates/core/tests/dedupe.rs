//! Speaker-bleed dedupe (D16).

use std::time::Duration;

use monday_core::dedupe::duplicates;
use monday_core::meeting::{MeetingId, Segment, SegmentId, Span, Voice};

fn line(id: u64, voice: Voice, a: f64, b: f64, text: &str) -> Segment {
    Segment {
        id: SegmentId::new(id),
        meeting: MeetingId::new(1),
        span: Span::between(Duration::from_secs_f64(a), Duration::from_secs_f64(b)),
        text: text.into(),
        voice,
        dictation: false,
    }
}

fn me(id: u64, a: f64, b: f64, text: &str) -> Segment {
    line(id, Voice::Me, a, b, text)
}

fn remote(id: u64, a: f64, b: f64, text: &str) -> Segment {
    line(id, Voice::Remote(None), a, b, text)
}

#[test]
fn the_mic_hearing_the_speakers_is_dropped() {
    let transcript = [
        remote(1, 10.0, 14.0, "We should ship the release on Friday."),
        me(2, 10.05, 14.1, "we should ship the release on friday"),
    ];
    assert_eq!(duplicates(&transcript), [SegmentId::new(2)]);
}

#[test]
fn small_recognition_differences_still_match() {
    let transcript = [
        remote(1, 0.0, 4.0, "I think we're going to need more time."),
        me(2, 0.0, 4.0, "I think we are going to need more time"),
    ];
    assert_eq!(duplicates(&transcript), [SegmentId::new(2)]);
}

#[test]
fn chunks_cut_differently_on_each_track_still_match() {
    let transcript = [
        remote(1, 0.0, 3.0, "The numbers look good."),
        remote(3, 3.2, 6.0, "Revenue is up this quarter."),
        me(2, 1.5, 5.5, "look good revenue is up this"),
    ];
    assert_eq!(duplicates(&transcript), [SegmentId::new(2)]);
}

#[test]
fn talking_over_someone_is_kept() {
    let transcript = [
        remote(1, 0.0, 4.0, "So the plan for next week is"),
        me(2, 1.0, 3.0, "Sorry, can I jump in here?"),
    ];
    assert_eq!(duplicates(&transcript), []);
}

#[test]
fn the_same_words_at_another_time_are_kept() {
    let transcript = [
        remote(1, 0.0, 2.0, "Sounds good to me."),
        me(2, 30.0, 32.0, "Sounds good to me."),
    ];
    assert_eq!(duplicates(&transcript), []);
}

#[test]
fn own_words_mixed_with_some_bleed_are_kept() {
    let transcript = [
        remote(1, 0.0, 3.0, "Any questions?"),
        me(
            2,
            0.5,
            6.0,
            "questions yes I wanted to ask about the budget for travel",
        ),
    ];
    assert_eq!(duplicates(&transcript), []);
}
