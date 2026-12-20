//! Dictation: speech from the microphone becomes text, which the UI
//! pastes into whichever app has focus. This module only makes the text.
//!
//! A dictation is not a meeting. It opens the microphone alone, creates no
//! meeting, saves no audio and separates no speakers. Its thread keeps the
//! speech model loaded between dictations, since loading takes about 1.5 s,
//! and unloads it after an idle time if the UI asks for that.
//!
//! A [`Recipe`] says which model hears a dictation and what is done with the
//! words. It arrives after the microphone has opened, since finding out which
//! app the user is in can take a moment. A later one replaces it, so the mode
//! can be changed while talking.
//!
//! While listening, the VAD cuts speech into chunks as in a recording, and
//! each chunk is transcribed as soon as it ends. So a long dictation is
//! mostly text by the time it stops. The microphone has a thread of its own
//! ([`Mic`]), so no speech is lost while a chunk is transcribed or a model
//! loads. The chunks stay in memory until the dictation
//! ends: another speech model then hears the whole of it again.
//!
//! A language model may then write the whole text (see [`crate::cleanup`]).
//! One on the device loads on demand, and unloads once no dictation has needed
//! it for 5 minutes, or sooner if the speech model is kept for less. If the
//! writing fails, the text is pasted as it was heard.
//!
//! The word list, fixes and snippets both, is applied last, to the whole
//! text: a phrase split across two chunks still matches, and the model
//! never rewrites a snippet.
//!
//! The same thread hears command mode's spoken instruction (#82). That is
//! never cleaned up, and gets the word list's fixes but not its snippets.

mod mic;
mod recipe;
mod writer;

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
use crate::capture::Buffer;
use crate::engine::Event;
use crate::meeting::Source;
use crate::memory;
use crate::models::{Pack, SpeechModel};
use crate::pipeline::{self, Models, SpeechPath, TranscribeJob};
use crate::store::Store;
use crate::vad::SpeechChunk;
use crate::word_list::Use;

use mic::{Heard, Level};
use writer::DeviceWriter;

pub(crate) use mic::{AudioInput, Mic, loudness};
pub use recipe::{Recipe, Writer, Writing};

/// How long to wait for audio before looking for requests again.
const POLL: Duration = Duration::from_millis(20);
/// How long the cleanup model stays loaded when unused. S1-mini reloads in
/// about 0.3 s, so unloading it sooner than the speech model frees its RAM
/// without noticeable delay (#78). Qwen 3.5 4B needs about 5 s, which pass
/// while the user talks.
const CLEANER_IDLE: Duration = Duration::from_mins(5);
/// How long a changed recipe must stay the same before its models load, so
/// that moving down a list of modes does not load every model on the way.
const SETTLE: Duration = Duration::from_millis(500);

/// What a dictation is doing, in the order it happens.
#[derive(Debug, Clone, PartialEq)]
pub enum DictationEvent {
    /// The microphone is open. While `loading`, the speech model is loading
    /// and speech is kept until it is ready; `Listening { loading: false }`
    /// follows.
    Listening {
        loading: bool,
    },
    /// How loud the microphone is, from 0 (silence) to 1, many times a
    /// second while listening.
    Level(f32),
    /// The microphone is closed and the last speech is being transcribed.
    Transcribing,
    /// The text is being written by the recipe's language model.
    Writing,
    Done(Dictated),
    /// Stopped on request. Nothing was kept.
    Cancelled,
    /// Nothing was kept.
    Failed(DictationError),
}

/// A finished dictation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Dictated {
    /// What to paste: what was said, written as the recipe asks, with the
    /// word list applied. Empty if no speech was heard.
    pub text: String,
    /// The words before either, to write again in another way.
    pub heard: String,
    /// Why the recipe's writing was not done, if `text` is as heard instead.
    pub unwritten: Option<String>,
}

/// How writing a finished dictation again ended. Every
/// [`crate::Command::WriteAgain`] ends in exactly one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WriteAgainEvent {
    /// The new text, with the word list applied.
    Done(String),
    /// Stopped on request, or by a new dictation.
    Cancelled,
    Failed(String),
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

/// Work for the dictation thread.
pub(crate) enum Request {
    /// Listens until `Stop` or `Cancel`.
    Start {
        mic: Mic,
        /// The model recordings use. It hears the dictation if the recipe's
        /// own is not downloaded or does not work, or if no recipe comes.
        speech: SpeechModel,
        compute: Compute,
        /// Reuses the active recording's transcriber thread when present (#64).
        transcriber: Option<Sender<TranscribeJob>>,
        /// `None` waits for a `UseRecipe`. Until then speech is only kept.
        recipe: Option<Recipe>,
        /// Which rules of the word list apply.
        words: Use,
    },
    /// Makes the dictation this way, what was already said included. Does
    /// nothing when there is none.
    UseRecipe(Recipe),
    /// Writes what an earlier dictation heard in another way. `None` keeps
    /// the words as heard.
    WriteAgain {
        heard: String,
        writing: Option<Writing>,
    },
    /// Closes the microphone and reports what was said.
    Stop,
    /// Closes the microphone and keeps nothing.
    Cancel,
    /// Unloads the model after this long unused; `None` keeps it loaded.
    Keep(Option<Duration>),
    /// Unloads the models now, to free their memory for a recording.
    Unload,
    /// Unloads a model if it is loaded, so that its file can be deleted.
    /// Answers false if the dictation going on needs it.
    Release { pack: Pack, released: Sender<bool> },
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
            waiting: None,
            events,
            keep,
            last_used: None,
            model: None,
            writer: DeviceWriter::default(),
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
    /// A dictation that began while an earlier one was being written again.
    waiting: Option<Request>,
    events: SyncSender<Event>,
    keep: Option<Duration>,
    /// When a dictation last ended.
    last_used: Option<Instant>,
    /// The loaded model, which one it is and where it runs.
    model: Option<(SpeechModel, Compute, Box<dyn Transcriber>)>,
    writer: DeviceWriter,
}

impl Worker {
    /// Effective idle limit for the cleanup model: [`CLEANER_IDLE`], or `keep`
    /// when the speech timeout is shorter.
    fn cleaner_limit(&self) -> Duration {
        self.keep
            .map_or(CLEANER_IDLE, |keep| keep.min(CLEANER_IDLE))
    }

    /// How long until the speech model has been idle for `keep`, if one is
    /// loaded and not kept for good.
    fn speech_left(&self, now: Instant) -> Option<Duration> {
        self.model.as_ref()?;
        let idle = now.saturating_duration_since(self.last_used?);
        Some(self.keep?.saturating_sub(idle))
    }

    /// How long to wait before the next scheduled unload, if any model is loaded.
    fn next_unload(&self, now: Instant) -> Option<Duration> {
        let writer_left = self.writer.idle_left(self.cleaner_limit(), now);
        self.speech_left(now).into_iter().chain(writer_left).min()
    }

    /// Unloads whichever models have been idle past their timeout.
    fn unload_expired(&mut self, now: Instant) {
        if self.speech_left(now) == Some(Duration::ZERO) {
            log::info!("dictation unused for {:?}: unloading its model", self.keep);
            self.model = None;
        }
        let limit = self.cleaner_limit();
        if self.writer.idle_left(limit, now) == Some(Duration::ZERO) {
            log::info!("dictation cleanup unused for {limit:?}: unloading cleanup model");
            self.writer.unload();
        }
    }

    fn run(mut self) {
        while let Some(request) = self.next() {
            match request {
                Request::Start {
                    mic,
                    speech,
                    compute,
                    transcriber,
                    recipe,
                    words,
                } => {
                    let mut job = Job::new(speech, compute, transcriber, recipe);
                    let event = match self.dictate(mic, &mut job, words) {
                        Ok(dictated) => DictationEvent::Done(dictated),
                        Err(End::Cancelled) => DictationEvent::Cancelled,
                        Err(End::Failed(error)) => DictationEvent::Failed(error),
                        Err(End::Quit) => return,
                    };
                    let now = Instant::now();
                    self.last_used = Some(now);
                    self.writer.rest(now);
                    self.emit(event);
                    // Reclaim temporary inference buffers after emitting so
                    // pasting never waits on glibc arena trimming. A cleanup
                    // model has reclaimed them itself.
                    if !job.cleaned_here() {
                        memory::reclaim();
                    }
                }
                Request::WriteAgain { heard, writing } => {
                    let event = match self.write_again(&heard, writing) {
                        Ok(event) => event,
                        Err(End::Cancelled) => WriteAgainEvent::Cancelled,
                        Err(End::Failed(error)) => WriteAgainEvent::Failed(error.to_string()),
                        Err(End::Quit) => return,
                    };
                    self.writer.rest(Instant::now());
                    let _ = self.events.send(Event::WriteAgain(event));
                }
                // Nothing is listening.
                Request::Stop | Request::Cancel | Request::UseRecipe(_) => {}
                Request::Keep(keep) => self.keep = keep,
                Request::Unload => self.unload(),
                Request::Release { pack, released } => {
                    self.release(pack);
                    let _ = released.send(true);
                }
            }
        }
    }

    /// The next request, unloading idle models while there is none. `None`
    /// when the engine is gone.
    fn next(&mut self) -> Option<Request> {
        if let Some(request) = self.waiting.take() {
            return Some(request);
        }
        loop {
            let Some(timeout) = self.next_unload(Instant::now()) else {
                return self.requests.recv().ok();
            };
            match self.requests.recv_timeout(timeout) {
                Ok(request) => return Some(request),
                Err(RecvTimeoutError::Timeout) => self.unload_expired(Instant::now()),
                Err(RecvTimeoutError::Disconnected) => return None,
            }
        }
    }

    fn release(&mut self, pack: Pack) {
        match pack {
            Pack::Speech(speech) => {
                if self.model.as_ref().is_some_and(|(m, ..)| *m == speech) {
                    self.model = None;
                }
            }
            Pack::Cleanup(cleanup) => {
                if self.writer.has(cleanup) {
                    self.writer.unload();
                }
            }
        }
    }

    fn unload(&mut self) {
        self.model = None;
        self.writer.unload();
    }

    fn emit(&self, event: DictationEvent) {
        // The UI may have dropped its receiver while quitting; that is fine.
        let _ = self.events.send(Event::Dictation(event));
    }

    /// One dictation, from listening to its text.
    fn dictate(&mut self, mut mic: Mic, job: &mut Job, words: Use) -> Result<Dictated, End> {
        job.loading = job.shared.is_none() && self.model.is_none();
        self.emit(DictationEvent::Listening {
            loading: job.loading,
        });
        let vad = self.models.vad(Source::Mic).map_err(|error| {
            End::Failed(DictationError::Transcription(format!(
                "voice detection unavailable: {error}"
            )))
        })?;
        let mut speech = Speech::new(SpeechPath::new(vad));
        let mut level = Level::default();
        loop {
            self.catch_up(job, false)?;
            if job.stopped {
                break;
            }
            match mic.heard.recv_timeout(POLL) {
                Ok(Heard::Audio(buffer)) => {
                    level.add(&buffer.samples);
                    job.chunks.extend(speech.feed(&buffer)?);
                }
                Ok(Heard::Missing(why)) => return Err(End::Failed(DictationError::NoMic(why))),
                Err(RecvTimeoutError::Timeout) => {}
                // The audio ended by itself. It is still listening to the
                // user until the recipe comes: they can stop it or change
                // the mode, which they cannot once it is transcribing.
                Err(RecvTimeoutError::Disconnected) if job.recipe.is_none() => {
                    thread::sleep(POLL);
                }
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
        for heard in mic.close() {
            match heard {
                Heard::Audio(buffer) => job.chunks.extend(speech.feed(&buffer)?),
                Heard::Missing(why) if job.chunks.is_empty() => {
                    return Err(End::Failed(DictationError::NoMic(why)));
                }
                Heard::Missing(_) => {}
            }
        }
        job.chunks.extend(speech.finish()?);
        // A recipe sent before the stop is already here. Without one, the
        // words are kept as heard.
        self.poll(job)?;
        job.recipe.get_or_insert(Recipe::exact(job.speech));
        self.catch_up(job, true)?;
        log::info!(
            "dictation: {} chunks, text ready {:.2} s after stopping",
            job.texts.len(),
            stopped.elapsed().as_secs_f64()
        );
        let heard: Vec<&str> = job
            .texts
            .iter()
            .map(String::as_str)
            .filter(|text| !text.is_empty())
            .collect();
        let heard = heard.join(" ");
        let writing = job.writing().cloned();
        let (text, unwritten) = match writing {
            Some(writing) if !heard.is_empty() => {
                self.emit(DictationEvent::Writing);
                match self.write(&heard, &writing, |worker| worker.poll(job))? {
                    Ok(text) => (text, None),
                    Err(why) => {
                        log::warn!("dictation: not written, keeping the text as heard: {why}");
                        (heard.clone(), Some(why))
                    }
                }
            }
            _ => (heard.clone(), None),
        };
        Ok(Dictated {
            text: self.apply_words(&text, words),
            heard,
            unwritten,
        })
    }

    /// Writes what an earlier dictation heard in another way. A new
    /// dictation ends it, so that the microphone does not wait for it.
    fn write_again(
        &mut self,
        heard: &str,
        writing: Option<Writing>,
    ) -> Result<WriteAgainEvent, End> {
        let written = match writing {
            Some(writing) => self.write(heard, &writing, |worker| worker.poll_again(&writing))?,
            None => Ok(heard.to_owned()),
        };
        Ok(match written {
            Ok(text) => WriteAgainEvent::Done(self.apply_words(&text, Use::Dictation)),
            Err(why) => WriteAgainEvent::Failed(why),
        })
    }

    fn apply_words(&self, text: &str, words: Use) -> String {
        match self.store.word_list() {
            Ok(list) => list.apply(text, words),
            // A list that cannot be read must not lose what was said.
            Err(error) => {
                log::warn!("dictation: could not read the word list: {error}");
                text.to_owned()
            }
        }
    }

    /// Gets the recipe's models ready and transcribes every chunk heard so
    /// far. While the recipe is still changing it waits, unless `finishing`,
    /// when there is nothing left to wait for. Returns early on a stop.
    fn catch_up(&mut self, job: &mut Job, finishing: bool) -> Result<(), End> {
        loop {
            self.poll(job)?;
            if !finishing && (job.stopped || !job.settled()) {
                return Ok(());
            }
            let Some(speech) = job.recipe.as_ref().map(|recipe| recipe.speech) else {
                return Ok(());
            };
            self.ready_speech(job, speech)?;
            if let Some(Writing {
                task,
                writer: Writer::Device(model),
            }) = job.writing()
            {
                // If it cannot get ready, writing says why.
                let _ = self.writer.ready(&*self.models, *model, task);
            }
            // Loading takes seconds, and the recipe may have changed since.
            self.poll(job)?;
            if job.recipe.as_ref().map(|recipe| recipe.speech) != Some(speech) {
                continue;
            }
            let Some(chunk) = job.chunks.get(job.texts.len()).cloned() else {
                return Ok(());
            };
            match self.transcribe(chunk, job) {
                Ok(text) => job.texts.push(text),
                Err(error) => job.turn_from(job.heard_by, error)?,
            }
        }
    }

    /// Loads the speech model that hears this dictation, unless the meeting's
    /// does. Another model than before hears everything again.
    fn ready_speech(&mut self, job: &mut Job, asked: SpeechModel) -> Result<(), End> {
        if job.shared.is_some() || job.heard_by == Some(asked) {
            return Ok(());
        }
        if job.broken != Some(asked) && !self.models.missing(asked.into()).is_empty() {
            log::warn!("dictation: {asked} is not downloaded, using {}", job.speech);
            job.broken = Some(asked);
        }
        let speech = if job.broken == Some(asked) {
            job.speech
        } else {
            asked
        };
        if job.heard_by == Some(speech) {
            return Ok(());
        }
        let loaded = self
            .model
            .as_ref()
            .is_some_and(|(model, runs_on, _)| (*model, *runs_on) == (speech, job.compute));
        if !loaded {
            // Only one at a time, to spare memory.
            self.model = None;
            if !job.loading {
                job.loading = true;
                self.emit(DictationEvent::Listening { loading: true });
            }
            let started = Instant::now();
            match self.models.transcriber(speech, job.compute) {
                Ok(model) => self.model = Some((speech, job.compute, model)),
                Err(error) => {
                    let failed = End::Failed(DictationError::Transcription(error.to_string()));
                    job.turn_from(Some(speech), failed)?;
                    return self.ready_speech(job, asked);
                }
            }
            log::info!(
                "dictation: {speech} loaded in {:.1} s",
                started.elapsed().as_secs_f64()
            );
        }
        job.texts.clear();
        job.heard_by = Some(speech);
        if job.loading {
            job.loading = false;
            self.emit(DictationEvent::Listening { loading: false });
        }
        Ok(())
    }

    /// `heard` written as asked, or why it was not. `poll` takes the requests
    /// that arrive meanwhile, and its error ends the writing.
    fn write(
        &mut self,
        heard: &str,
        Writing { task, writer }: &Writing,
        mut poll: impl FnMut(&mut Self) -> Result<(), End>,
    ) -> Result<Result<String, String>, End> {
        let started = Instant::now();
        let written = match writer {
            Writer::Device(model) => match self.writer.ready(&*self.models, *model, task) {
                Ok(()) => {
                    let mut end = None;
                    // `poll` never unloads it meanwhile: this writing needs it.
                    let mut device = std::mem::take(&mut self.writer);
                    let written = device.write(heard, task, &mut || {
                        if end.is_none() {
                            end = poll(self).err();
                        }
                        end.is_some()
                    });
                    self.writer = device;
                    if let Some(end) = end {
                        return Err(end);
                    }
                    written
                }
                Err(why) => Err(why),
            },
            Writer::Provider { provider, thinking } => {
                writer::write_elsewhere(provider, *thinking, task, heard, || poll(self))?
            }
        };
        // A cancel that came during the last words still wins.
        poll(self)?;
        if written.is_ok() {
            log::info!(
                "dictation: written in {:.2} s",
                started.elapsed().as_secs_f64()
            );
        }
        Ok(written)
    }

    /// Takes the requests that arrived while `job` goes on.
    fn poll(&mut self, job: &mut Job) -> Result<(), End> {
        loop {
            match self.requests.try_recv() {
                Ok(Request::Stop) => job.stopped = true,
                Ok(Request::Cancel) => return Err(End::Cancelled),
                Ok(Request::UseRecipe(recipe)) => job.use_recipe(recipe),
                Ok(other) => self.meanwhile(other, |pack| job.needs(pack)),
                Err(TryRecvError::Empty) => return Ok(()),
                Err(TryRecvError::Disconnected) => return Err(End::Quit),
            }
        }
    }

    /// The same while `writing` is done again, when nothing is listening.
    fn poll_again(&mut self, writing: &Writing) -> Result<(), End> {
        loop {
            match self.requests.try_recv() {
                Ok(Request::Cancel) => return Err(End::Cancelled),
                // One at a time, but speaking does not wait for rewriting.
                Ok(request @ Request::Start { .. }) => {
                    self.waiting = Some(request);
                    return Err(End::Cancelled);
                }
                Ok(other) => self.meanwhile(other, |pack| writing.needs(pack)),
                Err(TryRecvError::Empty) => return Ok(()),
                Err(TryRecvError::Disconnected) => return Err(End::Quit),
            }
        }
    }

    /// Handles a request that does not change the work going on, which
    /// `needs` some models.
    fn meanwhile(&mut self, request: Request, needs: impl Fn(Pack) -> bool) {
        match request {
            Request::Keep(keep) => self.keep = keep,
            Request::Release { pack, released } => {
                let free = !needs(pack);
                if free {
                    self.release(pack);
                }
                let _ = released.send(free);
            }
            Request::WriteAgain { .. } => {
                let _ = self.events.send(Event::WriteAgain(WriteAgainEvent::Failed(
                    "another dictation is being written".into(),
                )));
            }
            // A recording cancels before it unloads.
            Request::Unload
            | Request::Start { .. }
            | Request::Stop
            | Request::Cancel
            | Request::UseRecipe(_) => {}
        }
    }

    /// What was said in `chunk`.
    fn transcribe(&mut self, chunk: SpeechChunk, job: &mut Job) -> Result<String, End> {
        let failed = |why: String| End::Failed(DictationError::Transcription(why));
        let Some(shared) = job.shared.clone() else {
            let Some((_, _, model)) = &mut self.model else {
                return Err(failed("the speech model is not loaded".into()));
            };
            return model
                .transcribe(&chunk)
                .map(|transcript| transcript.text)
                .map_err(|error| failed(error.to_string()));
        };
        let stopped = || failed("the recording transcriber stopped".into());
        let (reply, text) = mpsc::channel();
        shared
            .send(TranscribeJob::Dictation { chunk, reply })
            .map_err(|_| stopped())?;
        loop {
            match text.recv_timeout(POLL) {
                Ok(text) => return text.map_err(failed),
                Err(RecvTimeoutError::Timeout) => self.poll(job)?,
                Err(RecvTimeoutError::Disconnected) => return Err(stopped()),
            }
        }
    }
}

/// One dictation under way.
struct Job {
    /// Hears the dictation when the recipe's own model cannot.
    speech: SpeechModel,
    compute: Compute,
    /// The meeting's transcriber, which hears it instead (#64).
    shared: Option<Sender<TranscribeJob>>,
    recipe: Option<Recipe>,
    /// When the recipe was last changed for another. `None` for the first.
    changed: Option<Instant>,
    stopped: bool,
    /// The UI was last told that the speech model is loading.
    loading: bool,
    /// Everything said so far.
    chunks: Vec<SpeechChunk>,
    /// What `heard_by` made of the first chunks, one each, some empty.
    texts: Vec<String>,
    /// The speech model `texts` are from.
    heard_by: Option<SpeechModel>,
    /// A speech model a recipe asked for that cannot be used.
    broken: Option<SpeechModel>,
}

impl Job {
    fn new(
        speech: SpeechModel,
        compute: Compute,
        shared: Option<Sender<TranscribeJob>>,
        recipe: Option<Recipe>,
    ) -> Self {
        Self {
            speech,
            compute,
            shared,
            recipe,
            changed: None,
            stopped: false,
            loading: false,
            chunks: Vec::new(),
            texts: Vec::new(),
            heard_by: None,
            broken: None,
        }
    }

    fn use_recipe(&mut self, recipe: Recipe) {
        if self.recipe.as_ref() == Some(&recipe) {
            return;
        }
        if self.recipe.is_some() {
            self.changed = Some(Instant::now());
        }
        self.recipe = Some(recipe);
    }

    fn settled(&self) -> bool {
        self.changed.is_none_or(|at| at.elapsed() >= SETTLE)
    }

    fn writing(&self) -> Option<&Writing> {
        self.recipe.as_ref()?.writing.as_ref()
    }

    /// Whether a model on this device writes it.
    fn cleaned_here(&self) -> bool {
        self.writing()
            .is_some_and(|writing| matches!(writing.writer, Writer::Device(_)))
    }

    /// Leaves the dictation to the model recordings use after `model` failed
    /// with `error`, or ends it if that is the one that failed.
    fn turn_from(&mut self, model: Option<SpeechModel>, error: End) -> Result<(), End> {
        match (model, error) {
            (Some(model), End::Failed(error)) if model != self.speech => {
                log::warn!("dictation: {model}: {error}; using {}", self.speech);
                self.broken = Some(model);
                self.heard_by = None;
                Ok(())
            }
            (_, error) => Err(error),
        }
    }

    /// Whether deleting `pack` would break it.
    fn needs(&self, pack: Pack) -> bool {
        pack == Pack::Speech(self.speech)
            || self
                .recipe
                .as_ref()
                .is_some_and(|recipe| pack == Pack::Speech(recipe.speech))
            || self.writing().is_some_and(|writing| writing.needs(pack))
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cleanup::{Cleaner, Style, Task};
    use crate::models::CleanupModel;

    struct DummyTranscriber;
    impl Transcriber for DummyTranscriber {
        fn transcribe(&mut self, _chunk: &SpeechChunk) -> Result<crate::asr::Transcript, BoxError> {
            unreachable!()
        }
    }

    struct DummyCleaner;
    impl Cleaner for DummyCleaner {
        fn clean(
            &mut self,
            text: &str,
            _task: &Task,
            _stop: &mut dyn FnMut() -> bool,
        ) -> Result<String, BoxError> {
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
            Ok(Box::new(DummyCleaner))
        }
    }

    fn speech() -> (SpeechModel, Compute, Box<dyn Transcriber>) {
        (
            SpeechModel::default(),
            Compute::Cpu,
            Box::new(DummyTranscriber),
        )
    }

    /// Ends a dictation at `now`, cleaned up here or not.
    fn dictated(worker: &mut Worker, cleaned: bool, now: Instant) {
        if cleaned {
            let task = Task::Tidy(Style::default());
            worker
                .writer
                .ready(&DummyModels, CleanupModel::default(), &task)
                .unwrap();
        }
        worker.last_used = Some(now);
        worker.writer.rest(now);
    }

    #[test]
    fn each_model_unloads_once_it_has_been_unused_for_its_own_time() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(&crate::data_dir::DataDir::new(dir.path().to_path_buf())).unwrap();
        let (_tx, rx) = mpsc::channel();
        let (ev_tx, _ev_rx) = mpsc::sync_channel(4);
        let t0 = Instant::now();
        let after = |minutes| t0 + Duration::from_mins(minutes);
        let mut worker = Worker {
            models: Arc::new(DummyModels),
            store,
            requests: rx,
            waiting: None,
            events: ev_tx,
            keep: Some(Duration::from_mins(30)),
            last_used: None,
            model: Some(speech()),
            writer: DeviceWriter::default(),
        };
        let cleaner = |worker: &Worker| worker.writer.has(CleanupModel::default());
        dictated(&mut worker, true, t0);

        // Next unload is the 5-minute cleaner deadline, not the 30-minute speech deadline.
        assert_eq!(worker.next_unload(t0), Some(Duration::from_mins(5)));

        // At 5 minutes, only the cleaner unloads; the speech model stays loaded.
        worker.unload_expired(after(5));
        assert!(!cleaner(&worker));
        assert!(worker.model.is_some());
        assert_eq!(worker.next_unload(after(5)), Some(Duration::from_mins(25)));

        // At 30 minutes, the speech model unloads too.
        worker.unload_expired(after(30));
        assert!(worker.model.is_none());
        assert_eq!(worker.next_unload(after(30)), None);

        // A dictation that does not clean up here leaves the cleaner's time
        // running, even with the speech model always kept.
        worker.keep = None;
        worker.model = Some(speech());
        dictated(&mut worker, true, t0);
        dictated(&mut worker, false, after(4));
        worker.unload_expired(after(4));
        assert!(cleaner(&worker));
        assert_eq!(worker.next_unload(after(4)), Some(Duration::from_mins(1)));
        worker.unload_expired(after(5));
        assert!(!cleaner(&worker));
        assert!(worker.model.is_some());
        assert_eq!(worker.next_unload(after(5)), None);
    }
}
