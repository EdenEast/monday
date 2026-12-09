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
//! (see [`crate::cleanup`]). Its model loads with the speech model and
//! unloads with it. If cleanup fails, the text is pasted as it was heard.
//!
//! The word list, fixes and snippets both, is applied last, to the whole
//! text: a phrase split across two chunks still matches, and the model
//! never rewrites a snippet.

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
use crate::cleanup::{Cleaner, Style};
use crate::engine::Event;
use crate::meeting::Source;
use crate::models::SpeechModel;
use crate::pipeline::{self, Models, SpeechPath};
use crate::store::Store;
use crate::vad::SpeechChunk;
use crate::word_list::Use;

/// How often the microphone's level is reported while listening.
const LEVEL_EVERY: Duration = Duration::from_millis(50);
/// How long to wait for audio before looking for requests again.
const POLL: Duration = Duration::from_millis(20);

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
    /// A meeting is recording. Dictation waits for it to end.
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

/// Work for the dictation thread.
pub(crate) enum Request {
    /// Opens the microphone and listens until `Stop` or `Cancel`.
    Start {
        capture: Arc<dyn CaptureSource>,
        speech: SpeechModel,
        compute: Compute,
        /// Tidies the text in this style; `None` leaves it as heard.
        cleanup: Option<Style>,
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
    /// The loaded model, which one it is and where it runs.
    model: Option<(SpeechModel, Compute, Box<dyn Transcriber>)>,
    /// The loaded cleanup model.
    cleaner: Option<Box<dyn Cleaner>>,
}

impl Worker {
    fn run(mut self) {
        loop {
            let loaded = self.model.is_some() || self.cleaner.is_some();
            let idle = self.keep.filter(|_| loaded);
            let request = match idle {
                Some(keep) => match self.requests.recv_timeout(keep) {
                    Ok(request) => request,
                    Err(RecvTimeoutError::Timeout) => {
                        log::info!("dictation unused for {keep:?}: unloading its models");
                        self.unload();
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
                    capture,
                    speech,
                    compute,
                    cleanup,
                } => {
                    let event = match self.dictate(capture.as_ref(), speech, compute, cleanup) {
                        Ok(text) => DictationEvent::Done { text },
                        Err(End::Cancelled) => DictationEvent::Cancelled,
                        Err(End::Failed(error)) => DictationEvent::Failed(error),
                        Err(End::Quit) => return,
                    };
                    self.emit(event);
                }
                // Nothing is listening.
                Request::Stop | Request::Cancel => {}
                Request::Keep(keep) => self.keep = keep,
                Request::Unload => self.unload(),
                Request::UnloadCleaner => self.cleaner = None,
            }
        }
    }

    fn unload(&mut self) {
        self.model = None;
        self.cleaner = None;
    }

    fn emit(&self, event: DictationEvent) {
        // The UI may have dropped its receiver while quitting; that is fine.
        let _ = self.events.send(Event::Dictation(event));
    }

    /// One dictation, from opening the microphone to its text.
    fn dictate(
        &mut self,
        source: &dyn CaptureSource,
        speech_model: SpeechModel,
        compute: Compute,
        cleanup: Option<Style>,
    ) -> Result<String, End> {
        if self
            .model
            .as_ref()
            .is_some_and(|(model, runs_on, _)| (*model, *runs_on) != (speech_model, compute))
        {
            self.model = None;
        }
        let loading = self.model.is_none();
        self.emit(DictationEvent::Listening { loading });
        let mut mic = Mic::open(source).map_err(|e| End::Failed(DictationError::NoMic(e)))?;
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
        if cleanup.is_none() {
            self.cleaner = None;
        } else if self.cleaner.is_none() {
            self.load_cleaner();
        }
        if loading {
            self.emit(DictationEvent::Listening { loading: false });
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
                    stopped = self.transcribe(chunks, &mut texts)?;
                }
                Ok(Feed::Paused(_)) | Err(RecvTimeoutError::Timeout) => {}
                // The source ran out, as a replayed file does.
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
                self.transcribe(chunks, &mut texts)?;
            }
        }
        let chunks = speech.finish()?;
        self.transcribe(chunks, &mut texts)?;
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
            Ok(list) => Ok(list.apply(&text, Use::Dictation)),
            Err(error) => {
                log::warn!("dictation: could not read the word list: {error}");
                Ok(text)
            }
        }
    }

    /// Loads the cleanup model. If it cannot load, dictation goes on without
    /// it, and the next dictation tries again.
    fn load_cleaner(&mut self) {
        let started = Instant::now();
        match self.models.cleaner() {
            Ok(cleaner) => {
                log::info!(
                    "dictation: cleanup model loaded in {:.1} s",
                    started.elapsed().as_secs_f64()
                );
                self.cleaner = Some(cleaner);
            }
            Err(error) => log::warn!("dictation: no cleanup, the model did not load: {error}"),
        }
    }

    /// `text` tidied in `style`. Text that cannot be tidied is kept as it
    /// was heard, so cleanup never loses a dictation. Empty if it was only
    /// filler, such as "um".
    fn clean(&mut self, text: String, style: Option<Style>) -> String {
        let (Some(style), Some(cleaner)) = (style, &mut self.cleaner) else {
            return text;
        };
        if text.is_empty() {
            return text;
        }
        let _ = self.events.send(Event::Dictation(DictationEvent::Cleaning));
        let started = Instant::now();
        match cleaner.clean(&text, style) {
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
                // Cleanup turned off mid-dictation: this one is pasted as
                // heard, and the model's file is free to delete.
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
    ) -> Result<bool, End> {
        let mut stopped = false;
        for chunk in chunks {
            stopped |= self.poll()?;
            let Some((_, _, model)) = &mut self.model else {
                return Err(End::Failed(DictationError::Transcription(
                    "the speech model is not loaded".into(),
                )));
            };
            let transcript = model
                .transcribe(&chunk)
                .map_err(|e| End::Failed(DictationError::Transcription(e.to_string())))?;
            if !transcript.text.is_empty() {
                texts.push(transcript.text);
            }
        }
        Ok(stopped)
    }
}

/// The open microphone.
struct Mic {
    capture: Option<Box<dyn Capture>>,
    buffers: Receiver<Feed>,
    notices: Receiver<Notice>,
}

impl Mic {
    fn open(source: &dyn CaptureSource) -> Result<Self, String> {
        let (mic, buffers) = mpsc::sync_channel(capture::QUEUE);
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
            buffers,
            notices: notice_inbox,
        })
    }

    /// Why the microphone is missing, if capture said so.
    fn missing(&self) -> Option<String> {
        self.notices.try_iter().find_map(|notice| match notice {
            Notice::NoDevice {
                source: Source::Mic,
                reason,
            } => Some(reason),
            _ => None,
        })
    }

    /// Closes the microphone. Yields what it captured before closing.
    fn close(&mut self) -> impl Iterator<Item = Feed> + '_ {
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
fn loudness(rms: f32) -> f32 {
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
}
