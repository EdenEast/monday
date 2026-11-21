//! Tests that need the real models and test audio. Ignored by default.
//!
//! Run them with:
//!
//! ```sh
//! MONDAY_TEST_MODELS=<data dir>/models \
//! MONDAY_TEST_PAIR=<spikes>/s3-models/data/pair \
//! cargo test -p monday-core --test with_models -- --ignored --test-threads 1
//! ```
//!
//! `MONDAY_TEST_MODELS` holds the files of `models::MANIFEST` (for example
//! after `monday-cli models download`). `MONDAY_TEST_PAIR` is spike S3's
//! synthetic call: `mic.wav` ("Me"), `system.wav` (three remote speakers)
//! and `turns.csv` (who spoke when; speaker 0 is "Me").
#![allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "measurements on small numbers"
)]

use std::path::PathBuf;
use std::time::Duration;

use monday_core::asr::{Parakeet, Transcriber};
use monday_core::audio::wav::Wav;
use monday_core::meeting::{Source, Span};
use monday_core::models;
use monday_core::vad::{self, Chunker, ChunkerConfig, Silero, SpeechChunk, Vad};

fn env_dir(name: &str) -> PathBuf {
    let Some(dir) = std::env::var_os(name).map(PathBuf::from) else {
        panic!("set {name}; see the top of tests/with_models.rs");
    };
    assert!(dir.is_dir(), "{name}={} is not a directory", dir.display());
    dir
}

fn models_dir() -> PathBuf {
    env_dir("MONDAY_TEST_MODELS")
}

fn pair(file: &str) -> PathBuf {
    env_dir("MONDAY_TEST_PAIR").join(file)
}

/// One utterance of the reference.
struct Turn {
    span: Span,
    /// 0 is "Me" (mic); 1–3 are remote (system).
    speaker: u32,
    text: String,
}

fn truth() -> Vec<Turn> {
    std::fs::read_to_string(pair("turns.csv"))
        .unwrap()
        .lines()
        .skip(1)
        .map(|line| {
            let fields: Vec<&str> = line.splitn(5, ',').collect();
            let secs = |s: &str| Duration::from_secs_f64(s.parse().unwrap());
            Turn {
                span: Span::between(secs(fields[0]), secs(fields[1])),
                speaker: fields[2].parse().unwrap(),
                text: fields[4].to_owned(),
            }
        })
        .collect()
}

fn silero_chunker(source: Source) -> Chunker<Silero> {
    let path = models::VAD.local_path(&models_dir());
    Chunker::new(
        Silero::load(&path).unwrap(),
        source,
        ChunkerConfig::default(),
    )
}

fn chunk_span(chunk: &vad::SpeechChunk) -> Span {
    Span {
        start: chunk.start,
        len: Duration::from_secs_f64(chunk.samples.len() as f64 / 16_000.0),
    }
}

#[test]
#[ignore = "needs models and test audio"]
fn silero_chunks_cover_the_remote_speech() {
    let audio = Wav::read(&pair("system.wav")).unwrap().mono(vad::RATE);
    let mut vad = silero_chunker(Source::System);
    let mut chunks = Vec::new();
    for piece in audio.chunks(1_600) {
        chunks.extend(vad.feed(piece).unwrap());
    }
    chunks.extend(vad.flush().unwrap());

    let remote: Vec<Turn> = truth().into_iter().filter(|t| t.speaker > 0).collect();
    let speech: Duration = remote.iter().map(|t| t.span.len).sum();
    let covered: Duration = remote
        .iter()
        .map(|t| {
            chunks
                .iter()
                .map(|c| t.span.overlap(chunk_span(c)))
                .sum::<Duration>()
        })
        .sum();
    let chunked: Duration = chunks.iter().map(|c| chunk_span(c).len).sum();
    let longest = chunks.iter().map(|c| chunk_span(c).len).max().unwrap();
    println!(
        "{} chunks, {:.1}% of remote speech covered, {:.1} s chunked for {:.1} s of speech, longest {:.1} s",
        chunks.len(),
        covered.as_secs_f64() / speech.as_secs_f64() * 100.0,
        chunked.as_secs_f64(),
        speech.as_secs_f64(),
        longest.as_secs_f64(),
    );
    assert!(covered.as_secs_f64() >= 0.97 * speech.as_secs_f64());
    // Silence between turns is mostly left out.
    assert!(chunked.as_secs_f64() <= 1.3 * speech.as_secs_f64());
    assert!(longest <= Duration::from_secs(30));
}

/// Lower-case words without punctuation, for word error rate.
fn normalise(text: &str) -> Vec<String> {
    text.split_whitespace()
        .map(|w| {
            w.chars()
                .filter(|c| c.is_alphanumeric() || *c == '\'')
                .collect::<String>()
                .to_lowercase()
        })
        .filter(|w| !w.is_empty())
        .collect()
}

/// Word error rate of `hypothesis` against `reference`.
fn wer(reference: &str, hypothesis: &str) -> f64 {
    let (r, h) = (normalise(reference), normalise(hypothesis));
    let mut row: Vec<usize> = (0..=h.len()).collect();
    for (i, rw) in r.iter().enumerate() {
        let mut prev = row[0];
        row[0] = i + 1;
        for (j, hw) in h.iter().enumerate() {
            let cost = usize::from(rw != hw);
            let next = (row[j + 1] + 1).min(row[j] + 1).min(prev + cost);
            prev = row[j + 1];
            row[j + 1] = next;
        }
    }
    row[h.len()] as f64 / r.len() as f64
}

fn chunks_of(file: &str, source: Source) -> Vec<SpeechChunk> {
    let audio = Wav::read(&pair(file)).unwrap().mono(vad::RATE);
    let mut vad = silero_chunker(source);
    let mut chunks = Vec::new();
    for piece in audio.chunks(1_600) {
        chunks.extend(vad.feed(piece).unwrap());
    }
    chunks.extend(vad.flush().unwrap());
    chunks
}

#[test]
#[ignore = "needs models and test audio"]
fn parakeet_transcribes_both_tracks_accurately_with_word_times() {
    let mut model = Parakeet::load(&models_dir()).unwrap();
    for (file, source, remote) in [
        ("mic.wav", Source::Mic, false),
        ("system.wav", Source::System, true),
    ] {
        let chunks = chunks_of(file, source);
        let started = std::time::Instant::now();
        let transcripts: Vec<_> = chunks
            .iter()
            .map(|c| model.transcribe(c).unwrap())
            .collect();
        let compute = started.elapsed();
        let hypothesis: Vec<&str> = transcripts.iter().map(|t| t.text.as_str()).collect();
        let reference: Vec<String> = truth()
            .into_iter()
            .filter(|t| (t.speaker > 0) == remote)
            .map(|t| t.text)
            .collect();
        let error = wer(&reference.join(" "), &hypothesis.join(" "));
        let audio: f64 = chunks
            .iter()
            .map(|c| c.samples.len() as f64 / 16_000.0)
            .sum();
        println!(
            "{file}: WER {:.2}%, {} chunks, RTF {:.3}",
            error * 100.0,
            chunks.len(),
            compute.as_secs_f64() / audio
        );
        assert!(error <= 0.06, "{file}: WER {error}");
        // Word times lie inside their chunk, in order.
        for (chunk, transcript) in chunks.iter().zip(&transcripts) {
            let span = chunk_span(chunk);
            for pair in transcript.words.windows(2) {
                assert!(pair[0].span.start <= pair[1].span.start);
            }
            for word in &transcript.words {
                assert!(
                    word.span.start >= span.start
                        && word.span.end() <= span.end() + Duration::from_millis(100)
                );
            }
        }
    }
}
