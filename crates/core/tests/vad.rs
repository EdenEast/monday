//! Chunking behaviour, with a scorer that calls loud frames speech.
#![allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "test signal arithmetic on small numbers"
)]

use std::time::Duration;

use monday_core::BoxError;
use monday_core::meeting::Source;
use monday_core::vad::{Chunker, ChunkerConfig, SpeechChunk, SpeechScorer, Vad};

const RATE: usize = 16_000;

struct Loud;

impl SpeechScorer for Loud {
    fn score(&mut self, frame: &[f32]) -> Result<f32, BoxError> {
        let level = frame.iter().map(|s| s.abs()).sum::<f32>() / 512.0;
        Ok(if level > 0.05 { 1.0 } else { 0.0 })
    }
}

/// Builds a track from `(seconds, is_speech)` parts. Speech is a constant
/// 0.5 level; silence is zero.
fn track(parts: &[(f64, bool)]) -> Vec<f32> {
    parts
        .iter()
        .flat_map(|&(seconds, speech)| {
            let n = (seconds * RATE as f64) as usize;
            std::iter::repeat_n(if speech { 0.5 } else { 0.0 }, n)
        })
        .collect()
}

fn chunker() -> Chunker<Loud> {
    Chunker::new(Loud, Source::Mic, ChunkerConfig::default())
}

fn run(input: &[f32], piece: usize) -> Vec<SpeechChunk> {
    let mut vad = chunker();
    let mut chunks = Vec::new();
    for part in input.chunks(piece) {
        chunks.extend(vad.feed(part).unwrap());
    }
    chunks.extend(vad.flush().unwrap());
    chunks
}

fn secs(chunk: &SpeechChunk) -> (f64, f64) {
    let len = chunk.samples.len() as f64 / RATE as f64;
    let start = chunk.start.as_secs_f64();
    (
        (start * 100.0).round() / 100.0,
        ((start + len) * 100.0).round() / 100.0,
    )
}

fn spans(chunks: &[SpeechChunk]) -> Vec<(f64, f64)> {
    chunks.iter().map(secs).collect()
}

fn close(a: (f64, f64), b: (f64, f64)) -> bool {
    (a.0 - b.0).abs() <= 0.04 && (a.1 - b.1).abs() <= 0.04
}

#[test]
fn speech_becomes_one_padded_chunk() {
    let input = track(&[(1.0, false), (2.0, true), (1.0, false)]);
    let chunks = run(&input, 480);
    assert_eq!(chunks.len(), 1);
    // 200 ms of padding on each side.
    assert!(close(secs(&chunks[0]), (0.8, 3.2)), "{:?}", spans(&chunks));
    assert_eq!(chunks[0].source, Source::Mic);
    // The padding before speech is the real (silent) audio.
    assert!(chunks[0].samples[..3_000].iter().all(|&s| s == 0.0));
}

#[test]
fn a_chunk_is_emitted_once_half_a_second_of_silence_has_passed() {
    let mut vad = chunker();
    assert_eq!(vad.feed(&track(&[(1.0, true), (0.4, false)])).unwrap(), []);
    let chunks = vad.feed(&track(&[(0.2, false)])).unwrap();
    assert_eq!(chunks.len(), 1, "emitted live, without flush");
}

#[test]
fn a_short_pause_does_not_split_speech() {
    let input = track(&[(1.0, true), (0.3, false), (1.0, true), (1.0, false)]);
    assert_eq!(run(&input, 480).len(), 1);
}

#[test]
fn a_long_pause_splits_and_padding_never_overlaps() {
    let input = track(&[(1.0, true), (0.6, false), (1.0, true), (1.0, false)]);
    let chunks = spans(&run(&input, 480));
    assert_eq!(chunks.len(), 2, "{chunks:?}");
    assert!(chunks[0].1 <= chunks[1].0, "{chunks:?}");
}

#[test]
fn blips_are_dropped() {
    let input = track(&[(1.0, false), (0.1, true), (1.0, false)]);
    assert_eq!(run(&input, 480), []);
}

#[test]
fn a_long_monologue_is_cut_at_a_breath_after_the_soft_limit() {
    // Sentences of 4 s with 250 ms breaths: too short to end a chunk
    // normally, but enough once a chunk is past 15 s.
    let mut parts = Vec::new();
    for _ in 0..10 {
        parts.extend([(4.0, true), (0.25, false)]);
    }
    parts.push((1.0, false));
    let chunks = run(&track(&parts), 480);
    let lengths: Vec<f64> = spans(&chunks).iter().map(|(a, b)| b - a).collect();
    assert!(chunks.len() >= 2, "{lengths:?}");
    assert!(lengths.iter().all(|&l| l <= 30.0), "{lengths:?}");
    // Each cut falls in a breath, so the chunk ends in silence.
    for chunk in &chunks[..chunks.len() - 1] {
        assert_eq!(chunk.samples.last(), Some(&0.0));
    }
    assert!(lengths[0] >= 15.0, "{lengths:?}");
}

#[test]
fn unbroken_speech_is_cut_at_the_hard_limit_without_losing_audio() {
    let input = track(&[(0.5, false), (70.0, true), (1.0, false)]);
    let chunks = run(&input, 480);
    let lengths: Vec<f64> = spans(&chunks).iter().map(|(a, b)| b - a).collect();
    assert!(chunks.len() >= 3, "{lengths:?}");
    assert!(lengths.iter().all(|&l| l <= 30.05), "{lengths:?}");
    // Consecutive chunks join exactly: no sample is lost or repeated.
    for pair in chunks.windows(2) {
        let end = pair[0].start + Duration::from_secs_f64(pair[0].samples.len() as f64 / 16_000.0);
        assert_eq!(end.as_millis(), pair[1].start.as_millis());
    }
}

#[test]
fn pieces_of_any_size_give_the_same_chunks() {
    let input = track(&[
        (0.7, false),
        (3.0, true),
        (0.6, false),
        (0.3, true),
        (2.0, false),
    ]);
    let whole = run(&input, input.len());
    for piece in [1, 100, 512, 4_000] {
        assert_eq!(run(&input, piece), whole, "piece size {piece}");
    }
}

#[test]
fn flush_returns_speech_still_open() {
    let mut vad = chunker();
    assert_eq!(vad.feed(&track(&[(0.5, false), (1.0, true)])).unwrap(), []);
    let chunks = vad.flush().unwrap();
    assert_eq!(chunks.len(), 1);
    assert!(close(secs(&chunks[0]), (0.3, 1.5)), "{:?}", spans(&chunks));
}
