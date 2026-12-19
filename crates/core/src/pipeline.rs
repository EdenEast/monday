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
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, SyncSender, TryRecvError};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant, SystemTime};

use crate::BoxError;
use crate::Compute;
use crate::asr::{Parakeet, Transcriber, Transcript};
use crate::audio::opus_file::{self, OpusWriter};
use crate::audio::resample::{Resampler, downmix, remix};
use crate::audio::timeline::{Timeline, frames_to_duration};
use crate::capture::{Buffer, Feed};
use crate::cleanup::Cleaner;
use crate::clock::MeetingClock;
use crate::dedupe;
use crate::diarize::{self, Diarizer, Sortformer};
use crate::engine::{EngineError, Event};
use crate::meeting::{MeetingId, MeetingState, Source, Span};
use crate::models::{self, CleanupModel, ModelFile, Pack, SpeechEngine, SpeechModel};
use crate::store::{NewSegment, Processed, Store};
use crate::vad::{self, Chunker, ChunkerConfig, Silero, SpeechChunk, Vad};

/// Builds the models the pipeline runs. [`LocalModels`] is the real one;
/// tests substitute fakes.
pub trait Models: Send + Sync {
    /// Files that still need downloading to run `pack`. Recording needs
    /// none of the speech model's missing.
    fn missing(&self, pack: Pack) -> Vec<ModelFile>;
    fn vad(&self, source: Source) -> Result<Box<dyn Vad>, BoxError>;
    /// Speech-to-text with `speech`, run on `compute`.
    fn transcriber(
        &self,
        speech: SpeechModel,
        compute: Compute,
    ) -> Result<Box<dyn Transcriber>, BoxError>;
    /// Diarization, run on `compute`.
    fn diarizer(&self, compute: Compute) -> Result<Box<dyn Diarizer>, BoxError>;
    /// The dictation cleanup model `model`.
    fn cleaner(&self, model: CleanupModel) -> Result<Box<dyn Cleaner>, BoxError>;
}

/// The downloaded models in a models folder.
#[derive(Debug, Clone)]
pub struct LocalModels {
    pub dir: PathBuf,
}

impl Models for LocalModels {
    fn missing(&self, pack: Pack) -> Vec<ModelFile> {
        models::missing(&self.dir, pack)
    }

    fn vad(&self, source: Source) -> Result<Box<dyn Vad>, BoxError> {
        let silero = Silero::load(&models::VAD.local_path(&self.dir))?;
        Ok(Box::new(Chunker::new(
            silero,
            source,
            ChunkerConfig::default(),
        )))
    }

    fn transcriber(
        &self,
        speech: SpeechModel,
        compute: Compute,
    ) -> Result<Box<dyn Transcriber>, BoxError> {
        match speech.spec().engine {
            SpeechEngine::Onnx => Ok(Box::new(Parakeet::load(&self.dir, speech, compute)?)),
            SpeechEngine::Ggml => self.ggml(speech),
        }
    }

    fn diarizer(&self, compute: Compute) -> Result<Box<dyn Diarizer>, BoxError> {
        Ok(Box::new(Sortformer::load(&self.dir, compute)?))
    }

    #[cfg(feature = "cleanup")]
    fn cleaner(&self, model: CleanupModel) -> Result<Box<dyn Cleaner>, BoxError> {
        Ok(Box::new(crate::cleanup::llama::Llama::load(
            &self.dir, model,
        )?))
    }

    #[cfg(not(feature = "cleanup"))]
    fn cleaner(&self, _model: CleanupModel) -> Result<Box<dyn Cleaner>, BoxError> {
        Err("this build of Monday cannot clean up dictations".into())
    }
}

impl LocalModels {
    #[cfg(feature = "transcribe")]
    fn ggml(&self, speech: SpeechModel) -> Result<Box<dyn Transcriber>, BoxError> {
        let [file] = speech.files() else {
            return Err(format!("{speech} is not a single file").into());
        };
        let path = file.local_path(&self.dir);
        Ok(Box::new(crate::asr::ggml::Ggml::load(&path)?))
    }

    #[cfg(not(feature = "transcribe"))]
    #[expect(clippy::unused_self, reason = "as with the `transcribe` feature")]
    fn ggml(&self, speech: SpeechModel) -> Result<Box<dyn Transcriber>, BoxError> {
        Err(format!("this build of Monday cannot run {speech}").into())
    }
}

/// Reports a problem without ever blocking the audio path. Errors are rare;
/// if the UI is so far behind that the queue is full, the log has them.
fn report(events: &SyncSender<Event>, error: EngineError) {
    log::error!("{error}");
    let _ = events.try_send(Event::Error(error));
}

/// Work for the recording's transcriber thread.
pub(crate) enum TranscribeJob {
    /// A speech chunk from a meeting track.
    Meeting {
        chunk: SpeechChunk,
        /// Spoken while dictating during the recording (#64).
        dictation: bool,
    },
    /// A speech chunk from dictation while a meeting records (#64).
    /// Reuses the recording's loaded speech model so memory is not doubled.
    Dictation {
        chunk: SpeechChunk,
        reply: mpsc::Sender<Result<String, String>>,
    },
}

/// Tells the mic track worker when dictation starts or stops during a
/// recording (#64).
pub(crate) enum MicControl {
    StartDictation { sink: SyncSender<Feed> },
    StopDictation,
}

/// Everything one track worker needs.
pub struct TrackWorker {
    pub source: Source,
    pub buffers: Receiver<Feed>,
    pub writer: OpusWriter,
    /// Channels of the Opus file (1 or 2).
    pub channels: NonZeroU16,
    pub models: Arc<dyn Models>,
    pub(crate) chunks: Sender<TranscribeJob>,
    pub events: SyncSender<Event>,
    pub clock: Arc<MeetingClock>,
    /// Set when the recording stops, so the track is padded to the end.
    pub stop_at: Arc<OnceLock<Duration>>,
    /// Dictation start/stop signals for the mic track; `None` for system.
    pub(crate) control: Option<Receiver<MicControl>>,
    /// Whether dictation during a meeting is recorded into the mic track.
    pub(crate) record_dictation: Arc<AtomicBool>,
}

/// Silence is written and analysed in blocks of this many frames.
const SILENCE_BLOCK: u64 = 4_800;

impl TrackWorker {
    /// Runs until capture closes the buffer channel. Returns the track's
    /// length.
    pub fn run(mut self) -> Duration {
        let mut speech = match self.models.vad(self.source) {
            Ok(vad) => Some(SpeechPath::new(vad)),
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
        let mut audio_ok = true;
        let mut converted = Vec::new();
        let mut scratch = Vec::new();
        let mut muted = Vec::new();
        let mut dictation_tap: Option<SyncSender<Feed>> = None;
        let mut recording_dictation = false;

        loop {
            self.drain_control(&mut dictation_tap, &mut recording_dictation, &mut speech);
            let received = self.buffers.recv_timeout(Duration::from_millis(50));
            self.drain_control(&mut dictation_tap, &mut recording_dictation, &mut speech);
            let now = self.clock.now();
            match received {
                Ok(Feed::Audio(buffer)) => {
                    let mut in_dictation = false;
                    if let Some(tap) = &dictation_tap {
                        // Never block the audio path if dictation falls behind.
                        let _ = tap.try_send(Feed::Audio(buffer.clone()));
                        let want_record = self.record_dictation.load(Ordering::Relaxed);
                        if want_record != recording_dictation {
                            self.settle_speech(&mut speech, recording_dictation);
                            recording_dictation = want_record;
                        }
                        in_dictation = true;
                    }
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
                    self.silence(silence, &mut speech, &mut audio_ok, recording_dictation);
                    if in_dictation && !recording_dictation {
                        muted.clear();
                        muted.resize(converted.len(), 0.0);
                        self.audio(&muted, &mut speech, &mut audio_ok, false);
                    } else {
                        self.audio(&converted, &mut speech, &mut audio_ok, recording_dictation);
                    }
                }
                Ok(Feed::Paused(at)) => {
                    // Dropping the tap closes dictation's stream cleanly.
                    let _ = dictation_tap.take();
                    let silence = timeline.finish(at);
                    self.silence(silence, &mut speech, &mut audio_ok, recording_dictation);
                    self.settle(&mut speech, &mut audio_ok, recording_dictation);
                    recording_dictation = false;
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => break,
            }
            let silence = timeline.tick(self.clock.now());
            self.silence(silence, &mut speech, &mut audio_ok, recording_dictation);
        }
        drop(dictation_tap);
        if let Some(&stop) = self.stop_at.get() {
            let silence = timeline.finish(stop);
            self.silence(silence, &mut speech, &mut audio_ok, recording_dictation);
        }
        if let Some(speech) = &mut speech {
            let chunks = speech.finish();
            self.send_chunks(chunks, recording_dictation);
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

    fn drain_control(
        &self,
        dictation_tap: &mut Option<SyncSender<Feed>>,
        recording_dictation: &mut bool,
        speech: &mut Option<SpeechPath>,
    ) {
        let Some(control) = &self.control else {
            return;
        };
        loop {
            match control.try_recv() {
                Ok(MicControl::StartDictation { sink }) => {
                    self.settle_speech(speech, *recording_dictation);
                    *dictation_tap = Some(sink);
                    *recording_dictation = self.record_dictation.load(Ordering::Relaxed);
                }
                Ok(MicControl::StopDictation) => {
                    if dictation_tap.take().is_some() {
                        self.settle_speech(speech, *recording_dictation);
                        *recording_dictation = false;
                    }
                }
                Err(TryRecvError::Empty | TryRecvError::Disconnected) => break,
            }
        }
    }

    fn settle_speech(&self, speech: &mut Option<SpeechPath>, dictation: bool) {
        if let Some(speech) = speech {
            let chunks = speech.settle();
            self.send_chunks(chunks, dictation);
        }
    }

    /// The recording paused: store the speech so far and put the audio on
    /// disk. The VAD carries on from here when the recording resumes.
    fn settle(&mut self, speech: &mut Option<SpeechPath>, audio_ok: &mut bool, dictation: bool) {
        self.settle_speech(speech, dictation);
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
        speech: &mut Option<SpeechPath>,
        audio_ok: &mut bool,
        dictation: bool,
    ) {
        let block = vec![
            0f32;
            usize::try_from(SILENCE_BLOCK).unwrap_or(0)
                * usize::from(self.channels.get())
        ];
        while frames > 0 {
            let n = frames.min(SILENCE_BLOCK);
            let samples = usize::try_from(n).unwrap_or(0) * usize::from(self.channels.get());
            self.audio(&block[..samples], speech, audio_ok, dictation);
            frames -= n;
        }
    }

    /// Writes 48 kHz track-format samples and feeds the VAD.
    fn audio(
        &mut self,
        samples: &[f32],
        speech: &mut Option<SpeechPath>,
        audio_ok: &mut bool,
        dictation: bool,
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
        if let Some(speech) = speech {
            let chunks = speech.feed(samples, usize::from(self.channels.get()));
            self.send_chunks(chunks, dictation);
        }
    }

    fn send_chunks(&self, chunks: Result<Vec<SpeechChunk>, BoxError>, dictation: bool) {
        let dictation = dictation && self.source == Source::Mic;
        match chunks {
            Ok(chunks) => {
                for chunk in chunks {
                    // The transcriber only goes away if it failed to start;
                    // the audio is still being saved.
                    let _ = self
                        .chunks
                        .send(TranscribeJob::Meeting { chunk, dictation });
                }
            }
            Err(error) => report(
                &self.events,
                EngineError::Transcription(format!("voice detection: {error}")),
            ),
        }
    }
}

/// A track's way from audio to speech chunks: a mono mix of its 48 kHz
/// audio, resampled to 16 kHz and cut by the VAD. Recordings and imports
/// share it, so both chunk speech the same way.
pub(crate) struct SpeechPath {
    vad: Box<dyn Vad>,
    to_speech: Resampler,
    mono: Vec<f32>,
    speech: Vec<f32>,
}

impl SpeechPath {
    pub(crate) fn new(vad: Box<dyn Vad>) -> Self {
        Self {
            vad,
            to_speech: Resampler::new(opus_file::RATE, vad::RATE),
            mono: Vec::new(),
            speech: Vec::new(),
        }
    }

    /// Feeds interleaved 48 kHz samples with `channels` channels. Returns
    /// the chunks that ended within them.
    pub(crate) fn feed(
        &mut self,
        samples: &[f32],
        channels: usize,
    ) -> Result<Vec<SpeechChunk>, BoxError> {
        self.mono.clear();
        downmix(samples, channels, &mut self.mono);
        self.speech.clear();
        self.to_speech.process(&self.mono, &mut self.speech);
        self.vad.feed(&self.speech)
    }

    /// Ends the open chunk, as at a pause. Feeding may carry on afterwards.
    pub(crate) fn settle(&mut self) -> Result<Vec<SpeechChunk>, BoxError> {
        self.vad.flush()
    }

    /// The end of the track: the resampler's tail and the last chunk.
    pub(crate) fn finish(&mut self) -> Result<Vec<SpeechChunk>, BoxError> {
        self.speech.clear();
        self.to_speech.flush(&mut self.speech);
        let mut chunks = self.vad.feed(&self.speech)?;
        chunks.extend(self.vad.flush()?);
        Ok(chunks)
    }
}

/// Converts a device buffer to the track format: 48 kHz, `channels`
/// channels. `to_file` resamples devices that do not run at 48 kHz; it is
/// rebuilt if the device rate changes.
pub(crate) fn to_track_format(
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
/// Each segment is committed as soon as it is produced (D14). `load` builds
/// the model here, so its load time does not hold up the recording start.
pub(crate) fn transcribe(
    store: &Store,
    meeting: MeetingId,
    load: impl FnOnce() -> Result<Box<dyn Transcriber>, BoxError>,
    chunks: &Receiver<TranscribeJob>,
    events: &SyncSender<Event>,
    clock: &MeetingClock,
) {
    let mut transcriber = match load() {
        Ok(transcriber) => transcriber,
        Err(error) => {
            let message = error.to_string();
            report(events, EngineError::Transcription(message.clone()));
            // Keep draining so track workers and dictation never hang.
            for job in chunks {
                if let TranscribeJob::Dictation { reply, .. } = job {
                    let _ = reply.send(Err(message.clone()));
                }
            }
            return;
        }
    };
    for job in chunks {
        match job {
            TranscribeJob::Meeting { chunk, dictation } => {
                let transcript = match transcriber.transcribe(&chunk) {
                    Ok(transcript) => transcript,
                    Err(error) => {
                        report(events, EngineError::Transcription(error.to_string()));
                        continue;
                    }
                };
                let Some(line) = segment(&chunk, transcript) else {
                    continue;
                };
                // Live latency: how long after the speech ended its text is stored.
                log::debug!(
                    "{} segment at {:.1} s, {:.2} s after its speech ended",
                    chunk.source.name(),
                    line.span.start.as_secs_f64(),
                    clock.now().saturating_sub(line.span.end()).as_secs_f64()
                );
                let inserted = if dictation && chunk.source == Source::Mic {
                    store.insert_dictation_segment(meeting, line.span, &line.text, &line.words)
                } else {
                    store.insert_segment(meeting, chunk.source, line.span, &line.text, &line.words)
                };
                match inserted {
                    Ok(segment) => {
                        let _ = events.send(Event::Segment(segment));
                    }
                    Err(error) => report(events, EngineError::Store(error.to_string())),
                }
            }
            TranscribeJob::Dictation { chunk, reply } => {
                let outcome = transcriber
                    .transcribe(&chunk)
                    .map(|t| t.text)
                    .map_err(|e| e.to_string());
                let _ = reply.send(outcome);
            }
        }
    }
}

/// A chunk's transcript as a transcript line, placed on the meeting clock
/// from its first word to its last, or over the whole chunk if it has no
/// word times. `None` if nothing was said.
pub(crate) fn segment(chunk: &SpeechChunk, transcript: Transcript) -> Option<NewSegment> {
    if transcript.text.is_empty() {
        return None;
    }
    let span = match (transcript.words.first(), transcript.words.last()) {
        (Some(first), Some(last)) => Span::between(first.span.start, last.span.end()),
        _ => Span {
            start: chunk.start,
            len: frames_to_duration(chunk.samples.len() as u64, vad::RATE),
        },
    };
    Some(NewSegment {
        span,
        text: transcript.text,
        words: transcript.words,
    })
}

/// Why processing stopped early.
#[derive(Debug)]
pub enum ProcessError {
    /// Asked to stop: the engine is shutting down, or an import was
    /// cancelled. The caller decides what happens to the meeting.
    Cancelled,
    Failed(String),
}

impl<E: std::fmt::Display> From<E> for ProcessError {
    fn from(error: E) -> Self {
        Self::Failed(error.to_string())
    }
}

/// Processing and import progress is reported at most this often.
pub(crate) const PROGRESS_EVERY: Duration = Duration::from_millis(250);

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
        // As far as the audio goes, which can run a little past the clock.
        let audio = opus_file::longest([&path]);
        let window = Span::between(Duration::ZERO, length.max(audio));
        turns = diarize_track(&path, window, diarizer, cancel, progress)?;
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

/// Diarizes a stopped meeting. Returns its outcome for the caller to send:
/// `MeetingReady`, or `MeetingFailed` with the meeting marked `Failed`.
/// Returns `None` when cancelled; the meeting then stays `Processing`.
pub(crate) fn diarize_meeting(
    store: &Store,
    models: &dyn Models,
    meeting: MeetingId,
    ended_at: SystemTime,
    compute: Compute,
    events: &SyncSender<Event>,
    cancel: &AtomicBool,
) -> Option<Event> {
    let _ = events.send(Event::Processing {
        meeting,
        progress: 0.0,
    });
    let mut last = Instant::now();
    let result = models
        .diarizer(compute)
        .map_err(|error| ProcessError::Failed(error.to_string()))
        .and_then(|mut diarizer| {
            process(
                store,
                meeting,
                ended_at,
                diarizer.as_mut(),
                cancel,
                &mut |progress| {
                    if last.elapsed() >= PROGRESS_EVERY {
                        last = Instant::now();
                        let _ = events.send(Event::Processing { meeting, progress });
                    }
                },
            )
        });
    match result {
        Ok(()) => Some(Event::MeetingReady { meeting }),
        Err(ProcessError::Cancelled) => None,
        Err(ProcessError::Failed(error)) => {
            log::error!("processing meeting {meeting} failed: {error}");
            let failed = MeetingState::Failed {
                ended_at,
                error: error.clone(),
            };
            if let Err(store_error) = store.set_state(meeting, &failed) {
                log::error!("could not record the failure: {store_error}");
            }
            Some(Event::MeetingFailed { meeting, error })
        }
    }
}

/// Diarizes `window` of a track, or less if the track ends sooner.
/// Returns turns on the meeting clock. `progress` runs from 0 to 1 across
/// the window.
pub(crate) fn diarize_track(
    path: &Path,
    window: Span,
    diarizer: &mut dyn Diarizer,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(f32),
) -> Result<Vec<diarize::Turn>, ProcessError> {
    let mut reader = opus_file::Reader::open(path, window.start)?;
    let channels = usize::from(reader.channels());
    let wanted = usize::try_from(window.len.as_micros() * u128::from(opus_file::RATE) / 1_000_000)
        .unwrap_or(usize::MAX)
        .saturating_mul(channels);
    let mut resampler = Resampler::new(opus_file::RATE, vad::RATE);
    let mut pending = Vec::with_capacity(DIARIZE_BLOCK * 2);
    let mut turns = Vec::new();
    let mut samples_fed = 0usize;
    let mut mono = Vec::new();
    let mut feed = |block: &[f32], turns: &mut Vec<diarize::Turn>| -> Result<(), ProcessError> {
        if cancel.load(Ordering::Relaxed) {
            return Err(ProcessError::Cancelled);
        }
        turns.extend(diarizer.feed(block)?);
        samples_fed += block.len();
        #[expect(clippy::cast_precision_loss, reason = "a progress fraction")]
        let done = samples_fed as f32 / vad::RATE as f32 / window.len.as_secs_f32().max(0.001);
        progress(done.min(0.99));
        Ok(())
    };
    let mut read = 0;
    while read < wanted
        && let Some(samples) = reader.next_samples()
    {
        let samples = &samples[..samples.len().min(wanted - read)];
        read += samples.len();
        mono.clear();
        downmix(samples, channels, &mut mono);
        resampler.process(&mono, &mut pending);
        while pending.len() >= DIARIZE_BLOCK {
            feed(&pending[..DIARIZE_BLOCK], &mut turns)?;
            pending.drain(..DIARIZE_BLOCK);
        }
    }
    resampler.flush(&mut pending);
    if !pending.is_empty() {
        feed(&pending, &mut turns)?;
    }
    turns.extend(diarizer.flush()?);
    // The diarizer counts from the start of the window.
    for turn in &mut turns {
        turn.span.start += window.start;
    }
    Ok(turns)
}

/// Opus track sample rate, as recorded in the store.
pub const TRACK_RATE: NonZeroU32 = NonZeroU32::new(opus_file::RATE).unwrap();
