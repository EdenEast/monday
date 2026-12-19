//! Dictation: speech from the microphone becomes text, which the UI
//! pastes into whichever app has focus. This module only makes the text.
//!
//! A dictation is not a meeting. It opens the microphone alone, creates no
//! meeting, saves no audio and separates no speakers. Its thread keeps the
//! speech model loaded between dictations, since loading takes about 1.5 s,
//! and unloads it after an idle time if the UI asks for that.
//!
//! While listening, the VAD cuts speech into chunks as in a recording, and
//! each chunk is transcribed as soon as it ends. So a long dictation is
//! mostly text by the time it stops. Buffers wait in the capture queue
//! (about 5 s) while a chunk is transcribed or the model loads, so no
//! speech is lost meanwhile.
//!
//! When cleanup is on, a local language model then tidies the whole text
//! (see [`crate::cleanup`]). It loads on demand, unloads after 5 minutes
//! idle (or sooner if the speech model unloads first), and reloads on the
//! next dictation. If cleanup fails, the text is pasted as it was heard.
//!
//! The word list, fixes and snippets both, is applied last, to the whole
//! text: a phrase split across two chunks still matches, and the model
//! never rewrites a snippet.
//!
//! The same thread hears command mode's spoken instruction (#82). That is
//! never cleaned up, and gets the word list's fixes but not its snippets.

use std::fmt;
use std::io;
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, SyncSender, TryRecvError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use crate::BoxError;
use crate::Compute;
use crate::asr::Transcriber;
use crate::audio::resample::Resampler;
use crate::capture::{self, Buffer, Capture, CaptureSource, Feed, Notice, Sinks};
use crate::cleanup::{Cleaner, Cleanup};
use crate::engine::Event;
use crate::meeting::Source;
use crate::memory;
use crate::models::{CleanupModel, SpeechModel};
use crate::pipeline::{self, Models, SpeechPath, TranscribeJob};
use crate::store::Store;
use crate::vad::SpeechChunk;
use crate::word_list::Use;

/// How often the microphone's level is reported while listening.
const LEVEL_EVERY: Duration = Duration::from_millis(50);
/// How long to wait for audio before looking for requests again.
const POLL: Duration = Duration::from_millis(20);
/// How long the cleanup model stays loaded when unused. S1-mini reloads in
/// about 0.3 s, so unloading it sooner than the speech model frees its RAM
/// without noticeable delay (#78). Qwen 3.5 4B needs about 5 s, which pass
/// while the user talks.
const CLEANER_IDLE: Duration = Duration::from_mins(5);

/// What a dictation is doing, in the order it happens.
#[derive(Debug, Clone, PartialEq)]
pub enum DictationEvent {
    /// The microphone is open. While `loading`, the speech model is loading
    /// and speech is kept until it is ready; `Listening { loading: false }`
    /// follows.
    Listening { loading: bool },
    /// How loud the microphone is, from 0 (silence) to 1, many times a
    /// second while listening.
    Level(f32),
    /// The microphone is closed and the last speech is being transcribed.
    Transcribing,
    /// The text is being tidied by the cleanup model.
    Cleaning,
    /// What was said, with the word list applied. Empty if no speech was
    /// heard.
    Done { text: String },
    /// Stopped on request. Nothing was kept.
    Cancelled,
    /// Nothing was kept.
    Failed(DictationError),
}

/// Why a dictation failed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DictationError {
    /// A meeting is still starting. Try again once it starts.
    MeetingRecording,
    /// The speech models are not downloaded yet.
    ModelsMissing,
    /// There is no microphone, or it could not be opened.
    NoMic(String),
    /// The speech model could not load or transcribe.
    Transcription(String),
}

impl fmt::Display for DictationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MeetingRecording => f.write_str("a meeting is recording"),
            Self::ModelsMissing => f.write_str("the speech models are not downloaded yet"),
            Self::NoMic(why) => write!(f, "no microphone: {why}"),
            Self::Transcription(why) => write!(f, "transcription failed: {why}"),
        }
    }
}

impl std::error::Error for DictationError {}

/// Where dictation gets its microphone audio.
pub(crate) enum AudioInput {
    /// Opens the microphone directly (outside a meeting, or while paused).
    Capture(Arc<dyn CaptureSource>),
    /// Taps the active recording's microphone stream (#64).
    Tap {
        buffers: Receiver<Feed>,
        /// Notifies the mic track worker when dictation closes.
        stop: Box<dyn FnOnce() + Send>,
    },
}

/// Work for the dictation thread.
pub(crate) enum Request {
    /// Opens the microphone (or taps the meeting's mic) and listens until
    /// `Stop` or `Cancel`.
    Start {
        input: AudioInput,
        speech: SpeechModel,
        compute: Compute,
        /// Reuses the active recording's transcriber thread when present (#64).
        transcriber: Option<Sender<TranscribeJob>>,
        /// Tidies the text with this model and style; `None` leaves it as
        /// heard.
        cleanup: Option<Cleanup>,
        /// Which rules of the word list apply.
        words: Use,
    },
    /// Closes the microphone and reports what was said.
    Stop,
    /// Closes the microphone and keeps nothing.
    Cancel,
    /// Unloads the model after this long unused; `None` keeps it loaded.
    Keep(Option<Duration>),
    /// Unloads the models now, to free their memory for a recording.
    Unload,
    /// Unloads the cleanup model, which is no longer used.
    UnloadCleaner,
}

/// The dictation thread. Dropping it ends the thread without waiting.
pub(crate) struct Dictation {
    requests: Sender<Request>,
    thread: JoinHandle<()>,
}

impl Dictation {
    pub(crate) fn start(
        models: Arc<dyn Models>,
        store: Store,
        keep: Option<Duration>,
        events: SyncSender<Event>,
    ) -> io::Result<Self> {
        let (requests, inbox) = mpsc::channel();
        let worker = Worker {
            models,
            store,
            requests: inbox,
            events,
            keep,
            last_used: None,
            model: None,
            cleaner: None,
        };
        let thread = thread::Builder::new()
            .name("dictation".into())
            .spawn(move || worker.run())?;
        Ok(Self { requests, thread })
    }

    pub(crate) fn send(&self, request: Request) {
        if self.requests.send(request).is_err() {
            log::error!("the dictation thread has stopped");
        }
    }

    /// Cancels any dictation and waits for the thread to end.
    pub(crate) fn shut_down(self) {
        let Self { requests, thread } = self;
        drop(requests);
        if thread.join().is_err() {
            log::error!("the dictation thread panicked");
        }
    }
}

/// How a dictation ended without text.
enum End {
    Cancelled,
    Failed(DictationError),
    /// The engine is shutting down.
    Quit,
}

struct Worker {
    models: Arc<dyn Models>,
    /// Where the word list is read from.
    store: Store,
    requests: Receiver<Request>,
    events: SyncSender<Event>,
    keep: Option<Duration>,
    /// When a dictation last ended while a model remained loaded.
    last_used: Option<Instant>,
    /// The loaded model, which one it is and where it runs.
    model: Option<(SpeechModel, Compute, Box<dyn Transcriber>)>,
    /// The loaded cleanup model, and which one it is.
    cleaner: Option<(CleanupModel, Box<dyn Cleaner>)>,
}

impl Worker {
    /// Effective idle limit for the cleanup model: [`CLEANER_IDLE`], or `keep`
    /// when the speech timeout is shorter.
    fn cleaner_limit(&self) -> Duration {
        self.keep
            .map_or(CLEANER_IDLE, |keep| keep.min(CLEANER_IDLE))
    }

    /// How long to wait before the next scheduled unload, if any model is loaded.
    fn next_unload(&self, now: Instant) -> Option<Duration> {
        let since = self.last_used?;
        let elapsed = now.saturating_duration_since(since);
        let speech_wait = self
            .model
            .is_some()
            .then_some(self.keep)
            .flatten()
            .map(|keep| keep.saturating_sub(elapsed));
        let cleaner_wait = self
            .cleaner
            .is_some()
            .then(|| self.cleaner_limit().saturating_sub(elapsed));
        match (speech_wait, cleaner_wait) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (Some(a), None) | (None, Some(a)) => Some(a),
            (None, None) => None,
        }
    }

    /// Unloads whichever models have been idle past their timeout.
    fn unload_expired(&mut self, now: Instant) {
        let Some(since) = self.last_used else {
            return;
        };
        let elapsed = now.saturating_duration_since(since);
        if self.model.is_some()
            && let Some(keep) = self.keep
            && elapsed >= keep
        {
            log::info!("dictation unused for {keep:?}: unloading its models");
            self.unload();
            return;
        }
        if self.cleaner.is_some() {
            let limit = self.cleaner_limit();
            if elapsed >= limit {
                log::info!("dictation cleanup unused for {limit:?}: unloading cleanup model");
                self.unload_cleaner();
            }
        }
    }

    fn run(mut self) {
        loop {
            let wait = self.next_unload(Instant::now());
            let request = match wait {
                Some(timeout) => match self.requests.recv_timeout(timeout) {
                    Ok(request) => request,
                    Err(RecvTimeoutError::Timeout) => {
                        self.unload_expired(Instant::now());
                        continue;
                    }
                    Err(RecvTimeoutError::Disconnected) => return,
                },
                None => match self.requests.recv() {
                    Ok(request) => request,
                    Err(_) => return,
                },
            };
            match request {
                Request::Start {
                    input,
                    speech,
                    compute,
                    transcriber,
                    cleanup,
                    words,
                } => {
                    let event = match self.dictate(
                        input,
                        speech,
                        compute,
                        transcriber.as_ref(),
                        cleanup,
                        words,
                    ) {
                        Ok(text) => DictationEvent::Done { text },
                        Err(End::Cancelled) => DictationEvent::Cancelled,
                        Err(End::Failed(error)) => DictationEvent::Failed(error),
                        Err(End::Quit) => return,
                    };
                    if self.model.is_some() || self.cleaner.is_some() {
                        self.last_used = Some(Instant::now());
                    }
                    self.emit(event);
                    // Reclaim temporary inference buffers after emitting so
                    // pasting never waits on glibc arena trimming.
                    if cleanup.is_none() {
                        memory::reclaim();
                    }
                }
                // Nothing is listening.
                Request::Stop | Request::Cancel => {}
                Request::Keep(keep) => self.keep = keep,
                Request::Unload => self.unload(),
                Request::UnloadCleaner => self.unload_cleaner(),
            }
        }
    }

    fn unload(&mut self) {
        self.model = None;
        self.cleaner = None;
        self.last_used = None;
    }

    fn unload_cleaner(&mut self) {
        self.cleaner = None;
        if self.model.is_none() {
            self.last_used = None;
        }
    }

    fn emit(&self, event: DictationEvent) {
        // The UI may have dropped its receiver while quitting; that is fine.
        let _ = self.events.send(Event::Dictation(event));
    }

    /// One dictation, from opening the microphone to its text.
    fn dictate(
        &mut self,
        input: AudioInput,
        speech_model: SpeechModel,
        compute: Compute,
        transcriber: Option<&Sender<TranscribeJob>>,
        cleanup: Option<Cleanup>,
        words: Use,
    ) -> Result<String, End> {
        if transcriber.is_none()
            && self
                .model
                .as_ref()
                .is_some_and(|(model, runs_on, _)| (*model, *runs_on) != (speech_model, compute))
        {
            self.model = None;
        }
        let loading = transcriber.is_none() && self.model.is_none();
        self.emit(DictationEvent::Listening { loading });
        let mut mic = Mic::open(input).map_err(|e| End::Failed(DictationError::NoMic(e)))?;
        let vad = self.models.vad(Source::Mic).map_err(|error| {
            End::Failed(DictationError::Transcription(format!(
                "voice detection unavailable: {error}"
            )))
        })?;
        let mut speech = Speech::new(SpeechPath::new(vad));
        if loading {
            let started = Instant::now();
            let model = self
                .models
                .transcriber(speech_model, compute)
                .map_err(|e| End::Failed(DictationError::Transcription(e.to_string())))?;
            log::info!(
                "dictation: speech model loaded in {:.1} s",
                started.elapsed().as_secs_f64()
            );
            self.model = Some((speech_model, compute, model));
        }
        // Only one may be loaded at a time, so another model goes first.
        if self.cleaner.as_ref().map(|(model, _)| *model) != cleanup.map(|c| c.model) {
            self.cleaner = None;
        }
        if let Some(cleanup) = cleanup
            && self.cleaner.is_none()
        {
            self.load_cleaner(cleanup.model);
        }
        if loading {
            self.emit(DictationEvent::Listening { loading: false });
        }
        // The microphone is open, and its audio waits in the queue meanwhile.
        if let (Some(cleanup), Some((_, cleaner))) = (cleanup, &mut self.cleaner)
            && let Err(error) = cleaner.prepare(cleanup.style)
        {
            log::warn!("dictation: the cleanup model could not get ready: {error}");
        }

        let mut texts = Vec::new();
        let mut level = Level::default();
        // A stop may be taken while a chunk is transcribed; it still ends
        // the listening.
        let mut stopped = false;
        while !stopped && !self.poll()? {
            if let Some(reason) = mic.missing() {
                return Err(End::Failed(DictationError::NoMic(reason)));
            }
            match mic.buffers.recv_timeout(POLL) {
                Ok(Feed::Audio(buffer)) => {
                    level.add(&buffer.samples);
                    let chunks = speech.feed(&buffer)?;
                    stopped = self.transcribe(chunks, &mut texts, transcriber)?;
                }
                Ok(Feed::Paused(_)) | Err(RecvTimeoutError::Timeout) => {}
                // The source ran out, as a replayed file or stopped meeting does.
                Err(RecvTimeoutError::Disconnected) => break,
            }
            if let Some(loudness) = level.due() {
                // Never wait for the UI over a level.
                let _ = self
                    .events
                    .try_send(Event::Dictation(DictationEvent::Level(loudness)));
            }
        }

        self.emit(DictationEvent::Transcribing);
        let stopped = Instant::now();
        for feed in mic.close() {
            if let Feed::Audio(buffer) = feed {
                let chunks = speech.feed(&buffer)?;
                self.transcribe(chunks, &mut texts, transcriber)?;
            }
        }
        let chunks = speech.finish()?;
        self.transcribe(chunks, &mut texts, transcriber)?;
        // A cancel that came during the last chunk still wins.
        self.poll()?;
        log::info!(
            "dictation: {} chunks, text ready {:.2} s after stopping",
            texts.len(),
            stopped.elapsed().as_secs_f64()
        );
        let text = self.clean(texts.join(" "), cleanup);
        // A cancel that came during cleanup still wins.
        self.poll()?;
        // A list that cannot be read must not lose what was said.
        match self.store.word_list() {
            Ok(list) => Ok(list.apply(&text, words)),

            Err(error) => {
                log::warn!("dictation: could not read the word list: {error}");
                Ok(text)
            }
        }
    }

    /// Loads the cleanup model. If it cannot load, dictation goes on without
    /// it, and the next dictation tries again.
    fn load_cleaner(&mut self, model: CleanupModel) {
        let started = Instant::now();
        match self.models.cleaner(model) {
            Ok(cleaner) => {
                log::info!(
                    "dictation: {model} loaded in {:.1} s",
                    started.elapsed().as_secs_f64()
                );
                self.cleaner = Some((model, cleaner));
            }
            Err(error) => log::warn!("dictation: no cleanup, the model did not load: {error}"),
        }
    }

    /// `text` tidied as `cleanup` says. Text that cannot be tidied is kept as
    /// it was heard, so cleanup never loses a dictation. Empty if it was only
    /// filler, such as "um".
    fn clean(&mut self, text: String, cleanup: Option<Cleanup>) -> String {
        let (Some(cleanup), Some((_, cleaner))) = (cleanup, &mut self.cleaner) else {
            return text;
        };
        if text.is_empty() {
            return text;
        }
        let _ = self.events.send(Event::Dictation(DictationEvent::Cleaning));
        let started = Instant::now();
        match cleaner.clean(&text, cleanup.style) {
            Ok(tidied) => {
                log::info!(
                    "dictation: cleaned up in {:.2} s",
                    started.elapsed().as_secs_f64()
                );
                tidied
            }
            Err(error) => {
                log::warn!("dictation: cleanup failed, keeping the text as heard: {error}");
                text
            }
        }
    }

    /// Takes the requests that arrived while listening. True on `Stop`.
    fn poll(&mut self) -> Result<bool, End> {
        loop {
            match self.requests.try_recv() {
                Ok(Request::Stop) => return Ok(true),
                Ok(Request::Cancel) => return Err(End::Cancelled),
                Ok(Request::Keep(keep)) => self.keep = keep,
                // Cleanup turned off, or another model picked, mid-dictation:
                // this one is pasted as heard, and the model's file is free
                // to delete.
                Ok(Request::UnloadCleaner) => self.cleaner = None,
                // One dictation at a time; a recording cancels first.
                Ok(Request::Start { .. } | Request::Unload) => {}
                Err(TryRecvError::Empty) => return Ok(false),
                Err(TryRecvError::Disconnected) => return Err(End::Quit),
            }
        }
    }

    /// Transcribes chunks into `texts`. A cancel stops it between chunks.
    /// True if a stop was taken meanwhile, which the caller must act on.
    fn transcribe(
        &mut self,
        chunks: Vec<SpeechChunk>,
        texts: &mut Vec<String>,
        shared: Option<&Sender<TranscribeJob>>,
    ) -> Result<bool, End> {
        let mut stopped = false;
        for chunk in chunks {
            stopped |= self.poll()?;
            let text = if let Some(tx) = shared {
                let (reply_tx, reply_rx) = mpsc::channel();
                tx.send(TranscribeJob::Dictation {
                    chunk,
                    reply: reply_tx,
                })
                .map_err(|_| {
                    End::Failed(DictationError::Transcription(
                        "the recording transcriber stopped".into(),
                    ))
                })?;
                loop {
                    match reply_rx.recv_timeout(POLL) {
                        Ok(Ok(text)) => break text,
                        Ok(Err(why)) => return Err(End::Failed(DictationError::Transcription(why))),
                        Err(RecvTimeoutError::Timeout) => {
                            stopped |= self.poll()?;
                        }
                        Err(RecvTimeoutError::Disconnected) => {
                            return Err(End::Failed(DictationError::Transcription(
                                "the recording transcriber stopped".into(),
                            )));
                        }
                    }
                }
            } else {
                let Some((_, _, model)) = &mut self.model else {
                    return Err(End::Failed(DictationError::Transcription(
                        "the speech model is not loaded".into(),
                    )));
                };
                model
                    .transcribe(&chunk)
                    .map_err(|e| End::Failed(DictationError::Transcription(e.to_string())))?
                    .text
            };
            if !text.is_empty() {
                texts.push(text);
            }
        }
        Ok(stopped)
    }
}

/// The open microphone, or a tap on the meeting's microphone.
struct Mic {
    capture: Option<Box<dyn Capture>>,
    stop_tap: Option<Box<dyn FnOnce() + Send>>,
    buffers: Receiver<Feed>,
    notices: Option<Receiver<Notice>>,
}

impl Mic {
    fn open(input: AudioInput) -> Result<Self, String> {
        match input {
            AudioInput::Capture(source) => {
                let (mic, buffers) = mpsc::sync_channel(capture::DICTATION_QUEUE);
                let (system, ignored) = mpsc::sync_channel(capture::QUEUE);
                let (notices, notice_inbox) = mpsc::channel();
                // A source that cannot leave the system track out sends it audio
                // anyway. Taking it keeps that source from waiting on a full queue.
                thread::Builder::new()
                    .name("dictation-ignored".into())
                    .spawn(move || ignored.iter().for_each(drop))
                    .map_err(|e| e.to_string())?;
                let sinks = Sinks {
                    mic,
                    system,
                    notices,
                };
                let capture = source
                    .start_mic(Instant::now(), sinks)
                    .map_err(|e| e.to_string())?;
                Ok(Self {
                    capture: Some(capture),
                    stop_tap: None,
                    buffers,
                    notices: Some(notice_inbox),
                })
            }
            AudioInput::Tap { buffers, stop } => Ok(Self {
                capture: None,
                stop_tap: Some(stop),
                buffers,
                notices: None,
            }),
        }
    }

    /// Why the microphone is missing, if capture said so.
    fn missing(&self) -> Option<String> {
        let notices = self.notices.as_ref()?;
        notices.try_iter().find_map(|notice| match notice {
            Notice::NoDevice {
                source: Source::Mic,
                reason,
            } => Some(reason),
            _ => None,
        })
    }

    /// Closes the microphone (or ends the meeting tap). Yields what it
    /// captured before closing.
    fn close(&mut self) -> impl Iterator<Item = Feed> + '_ {
        if let Some(stop) = self.stop_tap.take() {
            stop();
        }
        if let Some(capture) = self.capture.take() {
            // Closing can wait for the capture thread, which can wait for
            // these buffers to be taken, so it closes on a thread of its own.
            let closing = thread::Builder::new()
                .name("dictation-close".into())
                .spawn(move || drop(capture));
            if let Err(error) = closing {
                log::warn!("closing the microphone here: {error}");
            }
        }
        self.buffers.iter()
    }
}

impl Drop for Mic {
    fn drop(&mut self) {
        self.close().for_each(drop);
    }
}

/// The microphone's audio, cut into speech chunks.
struct Speech {
    path: SpeechPath,
    to_48k: Option<(u32, Resampler)>,
    scratch: Vec<f32>,
    mono: Vec<f32>,
}

impl Speech {
    fn new(path: SpeechPath) -> Self {
        Self {
            path,
            to_48k: None,
            scratch: Vec::new(),
            mono: Vec::new(),
        }
    }

    fn feed(&mut self, buffer: &Buffer) -> Result<Vec<SpeechChunk>, End> {
        self.mono.clear();
        pipeline::to_track_format(
            buffer,
            1,
            &mut self.to_48k,
            &mut self.scratch,
            &mut self.mono,
        );
        self.path.feed(&self.mono, 1).map_err(voice_detection)
    }

    fn finish(&mut self) -> Result<Vec<SpeechChunk>, End> {
        self.path.finish().map_err(voice_detection)
    }
}

#[expect(clippy::needless_pass_by_value, reason = "used with `map_err`")]
fn voice_detection(error: BoxError) -> End {
    End::Failed(DictationError::Transcription(format!(
        "voice detection: {error}"
    )))
}

/// The microphone's loudness over the latest [`LEVEL_EVERY`].
#[derive(Default)]
struct Level {
    squares: f32,
    samples: usize,
    since: Option<Instant>,
}

impl Level {
    fn add(&mut self, samples: &[f32]) {
        self.squares += samples.iter().map(|s| s * s).sum::<f32>();
        self.samples += samples.len();
        self.since.get_or_insert_with(Instant::now);
    }

    /// The loudness since the last one, once it is time for another.
    fn due(&mut self) -> Option<f32> {
        if self.since?.elapsed() < LEVEL_EVERY || self.samples == 0 {
            return None;
        }
        #[expect(clippy::cast_precision_loss, reason = "a level, not a count")]
        let rms = (self.squares / self.samples as f32).sqrt();
        *self = Self::default();
        Some(loudness(rms))
    }
}

/// An RMS level as a 0–1 loudness: −50 dBFS and below is 0, −10 dBFS and
/// above is 1, so quiet speech still moves it.
pub(crate) fn loudness(rms: f32) -> f32 {
    const FLOOR_DB: f32 = -50.0;
    const CEILING_DB: f32 = -10.0;
    let db = 20.0 * rms.max(1e-6).log10();
    ((db - FLOOR_DB) / (CEILING_DB - FLOOR_DB)).clamp(0.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loudness_spans_quiet_speech_to_loud() {
        assert!(loudness(0.0).abs() < f32::EPSILON);
        assert!((loudness(1.0) - 1.0).abs() < f32::EPSILON);
        // About −30 dBFS, ordinary speech, is half way.
        let speech = loudness(10f32.powf(-1.5));
        assert!((speech - 0.5).abs() < 0.01, "{speech}");
    }

    struct DummyTranscriber;
    impl Transcriber for DummyTranscriber {
        fn transcribe(&mut self, _chunk: &SpeechChunk) -> Result<crate::asr::Transcript, BoxError> {
            unreachable!()
        }
    }

    struct DummyCleaner;
    impl Cleaner for DummyCleaner {
        fn clean(&mut self, text: &str, _style: crate::cleanup::Style) -> Result<String, BoxError> {
            Ok(text.to_owned())
        }
    }

    struct DummyModels;
    impl Models for DummyModels {
        fn missing(&self, _pack: crate::models::Pack) -> Vec<crate::models::ModelFile> {
            Vec::new()
        }
        fn vad(&self, _source: Source) -> Result<Box<dyn crate::vad::Vad>, BoxError> {
            unreachable!()
        }
        fn transcriber(
            &self,
            _speech: SpeechModel,
            _compute: Compute,
        ) -> Result<Box<dyn Transcriber>, BoxError> {
            unreachable!()
        }
        fn diarizer(
            &self,
            _compute: Compute,
        ) -> Result<Box<dyn crate::diarize::Diarizer>, BoxError> {
            unreachable!()
        }
        fn cleaner(&self, _model: CleanupModel) -> Result<Box<dyn Cleaner>, BoxError> {
            unreachable!()
        }
    }

    #[test]
    fn cleaner_unloads_sooner_than_speech_model() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(&crate::data_dir::DataDir::new(dir.path().to_path_buf())).unwrap();
        let (_tx, rx) = mpsc::channel();
        let (ev_tx, _ev_rx) = mpsc::sync_channel(4);
        let t0 = Instant::now();
        let mut worker = Worker {
            models: Arc::new(DummyModels),
            store,
            requests: rx,
            events: ev_tx,
            keep: Some(Duration::from_mins(30)),
            last_used: Some(t0),
            model: Some((
                SpeechModel::default(),
                Compute::Cpu,
                Box::new(DummyTranscriber),
            )),
            cleaner: Some((CleanupModel::default(), Box::new(DummyCleaner))),
        };

        // Next unload is the 5-minute cleaner deadline, not the 30-minute speech deadline.
        assert_eq!(worker.next_unload(t0), Some(Duration::from_mins(5)));

        // At 5 minutes, only the cleaner unloads; the speech model stays loaded.
        worker.unload_expired(t0 + Duration::from_mins(5));
        assert!(worker.cleaner.is_none());
        assert!(worker.model.is_some());
        assert_eq!(
            worker.next_unload(t0 + Duration::from_mins(5)),
            Some(Duration::from_mins(25))
        );

        // At 30 minutes, the speech model unloads too.
        worker.unload_expired(t0 + Duration::from_mins(30));
        assert!(worker.model.is_none());
        assert_eq!(worker.next_unload(t0 + Duration::from_mins(30)), None);

        // Even with keep = None ("Always"), the cleaner still unloads at 5 minutes.
        worker.keep = None;
        worker.last_used = Some(t0);
        worker.model = Some((
            SpeechModel::default(),
            Compute::Cpu,
            Box::new(DummyTranscriber),
        ));
        worker.cleaner = Some((CleanupModel::default(), Box::new(DummyCleaner)));
        assert_eq!(worker.next_unload(t0), Some(Duration::from_mins(5)));
        worker.unload_expired(t0 + Duration::from_mins(5));
        assert!(worker.cleaner.is_none());
        assert!(worker.model.is_some());
        assert_eq!(worker.next_unload(t0 + Duration::from_mins(5)), None);
    }
}
