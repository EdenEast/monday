//! Speaker bleed (D16). With speakers instead of headphones, the mic also
//! hears the remote voices, so their words can appear twice: once from the
//! system track and once as "Me".
//!
//! A mic segment is dropped when it overlaps system speech in time and its
//! words closely match what the system track said around then. The words
//! survive in the system segment, so nothing is lost. A mic segment that
//! mixes the user's own words with some bleed does not match closely and is
//! kept.

use std::time::Duration;

use crate::meeting::{Segment, SegmentId, Span, Voice};

/// System segments this close in time are compared, to allow for chunks
/// cut at different places on the two tracks.
const WINDOW: Duration = Duration::from_secs(1);
/// At least this share of the mic segment must overlap system speech.
const MIN_TIME_OVERLAP: f64 = 0.5;
/// At least this share of the mic words must appear, in order, in the
/// nearby system words.
const MIN_WORD_MATCH: f64 = 0.6;

/// The mic segments of `transcript` that repeat remote speech.
pub fn duplicates(transcript: &[Segment]) -> Vec<SegmentId> {
    let system: Vec<&Segment> = transcript
        .iter()
        .filter(|s| matches!(s.voice, Voice::Remote(_)))
        .collect();
    transcript
        .iter()
        .filter(|s| s.voice == Voice::Me && !s.dictation)
        .filter(|mic| is_echo(mic, &system))
        .map(|mic| mic.id)
        .collect()
}

fn is_echo(mic: &Segment, system: &[&Segment]) -> bool {
    let words = normalise(&mic.text);
    if words.is_empty() || mic.span.len.is_zero() {
        return false;
    }
    let near = Span::between(
        mic.span.start.saturating_sub(WINDOW),
        mic.span.end() + WINDOW,
    );
    let nearby: Vec<&&Segment> = system
        .iter()
        .filter(|s| s.span.overlap(near) > Duration::ZERO)
        .collect();
    let overlap: Duration = nearby.iter().map(|s| s.span.overlap(mic.span)).sum();
    if overlap.as_secs_f64() < MIN_TIME_OVERLAP * mic.span.len.as_secs_f64() {
        return false;
    }
    let heard: Vec<String> = nearby.iter().flat_map(|s| normalise(&s.text)).collect();
    #[expect(clippy::cast_precision_loss, reason = "word counts")]
    let matched = common_subsequence(&words, &heard) as f64 / words.len() as f64;
    matched >= MIN_WORD_MATCH
}

/// Lower-case words without punctuation.
fn normalise(text: &str) -> Vec<String> {
    text.split_whitespace()
        .map(|word| {
            word.chars()
                .filter(|c| c.is_alphanumeric() || *c == '\'')
                .flat_map(char::to_lowercase)
                .collect::<String>()
        })
        .filter(|word| !word.is_empty())
        .collect()
}

/// Length of the longest common subsequence of two word lists.
fn common_subsequence(a: &[String], b: &[String]) -> usize {
    let mut row = vec![0usize; b.len() + 1];
    for x in a {
        let mut diagonal = 0;
        for (j, y) in b.iter().enumerate() {
            let above = row[j + 1];
            row[j + 1] = if x == y {
                diagonal + 1
            } else {
                above.max(row[j])
            };
            diagonal = above;
        }
    }
    row[b.len()]
}
