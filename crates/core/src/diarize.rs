//! Speaker diarization of the system track (D2, D7, D8), and attaching its
//! speakers to transcript segments.
//!
//! Sortformer (Streaming Sortformer v3) runs after the meeting through its
//! streaming `feed()`/`flush()` API, so memory stays flat however long the
//! meeting is. It finds at most 8 speakers.

use std::num::NonZeroU32;
use std::path::Path;
use std::time::Duration;

use parakeet_rs::sortformer::{DiarizationConfig, Sortformer as Model};

use crate::BoxError;
use crate::meeting::{Span, Word};
use crate::memory::Tracked;
use crate::models;
use crate::onnx::{self, Compute};
use crate::store::{Relabel, WordedSegment};
use crate::vad;

/// A stretch of time when one remote speaker talks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Turn {
    /// The diarizer's speaker number, from 1. Stable within one meeting,
    /// but not in order of appearance; see [`attach`].
    pub speaker: NonZeroU32,
    pub span: Span,
}

/// Splits the system track into speaker turns.
///
/// Speaker numbers must stay stable across calls for one meeting.
pub trait Diarizer: Send {
    /// Feeds the next 16 kHz mono samples of the system track, contiguous
    /// from the meeting start. Returns the turns that are now final.
    fn feed(&mut self, samples: &[f32]) -> Result<Vec<Turn>, BoxError>;

    /// Ends the track and returns the remaining turns.
    fn flush(&mut self) -> Result<Vec<Turn>, BoxError>;
}

/// Sortformer through ONNX Runtime.
pub struct Sortformer {
    model: Tracked<Model>,
}

impl Sortformer {
    /// Loads the model, on the GPU if asked and able, else on the CPU.
    pub fn load(models_dir: &Path, compute: Compute) -> Result<Self, BoxError> {
        Self::load_with_threads(models_dir, compute, onnx::model_threads())
    }

    /// Loads the model with an explicit intra-op thread count.
    pub fn load_with_threads(
        models_dir: &Path,
        compute: Compute,
        threads: usize,
    ) -> Result<Self, BoxError> {
        let model = Tracked::load("diarization model load", "diarization model unload", || {
            onnx::load("the diarization model", compute, |compute| {
                Model::with_config(
                    models::DIARIZER.local_path(models_dir),
                    Some(onnx::config(threads, compute)?),
                    DiarizationConfig::default(),
                )
                .map_err(|error| format!("loading the diarization model: {error}").into())
            })
        })?;
        Ok(Self { model })
    }

    /// Diarizes a whole track in one call. Memory grows with the track
    /// (about 25 MB a minute, S3); kept for comparison with streaming.
    pub fn diarize_all(&mut self, samples: &[f32]) -> Result<Vec<Turn>, BoxError> {
        let segments = self
            .model
            .diarize(samples.to_vec(), vad::RATE, 1)
            .map_err(|error| format!("diarization failed: {error}"))?;
        Ok(turns(&segments))
    }
}

impl Diarizer for Sortformer {
    fn feed(&mut self, samples: &[f32]) -> Result<Vec<Turn>, BoxError> {
        let segments = self
            .model
            .feed(samples)
            .map_err(|error| format!("diarization failed: {error}"))?;
        Ok(turns(&segments))
    }

    fn flush(&mut self) -> Result<Vec<Turn>, BoxError> {
        let segments = self
            .model
            .flush()
            .map_err(|error| format!("diarization failed: {error}"))?;
        Ok(turns(&segments))
    }
}

fn turns(segments: &[parakeet_rs::sortformer::SpeakerSegment]) -> Vec<Turn> {
    let at = |sample: u64| Duration::from_micros(sample * 1_000_000 / u64::from(vad::RATE));
    segments
        .iter()
        .filter_map(|segment| {
            let speaker = NonZeroU32::new(u32::try_from(segment.speaker_id).ok()? + 1)?;
            Some(Turn {
                speaker,
                span: Span::between(at(segment.start), at(segment.end)),
            })
        })
        .collect()
}

/// Joins turns of the same speaker that touch or nearly touch. Streaming
/// cuts a turn wherever a processing window ends; this undoes that.
pub fn merge_turns(mut turns: Vec<Turn>) -> Vec<Turn> {
    const JOIN: Duration = Duration::from_millis(20);
    turns.sort_by_key(|turn| (turn.speaker, turn.span.start));
    let mut merged: Vec<Turn> = Vec::with_capacity(turns.len());
    for turn in turns {
        match merged.last_mut() {
            Some(last)
                if last.speaker == turn.speaker && turn.span.start <= last.span.end() + JOIN =>
            {
                last.span = Span::between(last.span.start, last.span.end().max(turn.span.end()));
            }
            _ => merged.push(turn),
        }
    }
    merged.sort_by_key(|turn| turn.span.start);
    merged
}

/// The speaker who overlaps `span` the most; failing that, the nearest turn
/// within one second.
fn speaker_at(turns: &[Turn], span: Span) -> Option<NonZeroU32> {
    let mut best: Option<(Duration, NonZeroU32)> = None;
    for turn in turns {
        let overlap = turn.span.overlap(span);
        if overlap > Duration::ZERO && best.is_none_or(|(most, _)| overlap > most) {
            best = Some((overlap, turn.speaker));
        }
    }
    if let Some((_, speaker)) = best {
        return Some(speaker);
    }
    let middle = span.start + span.len / 2;
    turns
        .iter()
        .map(|turn| {
            let distance = turn
                .span
                .start
                .saturating_sub(middle)
                .max(middle.saturating_sub(turn.span.end()));
            (distance, turn.speaker)
        })
        .filter(|(distance, _)| *distance < Duration::from_secs(1))
        .min_by_key(|(distance, _)| *distance)
        .map(|(_, speaker)| speaker)
}

/// After the meeting, step 2: gives each system segment a speaker.
///
/// Each word gets the speaker it overlaps most (see [`by_speaker`]). A
/// segment whose words change speaker is split there, unless the user
/// edited it, which goes whole to whoever said most of it. Speakers are
/// renumbered 1, 2, … in order of first appearance, so "Speaker 1" is
/// whoever talked first.
pub fn attach(segments: &[WordedSegment], turns: &[Turn]) -> Vec<Relabel> {
    let mut ordinals: Vec<NonZeroU32> = Vec::new();
    let mut ordinal = |speaker: Option<NonZeroU32>| -> Option<NonZeroU32> {
        let speaker = speaker?;
        let index = if let Some(index) = ordinals.iter().position(|&s| s == speaker) {
            index
        } else {
            ordinals.push(speaker);
            ordinals.len() - 1
        };
        NonZeroU32::new(u32::try_from(index + 1).ok()?)
    };

    let mut relabels = Vec::with_capacity(segments.len());
    for segment in segments {
        let mut pieces = by_speaker(segment.span, &segment.words, turns);
        if segment.edited && pieces.len() > 1 {
            // Splitting would lose the user's text: the whole line goes to
            // whoever said most of its words.
            let mut counts: Vec<(Option<NonZeroU32>, usize)> = Vec::new();
            for (speaker, words) in &pieces {
                match counts.iter_mut().find(|(s, _)| s == speaker) {
                    Some((_, count)) => *count += words.len(),
                    None => counts.push((*speaker, words.len())),
                }
            }
            let most = counts
                .iter()
                .max_by_key(|(_, count)| *count)
                .and_then(|(s, _)| *s);
            pieces = vec![(most, Vec::new())];
        }
        let pieces: Vec<_> = pieces
            .into_iter()
            .map(|(speaker, words)| (ordinal(speaker), words))
            .collect();
        relabels.push(match pieces.as_slice() {
            [(speaker, _)] => Relabel::Whole {
                segment: segment.id,
                speaker: *speaker,
            },
            _ => Relabel::Split {
                segment: segment.id,
                pieces,
            },
        });
    }
    relabels
}

/// One line's words grouped into runs by speaker, with each run's speaker
/// as the turns number them.
///
/// Each word gets the speaker it overlaps most. A word with no speaker
/// takes its neighbour's. A line without words is one run, with the
/// speaker of its whole span, so the result is never empty.
pub fn by_speaker(
    span: Span,
    words: &[Word],
    turns: &[Turn],
) -> Vec<(Option<NonZeroU32>, Vec<Word>)> {
    if words.is_empty() {
        return vec![(speaker_at(turns, span), Vec::new())];
    }
    let mut speakers: Vec<Option<NonZeroU32>> = words
        .iter()
        .map(|word| speaker_at(turns, word.span))
        .collect();
    // Fill gaps from the previous word, then leading gaps from the next.
    for i in 1..speakers.len() {
        if speakers[i].is_none() {
            speakers[i] = speakers[i - 1];
        }
    }
    for i in (0..speakers.len().saturating_sub(1)).rev() {
        if speakers[i].is_none() {
            speakers[i] = speakers[i + 1];
        }
    }
    let mut pieces: Vec<(Option<NonZeroU32>, Vec<Word>)> = Vec::new();
    for (word, speaker) in words.iter().zip(speakers) {
        match pieces.last_mut() {
            Some((current, words)) if *current == speaker => words.push(word.clone()),
            _ => pieces.push((speaker, vec![word.clone()])),
        }
    }
    pieces
}

#[cfg(feature = "transcribe")]
pub mod ggml {
    //! Streaming Sortformer (Nemotron-3 Diarization) through transcribe.cpp (GGUF).

    use std::num::NonZeroU32;
    use std::path::Path;
    use std::sync::mpsc::{self, SyncSender};
    use std::thread::{self, JoinHandle};
    use std::time::Duration;

    use transcribe_cpp::{
        DiarizeOptions, DiarizeSession, DiarizeSessionOptions, Model, SpeakerSegment,
    };

    use super::{Diarizer, Turn};
    use crate::BoxError;
    use crate::meeting::Span;
    use crate::memory::{self, Tracked};

    enum StreamRequest {
        Feed(Vec<f32>, SyncSender<Result<(), String>>),
        Flush(SyncSender<Result<Vec<Turn>, String>>),
    }

    /// Streaming Sortformer running on transcribe.cpp.
    ///
    /// `transcribe_cpp::DiarizeStream<'s>` borrows `&'s mut DiarizeSession`,
    /// so a dedicated worker thread owns the session and keeps the stream on
    /// its stack without `unsafe` or self-referential types.
    pub struct GgmlSortformer {
        tx: Option<SyncSender<StreamRequest>>,
        worker: Option<JoinHandle<()>>,
    }

    impl GgmlSortformer {
        pub fn load(path: &Path) -> Result<Self, BoxError> {
            Self::load_with_threads(path, crate::ggml_threads())
        }

        pub fn load_with_threads(path: &Path, n_threads: i32) -> Result<Self, BoxError> {
            crate::asr::ggml::start()
                .map_err(|error| format!("starting transcribe.cpp: {error}"))?;
            let path = path.to_path_buf();
            let (ready_tx, ready_rx) = mpsc::sync_channel::<Result<(), String>>(1);
            let (req_tx, req_rx) = mpsc::sync_channel::<StreamRequest>(1);
            let worker = thread::Builder::new()
                .name("ggml-diarize".into())
                .spawn(move || {
                    let loaded = Tracked::load(
                        "diarization model load",
                        "diarization model unload",
                        || -> Result<DiarizeSession, transcribe_cpp::Error> {
                            let model = Model::load(&path)?;
                            model.diarize_session_with(&DiarizeSessionOptions { n_threads })
                        },
                    )
                    .map_err(|error| format!("loading the diarization model: {error}"));
                    let mut session = match loaded {
                        Ok(session) => session,
                        Err(error) => {
                            let _ = ready_tx.send(Err(error));
                            return;
                        }
                    };
                    let mut stream = match session.stream(&DiarizeOptions::default()) {
                        Ok(stream) => stream,
                        Err(error) => {
                            let _ = ready_tx
                                .send(Err(format!("starting the diarization stream: {error}")));
                            return;
                        }
                    };
                    let _ = ready_tx.send(Ok(()));
                    for request in req_rx {
                        match request {
                            StreamRequest::Feed(samples, reply) => {
                                let before = memory::snapshot_if(log::Level::Debug);
                                let outcome = stream
                                    .feed(&samples)
                                    .map(|_| ())
                                    .map_err(|error| format!("diarization failed: {error}"));
                                memory::log_delta(log::Level::Debug, "diarize feed", before);
                                let _ = reply.send(outcome);
                            }
                            StreamRequest::Flush(reply) => {
                                let before = memory::snapshot_if(log::Level::Debug);
                                let outcome = stream
                                    .flush()
                                    .map(|update| turns(&update.segments))
                                    .map_err(|error| format!("diarization failed: {error}"));
                                memory::log_delta(log::Level::Debug, "diarize flush", before);
                                let _ = reply.send(outcome);
                                break;
                            }
                        }
                    }
                    drop(stream);
                    drop(session);
                })?;
            match ready_rx.recv() {
                Ok(Ok(())) => Ok(Self {
                    tx: Some(req_tx),
                    worker: Some(worker),
                }),
                Ok(Err(error)) => {
                    let _ = worker.join();
                    Err(error.into())
                }
                Err(_) => {
                    let _ = worker.join();
                    Err("diarization worker stopped before loading".into())
                }
            }
        }

        /// One-shot diarization over a full track, for comparison with streaming.
        pub fn diarize_all(path: &Path, samples: &[f32]) -> Result<Vec<Turn>, BoxError> {
            crate::asr::ggml::start()
                .map_err(|error| format!("starting transcribe.cpp: {error}"))?;
            let mut session = Tracked::load(
                "diarization model load",
                "diarization model unload",
                || -> Result<DiarizeSession, transcribe_cpp::Error> {
                    let model = Model::load(path)?;
                    model.diarize_session_with(&DiarizeSessionOptions {
                        n_threads: crate::ggml_threads(),
                    })
                },
            )
            .map_err(|error| format!("loading the diarization model: {error}"))?;
            let segments = session
                .run(samples, &DiarizeOptions::default())
                .map_err(|error| format!("diarization failed: {error}"))?;
            Ok(turns(&segments))
        }
    }

    impl Diarizer for GgmlSortformer {
        fn feed(&mut self, samples: &[f32]) -> Result<Vec<Turn>, BoxError> {
            let Some(tx) = &self.tx else {
                return Err("diarization stream already flushed".into());
            };
            let (reply_tx, reply_rx) = mpsc::sync_channel(1);
            tx.send(StreamRequest::Feed(samples.to_vec(), reply_tx))
                .map_err(|_| "diarization worker stopped")?;
            reply_rx
                .recv()
                .map_err(|_| "diarization worker stopped")??;
            // transcribe.cpp returns the cumulative speaker turns on every feed
            // and the complete final list on flush; emit them once at flush.
            Ok(Vec::new())
        }

        fn flush(&mut self) -> Result<Vec<Turn>, BoxError> {
            let Some(tx) = self.tx.take() else {
                return Ok(Vec::new());
            };
            let (reply_tx, reply_rx) = mpsc::sync_channel(1);
            tx.send(StreamRequest::Flush(reply_tx))
                .map_err(|_| "diarization worker stopped")?;
            let turns = reply_rx
                .recv()
                .map_err(|_| "diarization worker stopped")??;
            Ok(turns)
        }
    }

    impl Drop for GgmlSortformer {
        fn drop(&mut self) {
            self.tx.take();
            if let Some(worker) = self.worker.take() {
                let _ = worker.join();
            }
        }
    }

    fn turns(segments: &[SpeakerSegment]) -> Vec<Turn> {
        let at = |ms: i64| Duration::from_millis(u64::try_from(ms).unwrap_or(0));
        segments
            .iter()
            .filter_map(|segment| {
                // transcribe.cpp speaker_id is already 1-based.
                let speaker = NonZeroU32::new(u32::try_from(segment.speaker_id).ok()?)?;
                let start = at(segment.t0_ms);
                let end = at(segment.t1_ms.max(segment.t0_ms));
                Some(Turn {
                    speaker,
                    span: Span::between(start, end),
                })
            })
            .collect()
    }
}
