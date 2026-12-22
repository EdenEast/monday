//! Voice activity detection: cuts each track into speech chunks on pauses
//! (D5, D8).
//!
//! A [`SpeechScorer`] gives each 32 ms frame a speech probability; Silero
//! is the real one ([`Silero`]). The [`Chunker`] turns those scores into
//! chunks. It only looks backwards, so feeding a track in pieces gives the
//! same chunks as feeding it at once.
//!
//! Chunk length trades accuracy against live latency. Parakeet fails above
//! about 4.4 minutes, and S3 found a forced cut at 20 s can split a
//! sentence. So a chunk normally ends after 500 ms of silence; once it is
//! 15 s long, a 200 ms pause (a breath) is enough; and at 30 s it is cut at
//! the least speech-like frame of its last 2 s. A long monologue therefore
//! shows up every 15–30 s, usually at a sentence break.

use std::path::Path;
use std::time::Duration;

use parakeet_rs::ort::session::Session;
use parakeet_rs::ort::value::Tensor;

use crate::BoxError;
use crate::meeting::Source;

/// 16 kHz, the rate every model here expects.
pub const RATE: u32 = 16_000;
/// Samples per scored frame: 32 ms, Silero's window.
pub const FRAME: usize = 512;

/// One stretch of speech, cut on pauses, ready to transcribe.
#[derive(Debug, Clone, PartialEq)]
pub struct SpeechChunk {
    pub source: Source,
    /// Offset of the first sample from the meeting start.
    pub start: Duration,
    /// 16 kHz mono samples.
    pub samples: Vec<f32>,
}

/// Cuts one track's audio into speech chunks. One instance per track.
pub trait Vad: Send {
    /// Feeds the next 16 kHz mono samples of the track.
    ///
    /// Samples must be contiguous from the meeting start, with gaps already
    /// filled with silence, so sample offsets are meeting times. Returns the
    /// chunks that ended within these samples.
    fn feed(&mut self, samples: &[f32]) -> Result<Vec<SpeechChunk>, BoxError>;

    /// Ends the open speech chunk and returns any speech still buffered,
    /// at the end of the track or when the recording pauses. Feeding may
    /// carry on afterwards, from where the samples left off.
    fn flush(&mut self) -> Result<Vec<SpeechChunk>, BoxError>;
}

/// Scores one frame of [`FRAME`] samples: the probability it is speech.
pub trait SpeechScorer: Send {
    fn score(&mut self, frame: &[f32]) -> Result<f32, BoxError>;
}

/// Chunking thresholds. The defaults come from spike S3.
#[derive(Debug, Clone, Copy)]
pub struct ChunkerConfig {
    /// Probability that opens a chunk.
    pub on: f32,
    /// Probability that keeps it open.
    pub off: f32,
    /// Silence that ends a chunk. Also the fixed part of live latency.
    pub min_silence: Duration,
    /// Chunks with less speech than this are dropped (clicks, coughs).
    pub min_speech: Duration,
    /// Audio kept before speech starts and after it ends.
    pub pad: Duration,
    /// Past this length, a [`Self::short_pause`] ends the chunk.
    pub soft_max: Duration,
    pub short_pause: Duration,
    /// Past this length, the chunk is cut wherever is least speech-like.
    pub max: Duration,
}

impl Default for ChunkerConfig {
    fn default() -> Self {
        Self {
            on: 0.5,
            off: 0.35,
            min_silence: Duration::from_millis(500),
            min_speech: Duration::from_millis(250),
            pad: Duration::from_millis(200),
            soft_max: Duration::from_secs(15),
            short_pause: Duration::from_millis(200),
            max: Duration::from_secs(30),
        }
    }
}

/// A chunk being collected.
struct Open {
    /// Absolute sample index of `samples[0]`.
    start: u64,
    samples: Vec<f32>,
    /// Absolute index of the first speech frame.
    onset: u64,
    /// Absolute index of the latest speech frame.
    last_speech: u64,
    /// One score per frame, from frame `start / FRAME`.
    scores: Vec<f32>,
}

/// Cuts a track into speech chunks from per-frame scores.
pub struct Chunker<S> {
    scorer: S,
    source: Source,
    config: ChunkerConfig,
    /// Samples of a frame not yet complete.
    partial: Vec<f32>,
    /// The most recent samples while no chunk is open, for leading padding.
    history: Vec<f32>,
    /// Absolute sample index just after the last complete frame.
    position: u64,
    /// Where the previous chunk ended; padding never reaches back past it.
    last_end: u64,
    open: Option<Open>,
}

fn samples(duration: Duration) -> u64 {
    u64::try_from(duration.as_micros() * u128::from(RATE) / 1_000_000).unwrap_or(u64::MAX)
}

fn frames(duration: Duration) -> u64 {
    samples(duration).div_ceil(FRAME as u64)
}

fn index(sample: u64) -> usize {
    usize::try_from(sample).unwrap_or(usize::MAX)
}

impl<S: SpeechScorer> Chunker<S> {
    pub fn new(scorer: S, source: Source, config: ChunkerConfig) -> Self {
        Self {
            scorer,
            source,
            config,
            partial: Vec::with_capacity(FRAME),
            history: Vec::new(),
            position: 0,
            last_end: 0,
            open: None,
        }
    }

    fn frame(&mut self, frame: &[f32], out: &mut Vec<SpeechChunk>) -> Result<(), BoxError> {
        let score = self.scorer.score(frame)?;
        let f = self.position / FRAME as u64;
        let frame_start = self.position;
        self.position += FRAME as u64;
        let config = self.config;

        let Some(open) = &mut self.open else {
            if score >= config.on {
                let pad = samples(config.pad);
                let start = frame_start.saturating_sub(pad).max(self.last_end);
                let keep = index(frame_start - start).min(self.history.len());
                let mut chunk = self.history[self.history.len() - keep..].to_vec();
                chunk.extend_from_slice(frame);
                let start = frame_start - keep as u64;
                // Scores for the padding frames are unknown; treat them as
                // silence so a forced cut prefers them.
                let pad_frames = (frame_start - start).div_ceil(FRAME as u64);
                let mut scores = vec![0.0; index(pad_frames)];
                scores.push(score);
                self.open = Some(Open {
                    start,
                    samples: chunk,
                    onset: f,
                    last_speech: f,
                    scores,
                });
                self.history.clear();
            } else {
                self.history.extend_from_slice(frame);
                let keep = index(samples(config.pad));
                if self.history.len() > keep * 4 {
                    self.history.drain(..self.history.len() - keep);
                }
            }
            return Ok(());
        };

        open.samples.extend_from_slice(frame);
        open.scores.push(score);
        if score >= config.off {
            open.last_speech = f;
        }
        let silent_frames = f - open.last_speech;
        let length = self.position - open.start;
        let long = length >= samples(config.soft_max);
        if silent_frames >= frames(config.min_silence)
            || (long && silent_frames >= frames(config.short_pause))
        {
            self.close(out);
        } else if length >= samples(config.max) {
            self.cut(out);
        }
        Ok(())
    }

    /// Ends the open chunk after its last speech plus padding.
    fn close(&mut self, out: &mut Vec<SpeechChunk>) {
        let Some(open) = self.open.take() else {
            return;
        };
        let speech_end = (open.last_speech + 1) * FRAME as u64;
        let end = (speech_end + samples(self.config.pad)).min(self.position);
        let speech = (open.last_speech + 1 - open.onset) * FRAME as u64;
        // What follows the chunk becomes history for the next one's padding.
        let tail = index(end - open.start).min(open.samples.len());
        self.history = open.samples[tail..].to_vec();
        self.last_end = end;
        if speech >= samples(self.config.min_speech) {
            let mut chunk = open.samples;
            chunk.truncate(tail);
            out.push(self.chunk(open.start, chunk));
        }
    }

    /// Cuts an over-long chunk at its least speech-like recent frame, and
    /// keeps collecting from there.
    fn cut(&mut self, out: &mut Vec<SpeechChunk>) {
        let Some(open) = &mut self.open else {
            return;
        };
        let first = open.start / FRAME as u64;
        let last = self.position / FRAME as u64 - 1;
        let from = last
            .saturating_sub(frames(Duration::from_secs(2)))
            .max(first + 1);
        let cut = (from..=last)
            .min_by(|&a, &b| {
                let score = |f: u64| open.scores.get(index(f - first)).copied().unwrap_or(0.0);
                score(a).total_cmp(&score(b))
            })
            .unwrap_or(last);
        let at = index(cut * FRAME as u64 - open.start).min(open.samples.len());
        let rest = open.samples.split_off(at);
        let head = std::mem::replace(&mut open.samples, rest);
        let start = open.start;
        open.scores
            .drain(..index(cut - first).min(open.scores.len()));
        open.start = cut * FRAME as u64;
        open.onset = open.onset.max(cut);
        open.last_speech = open.last_speech.max(cut);
        self.last_end = open.start;
        out.push(self.chunk(start, head));
    }

    fn chunk(&self, start: u64, samples: Vec<f32>) -> SpeechChunk {
        SpeechChunk {
            source: self.source,
            start: Duration::from_micros(start * 1_000_000 / u64::from(RATE)),
            samples,
        }
    }
}

impl<S: SpeechScorer> Vad for Chunker<S> {
    fn feed(&mut self, input: &[f32]) -> Result<Vec<SpeechChunk>, BoxError> {
        let mut out = Vec::new();
        let mut rest = input;
        if !self.partial.is_empty() {
            let take = (FRAME - self.partial.len()).min(rest.len());
            self.partial.extend_from_slice(&rest[..take]);
            rest = &rest[take..];
            if self.partial.len() == FRAME {
                let frame = std::mem::take(&mut self.partial);
                self.frame(&frame, &mut out)?;
                self.partial = frame;
                self.partial.clear();
            }
        }
        let (frames, remainder) = rest.as_chunks::<FRAME>();
        for frame in frames {
            self.frame(frame, &mut out)?;
        }
        self.partial.extend_from_slice(remainder);
        Ok(out)
    }

    fn flush(&mut self) -> Result<Vec<SpeechChunk>, BoxError> {
        let mut out = Vec::new();
        self.close(&mut out);
        Ok(out)
    }
}

/// Silero VAD v6 on `ort`, sharing the process's ONNX Runtime environment.
pub struct Silero {
    session: Session,
    state: Vec<f32>,
    context: Vec<f32>,
}

/// Silero v5+ wants the previous frame's last 64 samples before each frame.
const SILERO_CONTEXT: usize = 64;

impl Silero {
    pub fn load(path: &Path) -> Result<Self, BoxError> {
        let session = crate::onnx::session(path, 1)?;
        Ok(Self {
            session,
            state: vec![0.0; 2 * 128],
            context: vec![0.0; SILERO_CONTEXT],
        })
    }
}

impl SpeechScorer for Silero {
    fn score(&mut self, frame: &[f32]) -> Result<f32, BoxError> {
        let mut input = Vec::with_capacity(SILERO_CONTEXT + FRAME);
        input.extend_from_slice(&self.context);
        input.extend_from_slice(frame);
        self.context
            .copy_from_slice(&frame[frame.len() - SILERO_CONTEXT..]);
        let outputs = self.session.run(parakeet_rs::ort::inputs![
            "input" => Tensor::from_array(([1usize, input.len()], input))?,
            "state" => Tensor::from_array(([2usize, 1, 128], self.state.clone()))?,
            "sr" => Tensor::from_array(([1usize], vec![i64::from(RATE)]))?,
        ])?;
        let (_, probability) = outputs["output"].try_extract_tensor::<f32>()?;
        let probability = probability[0];
        let (_, state) = outputs["stateN"].try_extract_tensor::<f32>()?;
        self.state.copy_from_slice(state);
        Ok(probability)
    }
}

#[cfg(feature = "transcribe")]
pub mod ggml {
    //! Silero VAD through transcribe.cpp (GGUF).

    use std::path::Path;

    use transcribe_cpp::{Model, VadSession, VadSessionOptions};

    use super::SpeechScorer;
    use crate::BoxError;
    use crate::memory::Tracked;

    /// Silero VAD running on transcribe.cpp.
    pub struct GgmlSilero {
        session: Tracked<VadSession>,
    }

    impl GgmlSilero {
        pub fn load(path: &Path) -> Result<Self, BoxError> {
            crate::asr::ggml::start()
                .map_err(|error| format!("starting transcribe.cpp: {error}"))?;
            let session = Tracked::load("vad model load", "vad model unload", || {
                let model = Model::load(path)?;
                model.vad_session_with(&VadSessionOptions { n_threads: 1 })
            })
            .map_err(|error: transcribe_cpp::Error| format!("loading the VAD model: {error}"))?;
            Ok(Self { session })
        }
    }

    impl SpeechScorer for GgmlSilero {
        fn score(&mut self, frame: &[f32]) -> Result<f32, BoxError> {
            let result = self
                .session
                .stream_feed(frame)
                .map_err(|error| format!("VAD failed: {error}"))?;
            result
                .probs
                .first()
                .copied()
                .ok_or_else(|| "VAD produced no frame probability".into())
        }
    }
}
