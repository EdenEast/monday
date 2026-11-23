//! The recording pipeline (ARCHITECTURE "Pipeline details"), as plain
//! threads joined by channels (D12):
//!
//! ```text
//! capture ──► track worker (mic) ────┐            ┌─► store + Segment event
//!         └─► track worker (system) ─┴─ chunks ──► transcriber thread
//!                │
//!                └─► Opus file (fed first, so audio is never dropped)
//! ```
//!
//! Each track worker places buffers on the meeting clock, writes the Opus
//! file, resamples to 16 kHz mono and runs the VAD. One transcriber thread
//! with one model takes chunks from both tracks in the order they are
//! ready. After the recording stops, [`process`] diarizes the system track,
//! attaches speakers and removes speaker bleed.
//!
//! The chunk queue is the one unbounded channel. A track worker must never
//! wait on the transcriber, or the bounded capture queue behind it would
//! fill and drop audio. If transcription falls behind, chunks (a few
//! hundred kilobytes each) wait in memory instead.
//!
//! While the recording is paused, capture is stopped and the meeting clock
//! stands still (see [`crate::clock`]). The engine then sends each track a
//! pause marker, which arrives after everything captured before the pause.
//! On it the worker settles: it pads the track to the pause point, ends the
//! open speech chunk so its text is stored, and flushes the Opus file. So a
//! crash during a pause loses nothing from before it (D14).

use std::num::{NonZeroU16, NonZeroU32};
use std::ops::ControlFlow;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, SyncSender};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, SystemTime};

use crate::BoxError;
use crate::Compute;
use crate::asr::{Parakeet, Transcriber};
use crate::audio::opus_file::{self, OpusWriter};
use crate::audio::resample::{Resampler, downmix, remix};
use crate::audio::timeline::{Timeline, frames_to_duration};
use crate::capture::{Buffer, Feed};
use crate::clock::MeetingClock;
use crate::dedupe;
use crate::diarize::{self, Diarizer, Sortformer};
use crate::engine::{EngineError, Event};
use crate::meeting::{MeetingId, Source, Span};
use crate::models::{self, ModelFile};
use crate::store::{Processed, Store};
use crate::vad::{self, Chunker, ChunkerConfig, Silero, SpeechChunk, Vad};

/// Builds the models the pipeline runs. [`LocalModels`] is the real one;
/// tests substitute fakes.
pub trait Models: Send + Sync {
    /// Files that still need downloading. Recording needs none missing.
    fn missing(&self) -> Vec<ModelFile>;
    fn vad(&self, source: Source) -> Result<Box<dyn Vad>, BoxError>;
    /// Speech-to-text, run on `compute`.
    fn transcriber(&self, compute: Compute) -> Result<Box<dyn Transcriber>, BoxError>;
    /// Diarization, run on `compute`.
    fn diarizer(&self, compute: Compute) -> Result<Box<dyn Diarizer>, BoxError>;
}

/// The downloaded models in a models folder.
#[derive(Debug, Clone)]
pub struct LocalModels {
    pub dir: PathBuf,
}

impl Models for LocalModels {
    fn missing(&self) -> Vec<ModelFile> {
        models::missing(&self.dir)
    }

    fn vad(&self, source: Source) -> Result<Box<dyn Vad>, BoxError> {
        let silero = Silero::load(&models::VAD.local_path(&self.dir))?;
        Ok(Box::new(Chunker::new(
            silero,
            source,
            ChunkerConfig::default(),
        )))
    }

    fn transcriber(&self, compute: Compute) -> Result<Box<dyn Transcriber>, BoxError> {
        Ok(Box::new(Parakeet::load(&self.dir, compute)?))
    }

    fn diarizer(&self, compute: Compute) -> Result<Box<dyn Diarizer>, BoxError> {
        Ok(Box::new(Sortformer::load(&self.dir, compute)?))
    }
}

/// Reports a problem without ever blocking the audio path. Errors are rare;
/// if the UI is so far behind that the queue is full, the log has them.
fn report(events: &SyncSender<Event>, error: EngineError) {
    log::error!("{error}");
    let _ = events.try_send(Event::Error(error));
}

/// Everything one track worker needs.
pub struct TrackWorker {
    pub source: Source,
    pub buffers: Receiver<Feed>,
    pub writer: OpusWriter,
    /// Channels of the Opus file (1 or 2).
    pub channels: NonZeroU16,
    pub models: Arc<dyn Models>,
    pub chunks: Sender<SpeechChunk>,
    pub events: SyncSender<Event>,
    pub clock: Arc<MeetingClock>,
    /// Set when the recording stops, so the track is padded to the end.
    pub stop_at: Arc<OnceLock<Duration>>,
}

/// Silence is written and analysed in blocks of this many frames.
const SILENCE_BLOCK: u64 = 4_800;

impl TrackWorker {
    /// Runs until capture closes the buffer channel. Returns the track's
    /// length.
    pub fn run(mut self) -> Duration {
        let mut vad = match self.models.vad(self.source) {
            Ok(vad) => Some(vad),
            Err(error) => {
                report(
                    &self.events,
                    EngineError::Transcription(format!("voice detection unavailable: {error}")),
                );
                None
            }
        };
        let channels = usize::from(self.channels.get());
        let mut timeline = Timeline::new(opus_file::RATE);
        let mut to_file: Option<(u32, Resampler)> = None;
        let mut to_speech = Resampler::new(opus_file::RATE, vad::RATE);
        let mut audio_ok = true;
        let mut converted = Vec::new();
        let mut scratch = Vec::new();

        loop {
            let received = self.buffers.recv_timeout(Duration::from_millis(50));
            let now = self.clock.now();
            match received {
                Ok(Feed::Audio(buffer)) => {
                    converted.clear();
                    to_track_format(
                        &buffer,
                        channels,
                        &mut to_file,
                        &mut scratch,
                        &mut converted,
                    );
                    let frames = (converted.len() / channels) as u64;
                    let silence = timeline.place(buffer.at, frames, now);
                    self.silence(silence, &mut vad, &mut to_speech, &mut audio_ok);
                    self.audio(&converted, &mut vad, &mut to_speech, &mut audio_ok);
                }
                Ok(Feed::Paused(at)) => {
                    let silence = timeline.finish(at);
                    self.silence(silence, &mut vad, &mut to_speech, &mut audio_ok);
                    self.settle(&mut vad, &mut audio_ok);
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => break,
            }
            let silence = timeline.tick(self.clock.now());
            self.silence(silence, &mut vad, &mut to_speech, &mut audio_ok);
        }
        if let Some(&stop) = self.stop_at.get() {
            let silence = timeline.finish(stop);
            self.silence(silence, &mut vad, &mut to_speech, &mut audio_ok);
        }
        if let Some(vad) = &mut vad {
            let mut tail = Vec::new();
            to_speech.flush(&mut tail);
            let chunks = vad.feed(&tail).and_then(|mut chunks| {
                chunks.extend(vad.flush()?);
                Ok(chunks)
            });
            self.send_chunks(chunks);
        }
        if let Err(error) = self.writer.finish() {
            report(
                &self.events,
                EngineError::Audio(format!(
                    "finishing the {} track: {error}",
                    self.source.name()
                )),
            );
        }
        frames_to_duration(timeline.written(), opus_file::RATE)
    }

    /// The recording paused: store the speech so far and put the audio on
    /// disk. The VAD carries on from here when the recording resumes.
    fn settle(&mut self, vad: &mut Option<Box<dyn Vad>>, audio_ok: &mut bool) {
        if let Some(vad) = vad {
            let chunks = vad.flush();
            self.send_chunks(chunks);
        }
        if *audio_ok && let Err(error) = self.writer.flush() {
            *audio_ok = false;
            report(
                &self.events,
                EngineError::Audio(format!("saving the {} track: {error}", self.source.name())),
            );
        }
    }

    fn silence(
        &mut self,
        mut frames: u64,
        vad: &mut Option<Box<dyn Vad>>,
        to_speech: &mut Resampler,
        audio_ok: &mut bool,
    ) {
        let block = vec![
            0f32;
            usize::try_from(SILENCE_BLOCK).unwrap_or(0)
                * usize::from(self.channels.get())
        ];
        while frames > 0 {
            let n = frames.min(SILENCE_BLOCK);
            let samples = usize::try_from(n).unwrap_or(0) * usize::from(self.channels.get());
            self.audio(&block[..samples], vad, to_speech, audio_ok);
            frames -= n;
        }
    }

    /// Writes 48 kHz track-format samples and feeds the VAD.
    fn audio(
        &mut self,
        samples: &[f32],
        vad: &mut Option<Box<dyn Vad>>,
        to_speech: &mut Resampler,
        audio_ok: &mut bool,
    ) {
        if samples.is_empty() {
            return;
        }
        if *audio_ok && let Err(error) = self.writer.write(samples) {
            *audio_ok = false;
            report(
                &self.events,
                EngineError::Audio(format!("saving the {} track: {error}", self.source.name())),
            );
        }
        let Some(vad) = vad else {
            return;
        };
        let mut mono = Vec::with_capacity(samples.len() / usize::from(self.channels.get()));
        downmix(samples, usize::from(self.channels.get()), &mut mono);
        let mut speech = Vec::with_capacity(mono.len() / 3 + 1);
        to_speech.process(&mono, &mut speech);
        let chunks = vad.feed(&speech);
        self.send_chunks(chunks);
    }

    fn send_chunks(&self, chunks: Result<Vec<SpeechChunk>, BoxError>) {
        match chunks {
            Ok(chunks) => {
                for chunk in chunks {
                    // The transcriber only goes away if it failed to start;
                    // the audio is still being saved.
                    let _ = self.chunks.send(chunk);
                }
            }
            Err(error) => report(
                &self.events,
                EngineError::Transcription(format!("voice detection: {error}")),
            ),
        }
    }
}

/// Converts a device buffer to the track format: 48 kHz, `channels`
/// channels. `to_file` resamples devices that do not run at 48 kHz; it is
/// rebuilt if the device rate changes.
fn to_track_format(
    buffer: &Buffer,
    channels: usize,
    to_file: &mut Option<(u32, Resampler)>,
    scratch: &mut Vec<f32>,
    out: &mut Vec<f32>,
) {
    let rate = buffer.sample_rate_hz.get();
    let from = usize::from(buffer.channels.get());
    if rate == opus_file::RATE {
        remix(&buffer.samples, from, channels, out);
        return;
    }
    if to_file.as_ref().is_none_or(|(r, _)| *r != rate) {
        *to_file = Some((rate, Resampler::new(rate, opus_file::RATE)));
    }
    let Some((_, resampler)) = to_file else {
        return;
    };
    // Resample each channel of the remixed signal.
    scratch.clear();
    remix(&buffer.samples, from, channels, scratch);
    if channels == 1 {
        resampler.process(scratch, out);
        return;
    }
    // Stereo at a non-48 kHz rate: resample a mono mix and duplicate it.
    // Rare (S2 found 44.1 kHz only on mono devices), and speech is mono.
    let mut mono = Vec::with_capacity(scratch.len() / 2);
    downmix(scratch, channels, &mut mono);
    let mut at_48k = Vec::with_capacity(mono.len() * 2);
    resampler.process(&mono, &mut at_48k);
    out.extend(at_48k.iter().flat_map(|&s| [s, s]));
}

/// The transcriber thread: one model for both tracks, chunks in order.
/// Each segment is committed as soon as it is produced (D14).
pub fn transcribe(
    store: &Store,
    meeting: MeetingId,
    models: &dyn Models,
    compute: Compute,
    chunks: &Receiver<SpeechChunk>,
    events: &SyncSender<Event>,
    clock: &MeetingClock,
) {
    let mut transcriber = match models.transcriber(compute) {
        Ok(transcriber) => transcriber,
        Err(error) => {
            report(events, EngineError::Transcription(error.to_string()));
            // Keep draining so track workers never notice.
            for _ in chunks {}
            return;
        }
    };
    for chunk in chunks {
        let transcript = match transcriber.transcribe(&chunk) {
            Ok(transcript) => transcript,
            Err(error) => {
                report(events, EngineError::Transcription(error.to_string()));
                continue;
            }
        };
        if transcript.text.is_empty() {
            continue;
        }
        let span = match (transcript.words.first(), transcript.words.last()) {
            (Some(first), Some(last)) => Span::between(first.span.start, last.span.end()),
            _ => Span {
                start: chunk.start,
                len: frames_to_duration(chunk.samples.len() as u64, vad::RATE),
            },
        };
        // Live latency: how long after the speech ended its text is stored.
        log::debug!(
            "{} segment at {:.1} s, {:.2} s after its speech ended",
            chunk.source.name(),
            span.start.as_secs_f64(),
            clock.now().saturating_sub(span.end()).as_secs_f64()
        );
        match store.insert_segment(
            meeting,
            chunk.source,
            span,
            &transcript.text,
            &transcript.words,
        ) {
            Ok(segment) => {
                let _ = events.send(Event::Segment(segment));
            }
            Err(error) => report(events, EngineError::Store(error.to_string())),
        }
    }
}

/// Why processing stopped early.
#[derive(Debug)]
pub enum ProcessError {
    /// The engine is shutting down; the meeting stays `Processing` and is
    /// processed again on the next start.
    Cancelled,
    Failed(String),
}

impl<E: std::fmt::Display> From<E> for ProcessError {
    fn from(error: E) -> Self {
        Self::Failed(error.to_string())
    }
}

/// Diarized samples are fed in blocks of this length.
const DIARIZE_BLOCK: usize = 10 * vad::RATE as usize;

/// After the meeting: diarize the system track, attach speakers to its
/// segments, drop mic segments that repeat it (D16), and mark the meeting
/// `Ready`. The changes land in one transaction, so a failure or a retry
/// starts from the same state.
pub fn process(
    store: &Store,
    meeting: MeetingId,
    ended_at: SystemTime,
    diarizer: &mut dyn Diarizer,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(f32),
) -> Result<(), ProcessError> {
    let started_at = store
        .meeting(meeting)?
        .ok_or_else(|| ProcessError::Failed("the meeting no longer exists".into()))?
        .started_at;
    // The tracks hold recorded time only, without the pauses.
    let paused: Duration = store
        .pauses(meeting)?
        .iter()
        .filter_map(|pause| pause.length)
        .sum();
    let length = ended_at
        .duration_since(started_at)
        .unwrap_or_default()
        .saturating_sub(paused)
        .max(Duration::from_secs(1));
    let system = store
        .tracks(meeting)?
        .into_iter()
        .find(|track| track.source == Source::System)
        .map(|track| track.audio_path)
        .filter(|path| path.exists());
    let mut turns = Vec::new();
    if let Some(path) = system {
        turns = diarize_track(&path, length, diarizer, cancel, progress)?;
    }
    let turns = diarize::merge_turns(turns);
    let relabels = diarize::attach(&store.system_segments(meeting)?, &turns);
    let duplicates = dedupe::duplicates(&store.transcript(meeting)?);
    if cancel.load(Ordering::Relaxed) {
        return Err(ProcessError::Cancelled);
    }
    store.finish_processing(
        meeting,
        &Processed {
            relabels,
            duplicates,
        },
        ended_at,
    )?;
    progress(1.0);
    Ok(())
}

fn diarize_track(
    path: &Path,
    length: Duration,
    diarizer: &mut dyn Diarizer,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(f32),
) -> Result<Vec<diarize::Turn>, ProcessError> {
    let mut resampler = Resampler::new(opus_file::RATE, vad::RATE);
    let mut pending = Vec::with_capacity(DIARIZE_BLOCK * 2);
    let mut turns = Vec::new();
    let mut failure: Option<ProcessError> = None;
    let mut samples_fed = 0usize;
    let channels = usize::from(opus_file::channels(path)?);
    let mut mono = Vec::new();
    let mut feed = |block: &[f32], turns: &mut Vec<diarize::Turn>| -> Result<(), ProcessError> {
        if cancel.load(Ordering::Relaxed) {
            return Err(ProcessError::Cancelled);
        }
        turns.extend(diarizer.feed(block)?);
        samples_fed += block.len();
        #[expect(clippy::cast_precision_loss, reason = "a progress fraction")]
        let done = samples_fed as f32 / vad::RATE as f32 / length.as_secs_f32();
        progress(done.min(0.99));
        Ok(())
    };
    opus_file::read(path, &mut |samples| {
        mono.clear();
        downmix(samples, channels, &mut mono);
        resampler.process(&mono, &mut pending);
        while pending.len() >= DIARIZE_BLOCK {
            if let Err(error) = feed(&pending[..DIARIZE_BLOCK], &mut turns) {
                failure = Some(error);
                return ControlFlow::Break(());
            }
            pending.drain(..DIARIZE_BLOCK);
        }
        ControlFlow::Continue(())
    })?;
    if let Some(error) = failure {
        return Err(error);
    }
    resampler.flush(&mut pending);
    if !pending.is_empty() {
        feed(&pending, &mut turns)?;
    }
    turns.extend(diarizer.flush()?);
    Ok(turns)
}

/// Opus track sample rate, as recorded in the store.
pub const TRACK_RATE: NonZeroU32 = NonZeroU32::new(opus_file::RATE).unwrap();
