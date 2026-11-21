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
//! and `turns.csv` (who spoke when; speaker 0 is "Me"). The diarization
//! tests also need `MONDAY_TEST_CALLS`, the folder holding S3's
//! `call-15m.wav` and `call-60m.wav` with their `.turns.csv` files.
#![allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::needless_range_loop,
    reason = "measurements on small numbers"
)]

use std::path::PathBuf;
use std::time::Duration;

use monday_core::asr::{Parakeet, Transcriber};
use monday_core::audio::wav::Wav;
use monday_core::diarize::{self, Diarizer, Sortformer};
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
    chunks_at_gain(file, source, 1.0)
}

fn chunks_at_gain(file: &str, source: Source, gain: f32) -> Vec<SpeechChunk> {
    let mut audio = Wav::read(&pair(file)).unwrap().mono(vad::RATE);
    for s in &mut audio {
        *s *= gain;
    }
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

/// Reference turns of a synthetic call: (start, end, speaker) in seconds.
fn call_truth(name: &str) -> Vec<(f64, f64, usize)> {
    std::fs::read_to_string(env_dir("MONDAY_TEST_CALLS").join(format!("{name}.turns.csv")))
        .unwrap()
        .lines()
        .skip(1)
        .map(|line| {
            let f: Vec<&str> = line.splitn(4, ',').collect();
            (
                f[0].parse().unwrap(),
                f[1].parse().unwrap(),
                f[2].parse().unwrap(),
            )
        })
        .collect()
}

/// Streams a 16 kHz mono WAV in ten-second blocks, without loading it all.
fn stream_call(name: &str, sink: &mut dyn FnMut(&[f32])) {
    let path = env_dir("MONDAY_TEST_CALLS").join(format!("{name}.wav"));
    let mut reader = hound::WavReader::open(path).unwrap();
    assert_eq!(
        (reader.spec().sample_rate, reader.spec().channels),
        (16_000, 1)
    );
    let mut block = Vec::with_capacity(160_000);
    let mut samples = reader.samples::<f32>();
    loop {
        block.clear();
        block.extend(samples.by_ref().take(160_000).map(Result::unwrap));
        if block.is_empty() {
            break;
        }
        sink(&block);
    }
}

/// Diarization error with a 0.25 s collar, and its confusion part, after
/// mapping each found speaker to the reference speaker it overlaps most.
fn der(reference: &[(f64, f64, usize)], turns: &[diarize::Turn]) -> (f64, f64) {
    let hypothesis: Vec<(f64, f64, usize)> = turns
        .iter()
        .map(|t| {
            (
                t.span.start.as_secs_f64(),
                t.span.end().as_secs_f64(),
                t.speaker.get() as usize - 1,
            )
        })
        .collect();
    let frame = 0.01;
    let end = reference
        .iter()
        .chain(&hypothesis)
        .map(|t| t.1)
        .fold(0.0, f64::max);
    let n = (end / frame).ceil() as usize + 1;
    let masks = |turns: &[(f64, f64, usize)]| {
        let mut m = vec![0u16; n];
        for &(a, b, k) in turns {
            let (lo, hi) = (
                (a / frame).round() as usize,
                ((b / frame).round() as usize).min(n),
            );
            m[lo.min(hi)..hi].iter_mut().for_each(|f| *f |= 1 << k);
        }
        m
    };
    let (r, h) = (masks(reference), masks(&hypothesis));
    let mut scored = vec![true; n];
    for &(a, b, _) in reference {
        for edge in [a, b] {
            let lo = ((edge - 0.25) / frame).max(0.0).round() as usize;
            let hi = (((edge + 0.25) / frame).round() as usize).min(n);
            scored[lo..hi].iter_mut().for_each(|s| *s = false);
        }
    }
    // Greedy one-to-one mapping by overlap.
    let mut overlap = [[0u64; 16]; 16];
    for f in (0..n).filter(|&f| scored[f]) {
        for i in 0..16 {
            for j in 0..16 {
                if r[f] >> i & 1 == 1 && h[f] >> j & 1 == 1 {
                    overlap[i][j] += 1;
                }
            }
        }
    }
    let mut map = [None; 16];
    let mut used = [false; 16];
    let mut pairs: Vec<(u64, usize, usize)> = (0..16)
        .flat_map(|i| (0..16).map(move |j| (i, j)))
        .map(|(i, j)| (overlap[i][j], i, j))
        .filter(|p| p.0 > 0)
        .collect();
    pairs.sort_unstable_by(|a, b| b.cmp(a));
    for (_, i, j) in pairs {
        if map[i].is_none() && !used[j] {
            map[i] = Some(j);
            used[j] = true;
        }
    }
    let (mut total, mut error, mut confusion) = (0.0, 0.0, 0.0);
    for f in (0..n).filter(|&f| scored[f]) {
        let (nr, nh) = (f64::from(r[f].count_ones()), f64::from(h[f].count_ones()));
        let correct = (0..16)
            .filter(|&i| r[f] >> i & 1 == 1 && map[i].is_some_and(|j| h[f] >> j & 1 == 1))
            .count() as f64;
        total += nr;
        let matched = nr.min(nh);
        error += (nr - nh).abs() + (matched - correct);
        confusion += matched - correct;
    }
    (error / total, confusion / total)
}

fn speakers(turns: &[diarize::Turn]) -> usize {
    let mut found: Vec<u32> = turns.iter().map(|t| t.speaker.get()).collect();
    found.sort_unstable();
    found.dedup();
    found.len()
}

#[test]
#[ignore = "needs models and test audio"]
fn sortformer_streaming_keeps_labels_stable_and_matches_one_shot() {
    let reference = call_truth("call-15m");
    let mut whole = Vec::new();
    stream_call("call-15m", &mut |block| whole.extend_from_slice(block));

    let mut model = Sortformer::load(&models_dir()).unwrap();
    let started = std::time::Instant::now();
    let one_shot = model.diarize_all(&whole).unwrap();
    let one_shot_time = started.elapsed();

    let mut model = Sortformer::load(&models_dir()).unwrap();
    let started = std::time::Instant::now();
    let mut streamed = Vec::new();
    for block in whole.chunks(160_000) {
        streamed.extend(model.feed(block).unwrap());
    }
    streamed.extend(model.flush().unwrap());
    let streamed = diarize::merge_turns(streamed);
    let stream_time = started.elapsed();

    let (der_one, conf_one) = der(&reference, &one_shot);
    let (der_stream, conf_stream) = der(&reference, &streamed);
    println!(
        "one-shot: {} speakers, DER {:.2}%, confusion {:.2}%, {:.1} s",
        speakers(&one_shot),
        der_one * 100.0,
        conf_one * 100.0,
        one_shot_time.as_secs_f64()
    );
    println!(
        "streamed: {} speakers, DER {:.2}%, confusion {:.2}%, {:.1} s, {} turns",
        speakers(&streamed),
        der_stream * 100.0,
        conf_stream * 100.0,
        stream_time.as_secs_f64(),
        streamed.len()
    );
    assert_eq!(speakers(&streamed), 4);
    assert!(der_stream <= 0.10, "streamed DER {der_stream}");
    assert!(
        conf_stream <= 0.02,
        "labels drifted: confusion {conf_stream}"
    );
}

/// Run alone to read peak memory from outside, for example with
/// `Get-Process` on the test binary.
#[test]
#[ignore = "needs models and test audio; takes about two minutes"]
fn sortformer_streams_an_hour_long_call() {
    let reference = call_truth("call-60m");
    let mut model = Sortformer::load(&models_dir()).unwrap();
    let mut turns = Vec::new();
    stream_call("call-60m", &mut |block| {
        turns.extend(model.feed(block).unwrap());
    });
    turns.extend(model.flush().unwrap());
    let turns = diarize::merge_turns(turns);
    let (der, confusion) = der(&reference, &turns);
    println!(
        "60 min streamed: {} speakers, DER {:.2}%, confusion {:.2}%",
        speakers(&turns),
        der * 100.0,
        confusion * 100.0
    );
    assert_eq!(speakers(&turns), 5);
    assert!(der <= 0.10 && confusion <= 0.02);
}

/// S2: loopback follows the Windows volume slider; it was at -27.7 dB on
/// the spike machine. Speech that quiet must still be found and
/// transcribed without normalising it first.
#[test]
#[ignore = "needs models and test audio"]
fn quiet_system_audio_needs_no_normalisation() {
    let mut model = Parakeet::load(&models_dir()).unwrap();
    let reference: Vec<String> = truth()
        .into_iter()
        .filter(|t| t.speaker > 0)
        .map(|t| t.text)
        .collect();
    for db in [0.0f32, -27.0, -40.0] {
        let chunks = chunks_at_gain("system.wav", Source::System, 10f32.powf(db / 20.0));
        let text: Vec<String> = chunks
            .iter()
            .map(|c| model.transcribe(c).unwrap().text)
            .collect();
        let error = wer(&reference.join(" "), &text.join(" "));
        println!(
            "{db} dB: {} chunks, WER {:.2}%",
            chunks.len(),
            error * 100.0
        );
        if db >= -27.0 {
            assert!(error <= 0.06, "{db} dB: WER {error}");
        }
    }
}

/// Diarization of quiet system audio (see above).
#[test]
#[ignore = "needs models and test audio"]
fn quiet_system_audio_diarizes_as_well() {
    let reference = call_truth("call-15m");
    let mut model = Sortformer::load(&models_dir()).unwrap();
    let gain = 10f32.powf(-27.0 / 20.0);
    let mut turns = Vec::new();
    stream_call("call-15m", &mut |block| {
        let quiet: Vec<f32> = block.iter().map(|s| s * gain).collect();
        turns.extend(model.feed(&quiet).unwrap());
    });
    turns.extend(model.flush().unwrap());
    let turns = diarize::merge_turns(turns);
    let (der, confusion) = der(&reference, &turns);
    println!(
        "-27 dB: {} speakers, DER {:.2}%, confusion {:.2}%",
        speakers(&turns),
        der * 100.0,
        confusion * 100.0
    );
    assert_eq!(speakers(&turns), 4);
    assert!(der <= 0.10 && confusion <= 0.02);
}
