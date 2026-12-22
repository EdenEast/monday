//! Side-by-side ONNX Runtime vs transcribe.cpp (GGUF) evaluation tests (#23).
//!
//! Ignored by default because they need downloaded ONNX and GGUF models.
//! Run each test in its own process (or with `--test-threads 1`) so
//! `ProcessMemory::snapshot` reflects one runtime at a time:
//!
//! ```sh
//! MONDAY_TEST_MODELS=<data dir>/models \
//! MONDAY_TEST_GGML_MODELS=<folder with GGUF files> \
//! MONDAY_TEST_WAV=<optional 16k/48k wav> \
//! cargo test --release -p monday-core --features transcribe --test compare_ggml -- --ignored --nocapture --test-threads 1
//! ```
//!
//! Optional S3 datasets (same as `tests/with_models.rs`):
//! - `MONDAY_TEST_PAIR`: folder with `mic.wav`, `system.wav`, `turns.csv` (WER + Silero coverage)
//! - `MONDAY_TEST_CALLS`: folder with `call-15m.wav` and `call-15m.turns.csv` (DER + confusion)
#![cfg(feature = "transcribe")]
#![allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::needless_range_loop,
    reason = "benchmark measurements"
)]

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use monday_core::Compute;
use monday_core::asr::ggml::Ggml;
use monday_core::asr::{Parakeet, Transcriber};
use monday_core::audio::wav::Wav;
use monday_core::diarize::ggml::GgmlSortformer;
use monday_core::diarize::{self, Diarizer, Sortformer};
use monday_core::meeting::Source;
use monday_core::memory::{self, ProcessMemory};
use monday_core::models::{self, SpeechModel};
use monday_core::vad::ggml::GgmlSilero;
use monday_core::vad::{self, Chunker, ChunkerConfig, Silero, SpeechChunk, Vad};

fn test_threads() -> Option<usize> {
    std::env::var("MONDAY_TEST_THREADS")
        .ok()
        .and_then(|v| v.parse().ok())
}

fn env_dir(name: &str) -> PathBuf {
    let Some(dir) = std::env::var_os(name).map(PathBuf::from) else {
        panic!("set {name}; see the top of tests/compare_ggml.rs");
    };
    assert!(dir.is_dir(), "{name}={} is not a directory", dir.display());
    dir
}

fn ggml_file(env_name: &str, default_name: &str) -> PathBuf {
    if let Some(path) = std::env::var_os(env_name) {
        let path = PathBuf::from(path);
        assert!(path.is_file(), "{env_name}={} not found", path.display());
        return path;
    }
    let path = env_dir("MONDAY_TEST_GGML_MODELS").join(default_name);
    assert!(
        path.is_file(),
        "GGUF model not found at {} (or set {env_name})",
        path.display()
    );
    path
}

fn load_audio_16k() -> (String, Vec<f32>) {
    if let Some(pair_dir) = std::env::var_os("MONDAY_TEST_PAIR") {
        let path = PathBuf::from(pair_dir).join("system.wav");
        let audio = Wav::read(&path).unwrap().mono(vad::RATE);
        return ("pair/system.wav".into(), audio);
    }
    if let Some(wav) = std::env::var_os("MONDAY_TEST_WAV") {
        let path = PathBuf::from(wav);
        let audio = Wav::read(&path).unwrap().mono(vad::RATE);
        return (path.display().to_string(), audio);
    }
    // 20 s of synthetic audio (alternating 440 Hz tone and silence) so load/run/unload
    // memory can still be measured without external audio files.
    let mut samples = vec![0.0f32; 20 * vad::RATE as usize];
    for (i, sample) in samples.iter_mut().enumerate() {
        let sec = i / vad::RATE as usize;
        if sec % 4 < 3 {
            let t = i as f32 / vad::RATE as f32;
            *sample = 0.2 * (2.0 * std::f32::consts::PI * 440.0 * t).sin();
        }
    }
    ("synthetic-20s".into(), samples)
}

fn log_mem(stage: &str, mem: Option<ProcessMemory>) {
    if let Some(mem) = mem {
        println!("  [{stage:<10}] {mem}");
    } else {
        println!("  [{stage:<10}] (ProcessMemory unavailable)");
    }
}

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

fn wer(reference: &str, hypothesis: &str) -> f64 {
    let (r, h) = (normalise(reference), normalise(hypothesis));
    if r.is_empty() {
        return 0.0;
    }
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

fn maybe_pair_reference(remote: bool) -> Option<String> {
    let pair_dir = PathBuf::from(std::env::var_os("MONDAY_TEST_PAIR")?);
    let text = std::fs::read_to_string(pair_dir.join("turns.csv")).ok()?;
    let joined = text
        .lines()
        .skip(1)
        .filter_map(|line| {
            let fields: Vec<&str> = line.splitn(5, ',').collect();
            let speaker: u32 = fields.get(2)?.parse().ok()?;
            let text = *fields.get(4)?;
            ((speaker > 0) == remote).then(|| text.to_owned())
        })
        .collect::<Vec<_>>()
        .join(" ");
    Some(joined)
}

fn chunk_with<V: Vad>(vad: &mut V, audio: &[f32]) -> Vec<SpeechChunk> {
    let mut chunks = Vec::new();
    for piece in audio.chunks(1_600) {
        chunks.extend(vad.feed(piece).unwrap());
    }
    chunks.extend(vad.flush().unwrap());
    chunks
}

fn build_chunks_for_asr(audio: &[f32], models_dir: &Path) -> Vec<SpeechChunk> {
    let path = models::VAD.local_path(models_dir);
    if path.is_file() {
        let mut vad = Chunker::new(
            Silero::load(&path).unwrap(),
            Source::System,
            ChunkerConfig::default(),
        );
        let chunks = chunk_with(&mut vad, audio);
        if !chunks.is_empty() {
            return chunks;
        }
    }
    vec![SpeechChunk {
        source: Source::System,
        start: Duration::ZERO,
        samples: audio.to_vec(),
    }]
}

#[test]
#[ignore = "needs ONNX models"]
fn bench_silero_onnx() {
    let models_dir = env_dir("MONDAY_TEST_MODELS");
    let (label, audio) = load_audio_16k();
    let audio_secs = audio.len() as f64 / f64::from(vad::RATE);
    println!("=== Silero VAD (ONNX) on {label} ({audio_secs:.1} s) ===");

    memory::reclaim();
    log_mem("before", ProcessMemory::snapshot());

    let t0 = Instant::now();
    let mut vad = Chunker::new(
        Silero::load(&models::VAD.local_path(&models_dir)).unwrap(),
        Source::System,
        ChunkerConfig::default(),
    );
    let load_ms = t0.elapsed().as_secs_f64() * 1000.0;
    log_mem("loaded", ProcessMemory::snapshot());

    let t1 = Instant::now();
    let chunks = chunk_with(&mut vad, &audio);
    let run_ms = t1.elapsed().as_secs_f64() * 1000.0;
    log_mem("after_run", ProcessMemory::snapshot());

    drop(vad);
    memory::reclaim();
    log_mem("unloaded", ProcessMemory::snapshot());

    let chunked_secs: f64 = chunks
        .iter()
        .map(|c| c.samples.len() as f64 / f64::from(vad::RATE))
        .sum();
    println!(
        "  load {load_ms:.1} ms | run {run_ms:.1} ms (RTF {:.4}) | {} chunks ({chunked_secs:.1} s)",
        (run_ms / 1000.0) / audio_secs,
        chunks.len()
    );
}

#[test]
#[ignore = "needs GGUF models"]
fn bench_silero_ggml() {
    let gguf = ggml_file("MONDAY_TEST_GGML_VAD", "silero-vad-v6.2-F32.gguf");
    let (label, audio) = load_audio_16k();
    let audio_secs = audio.len() as f64 / f64::from(vad::RATE);
    println!("=== Silero VAD (transcribe.cpp GGUF) on {label} ({audio_secs:.1} s) ===");

    memory::reclaim();
    log_mem("before", ProcessMemory::snapshot());

    let t0 = Instant::now();
    let mut vad = Chunker::new(
        GgmlSilero::load(&gguf).unwrap(),
        Source::System,
        ChunkerConfig::default(),
    );
    let load_ms = t0.elapsed().as_secs_f64() * 1000.0;
    log_mem("loaded", ProcessMemory::snapshot());

    let t1 = Instant::now();
    let chunks = chunk_with(&mut vad, &audio);
    let run_ms = t1.elapsed().as_secs_f64() * 1000.0;
    log_mem("after_run", ProcessMemory::snapshot());

    drop(vad);
    memory::reclaim();
    log_mem("unloaded", ProcessMemory::snapshot());

    let chunked_secs: f64 = chunks
        .iter()
        .map(|c| c.samples.len() as f64 / f64::from(vad::RATE))
        .sum();
    println!(
        "  load {load_ms:.1} ms | run {run_ms:.1} ms (RTF {:.4}) | {} chunks ({chunked_secs:.1} s)",
        (run_ms / 1000.0) / audio_secs,
        chunks.len()
    );
}

#[test]
#[ignore = "needs ONNX models"]
fn bench_parakeet_onnx() {
    let models_dir = env_dir("MONDAY_TEST_MODELS");
    let (label, audio) = load_audio_16k();
    let chunks = build_chunks_for_asr(&audio, &models_dir);
    let speech_secs: f64 = chunks
        .iter()
        .map(|c| c.samples.len() as f64 / f64::from(vad::RATE))
        .sum();
    println!(
        "=== Parakeet Ultra (ONNX CPU) on {label} ({} chunks, {speech_secs:.1} s) ===",
        chunks.len()
    );

    memory::reclaim();
    log_mem("before", ProcessMemory::snapshot());

    let threads = test_threads();
    let t0 = Instant::now();
    let mut model = match threads {
        Some(n) => {
            Parakeet::load_with_threads(&models_dir, SpeechModel::ParakeetUltra, Compute::Cpu, n)
                .unwrap()
        }
        None => Parakeet::load(&models_dir, SpeechModel::ParakeetUltra, Compute::Cpu).unwrap(),
    };
    let load_ms = t0.elapsed().as_secs_f64() * 1000.0;
    log_mem("loaded", ProcessMemory::snapshot());

    let t1 = Instant::now();
    let transcripts: Vec<_> = chunks
        .iter()
        .map(|c| model.transcribe(c).unwrap())
        .collect();
    let run_ms = t1.elapsed().as_secs_f64() * 1000.0;
    log_mem("after_run", ProcessMemory::snapshot());

    drop(model);
    memory::reclaim();
    log_mem("unloaded", ProcessMemory::snapshot());

    let text: String = transcripts
        .iter()
        .map(|t| t.text.as_str())
        .collect::<Vec<_>>()
        .join(" ");
    let words: usize = transcripts.iter().map(|t| t.words.len()).sum();
    println!(
        "  load {load_ms:.1} ms | run {run_ms:.1} ms (RTF {:.4}) | {words} timed words",
        (run_ms / 1000.0) / speech_secs.max(0.001)
    );
    if let Some(reference) = maybe_pair_reference(true) {
        println!("  WER: {:.2}%", wer(&reference, &text) * 100.0);
    } else if !text.is_empty() {
        println!("  text: {text}");
    }
}

#[test]
#[ignore = "needs GGUF models"]
fn bench_parakeet_ggml() {
    let gguf = ggml_file("MONDAY_TEST_GGML_ASR", "parakeet-ultra-Q8_0.gguf");
    let (label, audio) = load_audio_16k();
    let chunks = if let Ok(models_dir) = std::env::var("MONDAY_TEST_MODELS") {
        build_chunks_for_asr(&audio, Path::new(&models_dir))
    } else {
        let vad_gguf = ggml_file("MONDAY_TEST_GGML_VAD", "silero-vad-v6.2-F32.gguf");
        let mut vad = Chunker::new(
            GgmlSilero::load(&vad_gguf).unwrap(),
            Source::System,
            ChunkerConfig::default(),
        );
        let chunks = chunk_with(&mut vad, &audio);
        if chunks.is_empty() {
            vec![SpeechChunk {
                source: Source::System,
                start: Duration::ZERO,
                samples: audio.clone(),
            }]
        } else {
            chunks
        }
    };
    let speech_secs: f64 = chunks
        .iter()
        .map(|c| c.samples.len() as f64 / f64::from(vad::RATE))
        .sum();
    println!(
        "=== Parakeet Ultra (transcribe.cpp GGUF) on {label} ({} chunks, {speech_secs:.1} s) ===",
        chunks.len()
    );

    memory::reclaim();
    log_mem("before", ProcessMemory::snapshot());

    let threads = test_threads();
    let t0 = Instant::now();
    let mut model = match threads {
        Some(n) => Ggml::load_with_threads(&gguf, i32::try_from(n).unwrap()).unwrap(),
        None => Ggml::load(&gguf).unwrap(),
    };
    let load_ms = t0.elapsed().as_secs_f64() * 1000.0;
    log_mem("loaded", ProcessMemory::snapshot());

    let t1 = Instant::now();
    let transcripts: Vec<_> = chunks
        .iter()
        .map(|c| model.transcribe(c).unwrap())
        .collect();
    let run_ms = t1.elapsed().as_secs_f64() * 1000.0;
    log_mem("after_run", ProcessMemory::snapshot());

    drop(model);
    memory::reclaim();
    log_mem("unloaded", ProcessMemory::snapshot());

    let text: String = transcripts
        .iter()
        .map(|t| t.text.as_str())
        .collect::<Vec<_>>()
        .join(" ");
    let words: usize = transcripts.iter().map(|t| t.words.len()).sum();
    println!(
        "  load {load_ms:.1} ms | run {run_ms:.1} ms (RTF {:.4}) | {words} timed words",
        (run_ms / 1000.0) / speech_secs.max(0.001)
    );
    if let Some(reference) = maybe_pair_reference(true) {
        println!("  WER: {:.2}%", wer(&reference, &text) * 100.0);
    } else if !text.is_empty() {
        println!("  text: {text}");
    }
}

type RefTurn = (f64, f64, usize);

fn diarize_audio() -> (String, Vec<f32>, Option<Vec<RefTurn>>) {
    if let Some(calls_dir) = std::env::var_os("MONDAY_TEST_CALLS") {
        let dir = PathBuf::from(calls_dir);
        let wav = dir.join("call-15m.wav");
        if wav.is_file() {
            let audio = Wav::read(&wav).unwrap().mono(vad::RATE);
            let turns_csv = dir.join("call-15m.turns.csv");
            let truth = std::fs::read_to_string(turns_csv).ok().map(|text| {
                text.lines()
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
            });
            return ("call-15m.wav".into(), audio, truth);
        }
    }
    let (label, audio) = load_audio_16k();
    (label, audio, None)
}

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

fn speaker_count(turns: &[diarize::Turn]) -> usize {
    let mut found: Vec<u32> = turns.iter().map(|t| t.speaker.get()).collect();
    found.sort_unstable();
    found.dedup();
    found.len()
}

#[test]
#[ignore = "needs ONNX models"]
fn bench_sortformer_onnx() {
    let models_dir = env_dir("MONDAY_TEST_MODELS");
    let (label, audio, truth) = diarize_audio();
    let audio_secs = audio.len() as f64 / f64::from(vad::RATE);
    println!("=== Sortformer (ONNX CPU, streaming) on {label} ({audio_secs:.1} s) ===");

    memory::reclaim();
    log_mem("before", ProcessMemory::snapshot());

    let threads = test_threads();
    let t0 = Instant::now();
    let mut model = match threads {
        Some(n) => Sortformer::load_with_threads(&models_dir, Compute::Cpu, n).unwrap(),
        None => Sortformer::load(&models_dir, Compute::Cpu).unwrap(),
    };
    let load_ms = t0.elapsed().as_secs_f64() * 1000.0;
    log_mem("loaded", ProcessMemory::snapshot());

    let t1 = Instant::now();
    let mut turns = Vec::new();
    for block in audio.chunks(10 * vad::RATE as usize) {
        turns.extend(model.feed(block).unwrap());
    }
    turns.extend(model.flush().unwrap());
    let turns = diarize::merge_turns(turns);
    let run_ms = t1.elapsed().as_secs_f64() * 1000.0;
    log_mem("after_run", ProcessMemory::snapshot());

    drop(model);
    memory::reclaim();
    log_mem("unloaded", ProcessMemory::snapshot());

    println!(
        "  load {load_ms:.1} ms | run {run_ms:.1} ms (RTF {:.4}) | {} speakers, {} turns",
        (run_ms / 1000.0) / audio_secs.max(0.001),
        speaker_count(&turns),
        turns.len()
    );
    if let Some(reference) = truth {
        let (der_val, conf) = der(&reference, &turns);
        println!(
            "  DER: {:.2}%, confusion: {:.2}%",
            der_val * 100.0,
            conf * 100.0
        );
    }
}

#[test]
#[ignore = "needs GGUF models"]
fn bench_sortformer_ggml() {
    let gguf = ggml_file("MONDAY_TEST_GGML_DIAR", "Nemotron-3-Diarization-Q8_0.gguf");
    let (label, audio, truth) = diarize_audio();
    let audio_secs = audio.len() as f64 / f64::from(vad::RATE);
    println!("=== Sortformer (transcribe.cpp GGUF, streaming) on {label} ({audio_secs:.1} s) ===");

    memory::reclaim();
    log_mem("before", ProcessMemory::snapshot());

    let threads = test_threads();
    let t0 = Instant::now();
    let mut model = match threads {
        Some(n) => GgmlSortformer::load_with_threads(&gguf, i32::try_from(n).unwrap()).unwrap(),
        None => GgmlSortformer::load(&gguf).unwrap(),
    };
    let load_ms = t0.elapsed().as_secs_f64() * 1000.0;
    log_mem("loaded", ProcessMemory::snapshot());

    let t1 = Instant::now();
    let mut turns = Vec::new();
    for block in audio.chunks(10 * vad::RATE as usize) {
        turns.extend(model.feed(block).unwrap());
    }
    turns.extend(model.flush().unwrap());
    let turns = diarize::merge_turns(turns);
    let run_ms = t1.elapsed().as_secs_f64() * 1000.0;
    log_mem("after_run", ProcessMemory::snapshot());

    drop(model);
    memory::reclaim();
    log_mem("unloaded", ProcessMemory::snapshot());

    println!(
        "  load {load_ms:.1} ms | run {run_ms:.1} ms (RTF {:.4}) | {} speakers, {} turns",
        (run_ms / 1000.0) / audio_secs.max(0.001),
        speaker_count(&turns),
        turns.len()
    );
    if let Some(reference) = truth {
        let (der_val, conf) = der(&reference, &turns);
        println!(
            "  DER: {:.2}%, confusion: {:.2}%",
            der_val * 100.0,
            conf * 100.0
        );
    }
}
