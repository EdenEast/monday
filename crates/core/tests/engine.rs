//! The engine end to end, through its command/event API, with WAV replay
//! for capture and fake models: lifecycle, live segments, processing,
//! crash recovery, retries, labelling, pausing, importing files,
//! processing and transcribing ready meetings again, and dictation.
#![allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "test signal arithmetic on small numbers"
)]

use std::num::{NonZeroU16, NonZeroU32};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::Receiver;
use std::sync::{Arc, Mutex, OnceLock};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime};

use monday_core::asr::{Transcriber, Transcript};
use monday_core::audio::opus_file;
use monday_core::capture::cpal::CpalSource;
use monday_core::capture::replay::{Pace, ReplaySource};
use monday_core::capture::{Buffer, Capture, CaptureSource, Feed, Format, Sinks};
use monday_core::cleanup::{Cleaner, Style, Styling, Task};
use monday_core::rewrite::{RewriteError, RewriteEvent, Rewritten};

use monday_core::NotesSetup;
use monday_core::data_dir::DataDir;
use monday_core::diarize::{Diarizer, Turn};
use monday_core::dictation::{
    Dictated, DictationError, DictationEvent, Recipe, WriteAgainEvent, Writer, Writing,
};
use monday_core::meeting::{MeetingId, MeetingState, Pause, Segment, Source, Span, Voice, Word};
use monday_core::models::{CleanupModel, ModelFile, Pack, SpeechModel};
use monday_core::notes::{Author, BuiltIn, Provider, ProviderKind, Section, TemplateId};
use monday_core::pipeline::Models;
use monday_core::redo::Redo;
use monday_core::search::Query;
use monday_core::store::{Relabel, Store};
use monday_core::vad::{Chunker, ChunkerConfig, SpeechChunk, SpeechScorer, Vad};
use monday_core::{BoxError, Command, Config, Engine, EngineError, Event};

/// Loud frames are speech.
struct Loud;

impl SpeechScorer for Loud {
    fn score(&mut self, frame: &[f32]) -> Result<f32, BoxError> {
        let level = frame.iter().map(|s| s.abs()).sum::<f32>() / 512.0;
        Ok(if level > 0.05 { 1.0 } else { 0.0 })
    }
}

/// "Speech" at level 0.5 says one sentence and at 0.3 another, so a mic
/// that hears the speakers produces the same words as the system track.
const LOUD_WORDS: [&str; 4] = ["alpha", "beta", "gamma", "delta"];
const SOFT_WORDS: [&str; 4] = ["one", "two", "three", "four"];

struct FakeTranscriber;

impl Transcriber for FakeTranscriber {
    fn transcribe(&mut self, chunk: &SpeechChunk) -> Result<Transcript, BoxError> {
        let loud: Vec<(usize, f32)> = chunk
            .samples
            .iter()
            .copied()
            .enumerate()
            .filter(|(_, s)| s.abs() > 0.1)
            .collect();
        let Some(&(first, _)) = loud.first() else {
            return Ok(Transcript {
                text: String::new(),
                words: vec![],
            });
        };
        let last = loud.last().unwrap().0;
        let level = loud.iter().map(|(_, s)| s.abs()).sum::<f32>() / loud.len() as f32;
        let texts = if level > 0.4 { LOUD_WORDS } else { SOFT_WORDS };
        let at = |i: usize| chunk.start + Duration::from_secs_f64(i as f64 / 16_000.0);
        let step = (last - first) / texts.len();
        let words: Vec<Word> = texts
            .iter()
            .enumerate()
            .map(|(n, text)| Word {
                text: (*text).into(),
                span: Span::between(at(first + n * step), at(first + (n + 1) * step)),
            })
            .collect();
        Ok(Transcript {
            text: texts.join(" "),
            words,
        })
    }
}

/// [`FakeTranscriber`] that takes its time, and writes in capitals while
/// `shout` is set, as a different speech model might hear it.
struct SlowTranscriber {
    fails: bool,
    delay: Duration,
    shout: Arc<AtomicBool>,
    transcribed: Arc<AtomicUsize>,
}

impl Transcriber for SlowTranscriber {
    fn transcribe(&mut self, chunk: &SpeechChunk) -> Result<Transcript, BoxError> {
        if self.fails {
            return Err("the model is damaged".into());
        }
        self.transcribed.fetch_add(1, Ordering::SeqCst);
        thread::sleep(self.delay);
        let mut transcript = FakeTranscriber.transcribe(chunk)?;
        if self.shout.load(Ordering::SeqCst) {
            transcript.text = transcript.text.to_uppercase();
            for word in &mut transcript.words {
                word.text = word.text.to_uppercase();
            }
        }
        Ok(transcript)
    }
}

/// One remote speaker for the whole track. Fails while `failures` is above
/// zero, counting down.
struct FakeDiarizer {
    samples: usize,
    failures: Arc<AtomicUsize>,
    /// How long each block takes, to keep processing running.
    delay: Duration,
}

impl Diarizer for FakeDiarizer {
    fn feed(&mut self, samples: &[f32]) -> Result<(), BoxError> {
        thread::sleep(self.delay);
        self.samples += samples.len();
        Ok(())
    }

    fn flush(&mut self) -> Result<Vec<Turn>, BoxError> {
        if self
            .failures
            .try_update(Ordering::SeqCst, Ordering::SeqCst, |n| n.checked_sub(1))
            .is_ok()
        {
            return Err("diarizer exploded".into());
        }
        Ok(vec![Turn {
            speaker: NonZeroU32::new(1).unwrap(),
            span: Span::between(
                Duration::ZERO,
                Duration::from_secs_f64(self.samples as f64 / 16_000.0),
            ),
        }])
    }
}

/// How cleanup goes, once its model has loaded.
#[derive(Default, Clone, Copy, PartialEq)]
enum Goes {
    #[default]
    Well,
    Wrong,
    /// Until it is stopped.
    OnForever,
}

#[derive(Default, Clone)]
struct FakeModels {
    missing: bool,
    diarizer_failures: Arc<AtomicUsize>,
    /// How many transcribers were built.
    transcribers: Arc<AtomicUsize>,
    /// Which speech model each transcriber was, in order.
    speech_models: Arc<Mutex<Vec<SpeechModel>>>,
    /// How many diarizers were built.
    diarizers: Arc<AtomicUsize>,
    /// How long each chunk takes to transcribe, to keep an import running.
    transcribe_delay: Duration,
    /// Transcribers built from now on write in capitals.
    shout: Arc<AtomicBool>,
    /// The speech model that always writes in capitals.
    shouting: Option<SpeechModel>,
    /// The speech model that is downloaded, but will not load.
    unloadable: Option<SpeechModel>,
    /// The speech model that loads, but cannot transcribe.
    failing: Option<SpeechModel>,
    /// How many chunks have been transcribed.
    transcribed: Arc<AtomicUsize>,
    /// How long each diarized block takes.
    diarize_delay: Duration,
    /// The cleanup model is not downloaded.
    cleanup_missing: bool,
    cleanup_goes: Goes,
    /// How long the cleanup model takes to load.
    cleanup_load: Duration,
    /// The task and text of each cleanup, in order.
    cleanups: Arc<Mutex<Vec<(Task, String)>>>,
    /// Which cleanup model each cleaner was, in order.
    cleaners: Arc<Mutex<Vec<CleanupModel>>>,
}

/// Cleans up by ending the text with a full stop.
struct FakeCleaner {
    goes: Goes,
    seen: Arc<Mutex<Vec<(Task, String)>>>,
}

impl Cleaner for FakeCleaner {
    fn clean(
        &mut self,
        text: &str,
        task: &Task,
        stop: &mut dyn FnMut() -> bool,
    ) -> Result<String, BoxError> {
        self.seen
            .lock()
            .unwrap()
            .push((task.clone(), text.to_owned()));
        match self.goes {
            Goes::Well => Ok(format!("{text}.")),
            Goes::Wrong => Err("cleanup exploded".into()),
            Goes::OnForever => {
                while !stop() {
                    thread::sleep(Duration::from_millis(5));
                }
                Err("stopped".into())
            }
        }
    }
}

impl Models for FakeModels {
    fn missing(&self, pack: Pack) -> Vec<ModelFile> {
        let missing = match pack {
            Pack::Speech(_) => self.missing,
            Pack::Cleanup(_) => self.missing || self.cleanup_missing,
        };
        if missing { pack.files() } else { vec![] }
    }

    fn vad(&self, source: Source) -> Result<Box<dyn Vad>, BoxError> {
        Ok(Box::new(Chunker::new(
            Loud,
            source,
            ChunkerConfig::default(),
        )))
    }

    fn transcriber(&self, speech: SpeechModel) -> Result<Box<dyn Transcriber>, BoxError> {
        self.transcribers.fetch_add(1, Ordering::Relaxed);
        self.speech_models.lock().unwrap().push(speech);
        if self.unloadable == Some(speech) {
            return Err("the model is damaged".into());
        }
        Ok(Box::new(SlowTranscriber {
            fails: self.failing == Some(speech),
            delay: self.transcribe_delay,
            shout: if self.shouting == Some(speech) {
                Arc::new(AtomicBool::new(true))
            } else {
                self.shout.clone()
            },
            transcribed: self.transcribed.clone(),
        }))
    }

    fn diarizer(&self) -> Result<Box<dyn Diarizer>, BoxError> {
        self.diarizers.fetch_add(1, Ordering::Relaxed);
        Ok(Box::new(FakeDiarizer {
            samples: 0,
            failures: self.diarizer_failures.clone(),
            delay: self.diarize_delay,
        }))
    }

    fn cleaner(&self, model: CleanupModel) -> Result<Box<dyn Cleaner>, BoxError> {
        self.cleaners.lock().unwrap().push(model);
        thread::sleep(self.cleanup_load);
        Ok(Box::new(FakeCleaner {
            goes: self.cleanup_goes,
            seen: self.cleanups.clone(),
        }))
    }
}

/// Writes a WAV of `(seconds, level)` parts.
fn wav(path: &Path, rate: u32, channels: u16, parts: &[(f64, f32)]) {
    let spec = hound::WavSpec {
        channels,
        sample_rate: rate,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let mut writer = hound::WavWriter::create(path, spec).unwrap();
    for &(seconds, level) in parts {
        for _ in 0..(seconds * f64::from(rate)) as usize * usize::from(channels) {
            writer.write_sample(level).unwrap();
        }
    }
    writer.finalize().unwrap();
}

/// Writes a 48 kHz WAV of `(seconds, level)` parts as a 100 Hz square
/// wave, which keeps its level through Opus. A constant level is DC, which
/// Opus filters out, so audio read back from a track needs this.
fn square_wav(path: &Path, channels: u16, parts: &[(f64, f32)]) {
    let spec = hound::WavSpec {
        channels,
        sample_rate: 48_000,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let mut writer = hound::WavWriter::create(path, spec).unwrap();
    let mut frame = 0usize;
    for &(seconds, level) in parts {
        for _ in 0..(seconds * 48_000.0) as usize {
            let sign = if (frame / 240).is_multiple_of(2) {
                1.0
            } else {
                -1.0
            };
            for _ in 0..channels {
                writer.write_sample(sign * level).unwrap();
            }
            frame += 1;
        }
    }
    writer.finalize().unwrap();
}

struct Setup {
    dir: tempfile::TempDir,
    data: DataDir,
    mic: PathBuf,
    system: PathBuf,
}

/// The mic speaks softly at 1–3 s; a remote speaker talks loudly at 2–4 s.
/// The mic is a 44.1 kHz mono device, the output 48 kHz stereo.
fn setup() -> Setup {
    let dir = tempfile::tempdir().unwrap();
    let data = DataDir::new(dir.path().join("data"));
    let mic = dir.path().join("mic.wav");
    let system = dir.path().join("system.wav");
    wav(&mic, 44_100, 1, &[(1.0, 0.0), (2.0, 0.3), (1.0, 0.0)]);
    wav(&system, 48_000, 2, &[(2.0, 0.0), (2.0, 0.5), (1.0, 0.0)]);
    Setup {
        dir,
        data,
        mic,
        system,
    }
}

fn config(setup: &Setup, models: FakeModels) -> Config {
    Config::new(setup.data.clone())
        .with_capture(ReplaySource {
            mic: setup.mic.clone(),
            system: setup.system.clone(),
            pace: Pace::Fast,
        })
        .with_models(models)
}

/// Collects events until one matches `done`, or fails after 30 s.
fn until(events: &Receiver<Event>, done: impl Fn(&Event) -> bool) -> Vec<Event> {
    let deadline = Instant::now() + Duration::from_secs(30);
    let mut seen = Vec::new();
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        let event = events
            .recv_timeout(left)
            .unwrap_or_else(|_| panic!("timed out; saw {seen:#?}"));
        let finished = done(&event);
        seen.push(event);
        if finished {
            return seen;
        }
    }
}

fn ready(meeting: MeetingId) -> impl Fn(&Event) -> bool {
    move |e| matches!(e, Event::MeetingReady { meeting: m } if *m == meeting)
}

fn record(engine: &Engine, events: &Receiver<Event>) -> (MeetingId, Vec<Event>) {
    engine.send(Command::StartRecording).unwrap();
    let mut seen = until(events, |e| matches!(e, Event::RecordingStarted { .. }));
    let Some(Event::RecordingStarted { meeting }) = seen.last().cloned() else {
        unreachable!()
    };
    engine.send(Command::StopRecording).unwrap();
    seen.extend(until(events, ready(meeting)));
    (meeting, seen)
}

#[test]
fn a_recording_is_transcribed_live_then_diarized_and_ready() {
    let setup = setup();
    let (engine, events) = Engine::start(config(&setup, FakeModels::default())).unwrap();
    let (meeting, seen) = record(&engine, &events);

    // Lifecycle order: started, stopped, processing, ready.
    let position = |pred: &dyn Fn(&Event) -> bool| seen.iter().position(pred).unwrap();
    let started = position(&|e| matches!(e, Event::RecordingStarted { .. }));
    let stopped = position(&|e| matches!(e, Event::RecordingStopped { .. }));
    let processing = position(&|e| matches!(e, Event::Processing { .. }));
    assert!(started < stopped && stopped < processing && processing < seen.len() - 1);

    // Both tracks produced a live segment, already stored.
    let live: Vec<_> = seen
        .iter()
        .filter_map(|e| match e {
            Event::Segment(segment) => Some((segment.voice.source(), segment.text.clone())),
            _ => None,
        })
        .collect();
    assert!(
        live.contains(&(Source::Mic, SOFT_WORDS.join(" "))),
        "{live:?}"
    );
    assert!(
        live.contains(&(Source::System, LOUD_WORDS.join(" "))),
        "{live:?}"
    );

    let store = engine.store();
    assert!(matches!(
        store.meeting(meeting).unwrap().unwrap().state,
        MeetingState::Ready { .. }
    ));
    let speakers = store.speakers(meeting).unwrap();
    assert_eq!(speakers.len(), 1);
    let transcript = store.transcript(meeting).unwrap();
    let lines: Vec<_> = transcript
        .iter()
        .map(|s| (s.voice, s.text.as_str()))
        .collect();
    assert_eq!(
        lines,
        [
            (Voice::Me, "one two three four"),
            (
                Voice::Remote(Some(speakers[0].id)),
                "alpha beta gamma delta"
            ),
        ]
    );
    // Times are on the meeting clock: the mic speaks from 1 s, the remote
    // speaker from 2 s.
    assert!((transcript[0].span.start.as_secs_f64() - 1.0).abs() < 0.1);
    assert!((transcript[1].span.start.as_secs_f64() - 2.0).abs() < 0.1);

    // Both tracks are saved as Opus at 48 kHz, as long as their input.
    let tracks = store.tracks(meeting).unwrap();
    assert_eq!(tracks.len(), 2);
    for track in tracks {
        let decoded = opus_file::read_all(&track.audio_path).unwrap();
        let seconds = decoded.samples.len() as f64 / 48_000.0 / f64::from(decoded.channels);
        let expected = if track.source == Source::Mic {
            4.0
        } else {
            5.0
        };
        assert!(
            (seconds - expected).abs() < 0.05,
            "{:?}: {seconds} s",
            track.source
        );
        assert_eq!(
            decoded.channels,
            if track.source == Source::Mic { 1 } else { 2 }
        );
    }
    engine.shutdown().unwrap();
}

#[test]
fn the_mic_hearing_the_speakers_is_deduplicated() {
    let setup = setup();
    // The mic picks up the remote speaker, at the same time and level.
    wav(&setup.mic, 48_000, 1, &[(2.0, 0.0), (2.0, 0.5), (1.0, 0.0)]);
    let (engine, events) = Engine::start(config(&setup, FakeModels::default())).unwrap();
    let (meeting, seen) = record(&engine, &events);

    let live_mic = seen
        .iter()
        .filter(|e| matches!(e, Event::Segment(s) if s.voice == Voice::Me))
        .count();
    assert_eq!(live_mic, 1, "the echo shows up live");
    let voices: Vec<_> = engine
        .store()
        .transcript(meeting)
        .unwrap()
        .iter()
        .map(|s| s.voice.source())
        .collect();
    assert_eq!(voices, [Source::System], "and is gone once processed");
    engine.shutdown().unwrap();
}

#[test]
fn invalid_commands_are_rejected_and_shutdown_closes_events() {
    let setup = setup();
    let (engine, events) = Engine::start(config(&setup, FakeModels::default())).unwrap();
    engine.send(Command::StopRecording).unwrap();
    assert_eq!(
        until(&events, |_| true),
        [Event::Error(EngineError::NotRecording)]
    );
    engine.send(Command::StartRecording).unwrap();
    let Some(Event::RecordingStarted { meeting }) = until(&events, |_| true).pop() else {
        panic!("expected RecordingStarted")
    };
    engine.send(Command::StartRecording).unwrap();
    assert_eq!(
        until(&events, |e| matches!(e, Event::Error(_))).pop(),
        Some(Event::Error(EngineError::AlreadyRecording { meeting }))
    );
    engine.send(Command::DeleteMeeting(meeting)).unwrap();
    assert!(matches!(
        until(&events, |e| matches!(e, Event::Error(_))).pop(),
        Some(Event::Error(EngineError::NotAllowed(_)))
    ));
    engine.send(Command::StopRecording).unwrap();
    until(&events, ready(meeting));
    engine.shutdown().unwrap();
    assert!(events.recv().is_err(), "channel should be closed");
}

#[test]
fn a_speech_model_change_applies_from_the_next_recording() {
    let setup = setup();
    let models = FakeModels::default();
    let speech_models = models.speech_models.clone();
    let (engine, events) = Engine::start(config(&setup, models)).unwrap();

    // Switched mid-recording: this meeting keeps the model it started with.
    engine.send(Command::StartRecording).unwrap();
    let seen = until(&events, |e| matches!(e, Event::RecordingStarted { .. }));
    let Some(Event::RecordingStarted { meeting }) = seen.last().cloned() else {
        unreachable!()
    };
    engine
        .send(Command::UseSpeechModel(SpeechModel::ParakeetV2))
        .unwrap();
    engine.send(Command::StopRecording).unwrap();
    until(&events, ready(meeting));

    record(&engine, &events);
    engine.shutdown().unwrap();
    assert_eq!(
        *speech_models.lock().unwrap(),
        [SpeechModel::ParakeetUltra, SpeechModel::ParakeetV2]
    );
}

#[test]
fn downloading_an_installed_model_reports_it_ready() {
    let setup = setup();
    let (engine, events) = Engine::start(config(&setup, FakeModels::default())).unwrap();
    engine
        .send(Command::DownloadModels(SpeechModel::Orukeet.into()))
        .unwrap();
    assert_eq!(
        until(&events, |_| true),
        [Event::ModelsReady(SpeechModel::Orukeet.into())]
    );
    engine.shutdown().unwrap();
}

#[test]
fn deleting_a_speech_model_removes_its_files_but_not_the_one_in_use() {
    let setup = setup();
    let models_dir = setup.data.models();
    let v3 = SpeechModel::ParakeetV3.dir(&models_dir);
    let ultra = SpeechModel::ParakeetUltra.dir(&models_dir);
    for dir in [&v3, &ultra] {
        std::fs::create_dir_all(dir).unwrap();
        std::fs::write(dir.join("vocab.txt"), "a").unwrap();
    }
    let (engine, events) = Engine::start(config(&setup, FakeModels::default())).unwrap();

    engine
        .send(Command::DeleteModels(SpeechModel::ParakeetUltra.into()))
        .unwrap();
    let refused = until(&events, |_| true);
    assert!(
        matches!(&refused[..], [Event::Error(EngineError::NotAllowed(_))]),
        "{refused:?}"
    );
    assert!(ultra.exists());

    engine
        .send(Command::DeleteModels(SpeechModel::ParakeetV3.into()))
        .unwrap();
    assert_eq!(
        until(&events, |_| true),
        [Event::ModelsDeleted(SpeechModel::ParakeetV3.into())]
    );
    assert!(!v3.exists());
    engine.shutdown().unwrap();
}

#[test]
fn recording_and_importing_need_the_models() {
    let setup = setup();
    let models = FakeModels {
        missing: true,
        ..FakeModels::default()
    };
    let (engine, events) = Engine::start(config(&setup, models)).unwrap();
    engine.send(Command::StartRecording).unwrap();
    assert_eq!(
        until(&events, |_| true),
        [Event::Error(EngineError::ModelsMissing)]
    );
    engine
        .send(Command::ImportFile(setup.system.clone()))
        .unwrap();
    assert_eq!(
        until(&events, |_| true),
        [Event::Error(EngineError::ModelsMissing)]
    );
    assert_eq!(engine.store().meetings().unwrap(), []);
    engine.shutdown().unwrap();
}

struct BrokenCapture;

impl CaptureSource for BrokenCapture {
    fn start(&self, _: Instant, _: Duration, _: Sinks) -> Result<Box<dyn Capture>, BoxError> {
        Err("no audio devices".into())
    }
}

#[test]
fn a_capture_that_cannot_start_leaves_no_meeting() {
    let setup = setup();
    let config = config(&setup, FakeModels::default()).with_capture(BrokenCapture);
    let (engine, events) = Engine::start(config).unwrap();
    engine.send(Command::StartRecording).unwrap();
    let seen = until(&events, |_| true);
    assert!(
        matches!(&seen[..], [Event::Error(EngineError::Capture(_))]),
        "{seen:?}"
    );
    assert_eq!(engine.store().meetings().unwrap(), []);
    engine.shutdown().unwrap();
}

#[test]
fn a_crash_while_recording_leaves_an_interrupted_meeting_that_can_be_finalised() {
    let setup = setup();
    let started_at = SystemTime::now() - Duration::from_secs(60);
    // Simulate a crash: a meeting stuck in Recording, a segment already
    // committed, and a system track whose writer was killed mid-page.
    let meeting = {
        let store = Store::open(&setup.data).unwrap();
        let meeting = store.create_meeting(started_at).unwrap();
        let path = monday_core::store::track_path(&setup.data, meeting, Source::System);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let mut writer = opus_file::OpusWriter::create(&path, 1).unwrap();
        writer.write(&vec![0.5; 48_000 * 3]).unwrap();
        writer.write(&vec![0.0; 10_000]).unwrap();
        std::mem::forget(writer);
        store
            .add_track(&monday_core::meeting::Track {
                meeting,
                source: Source::System,
                audio_path: path,
                sample_rate_hz: NonZeroU32::new(48_000).unwrap(),
                channels: std::num::NonZeroU16::new(1).unwrap(),
            })
            .unwrap();
        store
            .insert_segment(
                meeting,
                Source::System,
                Span::between(Duration::from_millis(500), Duration::from_millis(2_500)),
                "before the crash",
                &[],
            )
            .unwrap();
        meeting
    };

    let (engine, events) = Engine::start(config(&setup, FakeModels::default())).unwrap();
    assert_eq!(
        engine.store().meeting(meeting).unwrap().unwrap().state,
        MeetingState::Interrupted
    );
    engine.send(Command::ProcessMeeting(meeting)).unwrap();
    until(&events, ready(meeting));

    let found = engine.store().meeting(meeting).unwrap().unwrap();
    let MeetingState::Ready { ended_at } = found.state else {
        panic!("not ready: {:?}", found.state)
    };
    // The end time comes from the surviving audio: three full seconds.
    let length = ended_at.duration_since(started_at).unwrap();
    assert!((length.as_secs_f64() - 3.0).abs() < 0.05, "{length:?}");
    let transcript = engine.store().transcript(meeting).unwrap();
    assert!(matches!(transcript[0].voice, Voice::Remote(Some(_))));
    engine.shutdown().unwrap();
}

#[test]
fn a_failed_meeting_can_be_retried() {
    let setup = setup();
    let models = FakeModels::default();
    models.diarizer_failures.store(1, Ordering::SeqCst);
    let (engine, events) = Engine::start(config(&setup, models)).unwrap();
    engine.send(Command::StartRecording).unwrap();
    engine.send(Command::StopRecording).unwrap();
    let seen = until(&events, |e| matches!(e, Event::MeetingFailed { .. }));
    let Some(Event::MeetingFailed { meeting, error }) = seen.last().cloned() else {
        unreachable!()
    };
    assert!(error.contains("diarizer exploded"), "{error}");
    assert!(matches!(
        engine.store().meeting(meeting).unwrap().unwrap().state,
        MeetingState::Failed { .. }
    ));

    engine.send(Command::ProcessMeeting(meeting)).unwrap();
    // The retry is announced at once, before any progress, so a UI can stop
    // offering it.
    assert_eq!(
        until(&events, |_| true),
        [Event::MeetingChanged { meeting }]
    );
    until(&events, ready(meeting));
    assert_eq!(engine.store().speakers(meeting).unwrap().len(), 1);
    // A ready meeting cannot be processed again.
    engine.send(Command::ProcessMeeting(meeting)).unwrap();
    assert!(matches!(
        until(&events, |_| true).pop(),
        Some(Event::Error(EngineError::NotAllowed(_)))
    ));
    engine.shutdown().unwrap();
}

/// Asks for `redo` again and waits for its outcome. Returns what was seen.
fn redo(
    engine: &Engine,
    events: &Receiver<Event>,
    meeting: MeetingId,
    redo: Redo,
    part: Option<Span>,
) -> Vec<Event> {
    engine
        .send(Command::Redo {
            meeting,
            redo,
            part,
            speech: None,
        })
        .unwrap();
    until(events, |e| {
        matches!(e, Event::Redone { .. } | Event::RedoFailed { .. })
    })
}

#[test]
fn a_ready_meeting_can_have_its_speakers_found_again() {
    let setup = setup();
    let models = FakeModels::default();
    let (engine, events) = Engine::start(config(&setup, models.clone())).unwrap();
    let (meeting, _) = record(&engine, &events);
    let speaker = engine.store().speakers(meeting).unwrap()[0].id;
    engine
        .send(Command::RenameSpeaker {
            speaker,
            name: Some("Ana".into()),
        })
        .unwrap();
    until(&events, |e| matches!(e, Event::MeetingChanged { .. }));
    let before = engine.store().transcript(meeting).unwrap();

    let seen = redo(&engine, &events, meeting, Redo::Speakers, None);
    assert_eq!(
        seen.first(),
        Some(&Event::Redoing {
            meeting,
            redo: Redo::Speakers,
            progress: 0.0
        }),
        "announced at once"
    );
    assert_eq!(
        seen.last(),
        Some(&Event::Redone {
            meeting,
            redo: Redo::Speakers
        }),
        "{seen:?}"
    );
    assert_eq!(
        models.diarizers.load(Ordering::Relaxed),
        2,
        "diarized twice"
    );
    // The same voice is found where Ana was, so she keeps her name, and
    // the meeting never left `Ready`.
    let speakers = engine.store().speakers(meeting).unwrap();
    assert_eq!(speakers.len(), 1);
    assert_eq!(
        (speakers[0].id, speakers[0].name.as_deref()),
        (speaker, Some("Ana"))
    );
    assert_eq!(engine.store().transcript(meeting).unwrap(), before);
    assert!(matches!(
        engine.store().meeting(meeting).unwrap().unwrap().state,
        MeetingState::Ready { .. }
    ));
    engine.shutdown().unwrap();
}

/// The meeting's lines as (voice, text), in order.
fn lines(store: &Store, meeting: MeetingId) -> Vec<(Voice, String)> {
    store
        .transcript(meeting)
        .unwrap()
        .into_iter()
        .map(|s| (s.voice, s.text))
        .collect()
}

#[test]
fn a_ready_meeting_can_be_transcribed_again_keeping_its_speakers() {
    let setup = setup();
    square_wav(&setup.mic, 1, &[(1.0, 0.0), (2.0, 0.3), (1.0, 0.0)]);
    square_wav(&setup.system, 2, &[(2.0, 0.0), (2.0, 0.5), (1.0, 0.0)]);
    let models = FakeModels::default();
    let (engine, events) = Engine::start(config(&setup, models.clone())).unwrap();
    let (meeting, _) = record(&engine, &events);
    let speaker = engine.store().speakers(meeting).unwrap()[0].id;
    engine
        .send(Command::RenameSpeaker {
            speaker,
            name: Some("Ana".into()),
        })
        .unwrap();
    until(&events, |e| matches!(e, Event::MeetingChanged { .. }));

    // As if with another speech model.
    models.shout.store(true, Ordering::SeqCst);
    let seen = redo(&engine, &events, meeting, Redo::Transcript, None);
    assert_eq!(
        seen.first(),
        Some(&Event::Redoing {
            meeting,
            redo: Redo::Transcript,
            progress: 0.0
        }),
        "announced at once"
    );
    assert_eq!(
        seen.last(),
        Some(&Event::Redone {
            meeting,
            redo: Redo::Transcript
        }),
        "{seen:?}"
    );

    // Every line is new, the speaker and their name are kept, and the
    // meeting never left `Ready`.
    assert_eq!(
        lines(engine.store(), meeting),
        [
            (Voice::Me, "ONE TWO THREE FOUR".into()),
            (
                Voice::Remote(Some(speaker)),
                "ALPHA BETA GAMMA DELTA".into()
            ),
        ]
    );
    let speakers = engine.store().speakers(meeting).unwrap();
    assert_eq!(speakers.len(), 1);
    assert_eq!(speakers[0].name.as_deref(), Some("Ana"));
    assert!(matches!(
        engine.store().meeting(meeting).unwrap().unwrap().state,
        MeetingState::Ready { .. }
    ));
    assert_eq!(
        models.diarizers.load(Ordering::Relaxed),
        1,
        "not diarized again"
    );
    engine.shutdown().unwrap();
}

#[test]
fn a_meeting_remembers_the_speech_model_that_transcribed_it() {
    let setup = setup();
    square_wav(&setup.mic, 1, &[(0.5, 0.0), (1.0, 0.3), (6.5, 0.0)]);
    square_wav(
        &setup.system,
        2,
        &[(3.0, 0.0), (1.0, 0.5), (2.0, 0.0), (1.0, 0.5), (1.0, 0.0)],
    );
    let models = FakeModels::default();
    let (engine, events) = Engine::start(config(&setup, models.clone())).unwrap();
    let (meeting, _) = record(&engine, &events);
    let recorded = engine.store().transcription(meeting).unwrap();
    assert!(recorded.speech.is_some(), "{recorded:?}");
    assert_eq!(recorded.again_at, None);

    // Another model for the whole meeting, without changing the setting.
    let other = SpeechModel::ParakeetV2;
    assert_ne!(recorded.speech, Some(other));
    engine
        .send(Command::Redo {
            meeting,
            redo: Redo::Transcript,
            part: None,
            speech: Some(other),
        })
        .unwrap();
    until(&events, |e| matches!(e, Event::Redone { .. }));
    assert_eq!(models.speech_models.lock().unwrap().last(), Some(&other));
    let again = engine.store().transcription(meeting).unwrap();
    assert_eq!(again.speech, Some(other));
    assert!(again.again_at.is_some());

    // One stretch with the setting's model leaves a mix, so no one model.
    let line = engine.store().transcript(meeting).unwrap()[0].span;
    redo(&engine, &events, meeting, Redo::Transcript, Some(line));
    assert_eq!(engine.store().transcription(meeting).unwrap().speech, None);
    engine.shutdown().unwrap();
}

#[test]
fn one_stretch_is_transcribed_again_and_the_rest_kept() {
    let setup = setup();
    // The mic speaks at 0.5–1.5 s; the remote speaker at 3–4 s and 6–7 s.
    square_wav(&setup.mic, 1, &[(0.5, 0.0), (1.0, 0.3), (6.5, 0.0)]);
    square_wav(
        &setup.system,
        2,
        &[(3.0, 0.0), (1.0, 0.5), (2.0, 0.0), (1.0, 0.5), (1.0, 0.0)],
    );
    let models = FakeModels::default();
    let (engine, events) = Engine::start(config(&setup, models.clone())).unwrap();
    let (meeting, _) = record(&engine, &events);
    let speaker = engine.store().speakers(meeting).unwrap()[0].id;
    let before = engine.store().transcript(meeting).unwrap();
    assert_eq!(before.len(), 3, "{before:?}");
    let (first, last) = (before[1].clone(), before[2].clone());

    models.shout.store(true, Ordering::SeqCst);
    // Part of the last line is enough: a stretch takes whole lines.
    let part = Span::between(
        last.span.start + Duration::from_millis(100),
        last.span.end(),
    );
    let seen = redo(&engine, &events, meeting, Redo::Transcript, Some(part));
    assert_eq!(
        seen.last(),
        Some(&Event::Redone {
            meeting,
            redo: Redo::Transcript
        }),
        "{seen:?}"
    );

    let after = engine.store().transcript(meeting).unwrap();
    assert_eq!(
        lines(engine.store(), meeting),
        [
            (Voice::Me, "one two three four".into()),
            (
                Voice::Remote(Some(speaker)),
                "alpha beta gamma delta".into()
            ),
            (
                Voice::Remote(Some(speaker)),
                "ALPHA BETA GAMMA DELTA".into()
            ),
        ]
    );
    // The lines outside the stretch are untouched, ids included.
    assert_eq!(after[..2], before[..2]);
    assert_eq!(after[1], first);
    // The new line sits where the old one did.
    assert!(
        near(after[2].span.start, last.span.start.as_secs_f64()),
        "{:?}",
        after[2].span
    );
    engine.shutdown().unwrap();
}

#[test]
fn speakers_are_found_again_in_one_stretch_and_the_rest_kept() {
    let setup = setup();
    // The remote speaker at 3–4 s and 6–7 s.
    square_wav(
        &setup.system,
        2,
        &[(3.0, 0.0), (1.0, 0.5), (2.0, 0.0), (1.0, 0.5), (1.0, 0.0)],
    );
    let models = FakeModels::default();
    let (engine, events) = Engine::start(config(&setup, models.clone())).unwrap();
    let (meeting, _) = record(&engine, &events);
    let before = engine.store().transcript(meeting).unwrap();
    let last = before
        .iter()
        .rfind(|s| matches!(s.voice, Voice::Remote(_)))
        .unwrap()
        .clone();
    // The last remote line goes to nobody, as if it were missed.
    engine
        .store()
        .relabel_lines(
            meeting,
            &[Relabel::Whole {
                segment: last.id,
                speaker: None,
            }],
            &[],
        )
        .unwrap();

    let part = Span::between(last.span.start, last.span.end());
    let seen = redo(&engine, &events, meeting, Redo::Speakers, Some(part));
    assert!(
        matches!(seen.last(), Some(Event::Redone { .. })),
        "{seen:?}"
    );
    // The stretch had no speaker to match, so its voice is a new one. The
    // lines outside it are untouched.
    let after = engine.store().transcript(meeting).unwrap();
    let speakers = engine.store().speakers(meeting).unwrap();
    assert_eq!(speakers.len(), 2, "{speakers:?}");
    let found = after.iter().find(|s| s.id == last.id).unwrap();
    assert_eq!(found.voice, Voice::Remote(Some(speakers[1].id)));
    let others = |lines: &[Segment]| -> Vec<Segment> {
        lines.iter().filter(|s| s.id != last.id).cloned().collect()
    };
    assert_eq!(others(&after), others(&before));
    engine.shutdown().unwrap();
}

#[test]
fn a_line_can_be_corrected_by_hand() {
    let setup = setup();
    let (engine, events) = Engine::start(config(&setup, FakeModels::default())).unwrap();
    let (meeting, _) = record(&engine, &events);
    let line = engine.store().transcript(meeting).unwrap()[1].clone();
    engine
        .send(Command::EditSegment {
            segment: line.id,
            text: "Alpha, beta and gamma.".into(),
        })
        .unwrap();
    assert_eq!(
        until(&events, |_| true),
        [Event::MeetingChanged { meeting }]
    );
    let edited = engine.store().transcript(meeting).unwrap()[1].clone();
    assert_eq!((edited.id, edited.voice), (line.id, line.voice));
    assert_eq!(edited.text, "Alpha, beta and gamma.");

    // Blank text is refused, and the line stays.
    engine
        .send(Command::EditSegment {
            segment: line.id,
            text: " ".into(),
        })
        .unwrap();
    assert!(matches!(
        until(&events, |_| true).pop(),
        Some(Event::Error(_))
    ));
    assert_eq!(engine.store().transcript(meeting).unwrap()[1], edited);
    engine.shutdown().unwrap();
}

#[test]
fn only_a_ready_meeting_can_be_processed_again() {
    let setup = setup();
    let (engine, events) = Engine::start(config(&setup, FakeModels::default())).unwrap();
    engine
        .send(Command::Redo {
            meeting: MeetingId::new(99),
            redo: Redo::Transcript,
            part: None,
            speech: None,
        })
        .unwrap();
    assert!(matches!(
        until(&events, |_| true).pop(),
        Some(Event::Error(EngineError::NotAllowed(_)))
    ));
    engine.send(Command::StartRecording).unwrap();
    let Some(Event::RecordingStarted { meeting }) =
        until(&events, |e| matches!(e, Event::RecordingStarted { .. })).pop()
    else {
        unreachable!()
    };
    engine
        .send(Command::Redo {
            meeting,
            redo: Redo::Speakers,
            part: None,
            speech: None,
        })
        .unwrap();
    assert!(matches!(
        until(&events, |e| matches!(e, Event::Error(_))).pop(),
        Some(Event::Error(EngineError::NotAllowed(_)))
    ));
    engine.shutdown().unwrap();
}

#[test]
fn quitting_mid_processing_resumes_on_the_next_start() {
    let setup = setup();
    let (engine, events) = Engine::start(config(&setup, FakeModels::default())).unwrap();
    engine.send(Command::StartRecording).unwrap();
    // Shutting down stops the recording and transcribes it, but leaves
    // diarization for later.
    engine.shutdown().unwrap();
    let seen: Vec<Event> = events.try_iter().collect();
    assert!(
        seen.iter()
            .any(|e| matches!(e, Event::RecordingStopped { .. }))
    );
    assert!(!seen.iter().any(|e| matches!(e, Event::MeetingReady { .. })));
    assert!(
        seen.iter().any(|e| matches!(e, Event::Segment(_))),
        "transcribed before quitting"
    );
    let meeting = Store::open(&setup.data).unwrap().meetings().unwrap()[0].clone();
    assert!(matches!(meeting.state, MeetingState::Processing { .. }));

    let (engine, events) = Engine::start(config(&setup, FakeModels::default())).unwrap();
    until(&events, ready(meeting.id));
    engine.shutdown().unwrap();
}

#[test]
fn labelling_and_deleting() {
    let setup = setup();
    let (engine, events) = Engine::start(config(&setup, FakeModels::default())).unwrap();
    let (meeting, _) = record(&engine, &events);
    let changed = |events: &Receiver<Event>| {
        assert_eq!(until(events, |_| true), [Event::MeetingChanged { meeting }]);
    };

    engine
        .send(Command::RenameMeeting {
            meeting,
            title: Some("Planning".into()),
        })
        .unwrap();
    changed(&events);
    let speaker = engine.store().speakers(meeting).unwrap()[0].id;
    engine
        .send(Command::RenameSpeaker {
            speaker,
            name: Some("Ada".into()),
        })
        .unwrap();
    changed(&events);
    assert_eq!(
        engine.store().speakers(meeting).unwrap()[0].name.as_deref(),
        Some("Ada")
    );
    assert_eq!(
        engine
            .store()
            .meeting(meeting)
            .unwrap()
            .unwrap()
            .title
            .as_deref(),
        Some("Planning")
    );
    for tag in [" Acme ", "ACME", "Hiring"] {
        engine
            .send(Command::TagMeeting {
                meeting,
                tag: tag.into(),
            })
            .unwrap();
        changed(&events);
    }
    engine
        .send(Command::UntagMeeting {
            meeting,
            tag: "hiring".into(),
        })
        .unwrap();
    changed(&events);
    assert_eq!(
        engine.store().meeting(meeting).unwrap().unwrap().tags,
        ["Acme"]
    );
    let gamma = Query::parse("gamma tag:acme");
    let found = engine.store().find(&gamma, 10).unwrap();
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].hits.len(), 1);

    let audio = setup.data.meeting_audio(meeting);
    assert!(audio.exists());
    engine.send(Command::DeleteMeeting(meeting)).unwrap();
    assert_eq!(
        until(&events, |_| true),
        [Event::MeetingDeleted { meeting }]
    );
    assert!(!audio.exists());
    assert_eq!(engine.store().find(&gamma, 10).unwrap(), []);
    assert_eq!(engine.store().tags().unwrap(), []);
    engine.shutdown().unwrap();
}

/// A room whose sound plays on the wall clock whether or not Monday
/// listens, like real devices: a capture hears only what plays while it
/// runs. `(from, to, level)` parts in seconds after the first start.
#[derive(Clone)]
struct LiveRoom {
    mic: Vec<(f64, f64, f32)>,
    system: Vec<(f64, f64, f32)>,
    /// When the sound began: the first start.
    epoch: Arc<OnceLock<Instant>>,
    /// Captures running now. Zero means the devices are released.
    running: Arc<AtomicUsize>,
    /// Makes the next start fail, as when a device has gone.
    refuse: Arc<AtomicBool>,
}

/// 10 ms blocks at 48 kHz mono.
const ROOM_BLOCK: Duration = Duration::from_millis(10);
const ROOM_FORMAT: Format = Format {
    sample_rate_hz: NonZeroU32::new(48_000).unwrap(),
    channels: NonZeroU16::new(1).unwrap(),
};

impl LiveRoom {
    fn level(parts: &[(f64, f64, f32)], at: f64) -> f32 {
        parts
            .iter()
            .find(|(from, to, _)| (*from..*to).contains(&at))
            .map_or(0.0, |part| part.2)
    }
}

struct RoomCapture {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
    running: Arc<AtomicUsize>,
}

impl Capture for RoomCapture {
    fn format(&self, _: Source) -> Format {
        ROOM_FORMAT
    }
}

impl Drop for RoomCapture {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(thread) = self.thread.take() {
            thread.join().unwrap();
        }
        self.running.fetch_sub(1, Ordering::SeqCst);
    }
}

impl CaptureSource for LiveRoom {
    fn start(
        &self,
        origin: Instant,
        from: Duration,
        sinks: Sinks,
    ) -> Result<Box<dyn Capture>, BoxError> {
        if self.refuse.swap(false, Ordering::SeqCst) {
            return Err("the device is gone".into());
        }
        let epoch = *self.epoch.get_or_init(Instant::now);
        let room = self.clone();
        let stop = Arc::new(AtomicBool::new(false));
        let thread_stop = stop.clone();
        self.running.fetch_add(1, Ordering::SeqCst);
        let thread = thread::spawn(move || {
            // The block playing now, then each block once it has played.
            let mut block = (epoch.elapsed().as_nanos() / ROOM_BLOCK.as_nanos()) as u32;
            while !thread_stop.load(Ordering::SeqCst) {
                let start = epoch + ROOM_BLOCK * block;
                if let Some(wait) = (start + ROOM_BLOCK).checked_duration_since(Instant::now()) {
                    thread::sleep(wait);
                }
                let wall = (ROOM_BLOCK * block).as_secs_f64();
                block += 1;
                // Like a device: nothing from before this capture began.
                let at = start.saturating_duration_since(origin);
                if at < from {
                    continue;
                }
                for (source, parts) in [(Source::Mic, &room.mic), (Source::System, &room.system)] {
                    let buffer = Buffer {
                        source,
                        at,
                        sample_rate_hz: ROOM_FORMAT.sample_rate_hz,
                        channels: ROOM_FORMAT.channels,
                        samples: vec![LiveRoom::level(parts, wall); 480],
                    };
                    let _ = sinks.track(source).send(Feed::Audio(buffer));
                }
            }
        });
        Ok(Box::new(RoomCapture {
            stop,
            thread: Some(thread),
            running: self.running.clone(),
        }))
    }
}

/// Remote speech before the pause, the user talking during it, and remote
/// speech after it. Pauses at 1.2 s and resumes at 2.6 s, on the wall clock.
fn room() -> LiveRoom {
    LiveRoom {
        mic: vec![(1.5, 2.3, 0.5)],
        system: vec![(0.3, 0.9, 0.5), (3.0, 3.6, 0.3)],
        epoch: Arc::default(),
        running: Arc::default(),
        refuse: Arc::default(),
    }
}

fn sleep_until(epoch: Instant, seconds: f64) {
    if let Some(wait) =
        (epoch + Duration::from_secs_f64(seconds)).checked_duration_since(Instant::now())
    {
        thread::sleep(wait);
    }
}

fn near(actual: Duration, seconds: f64) -> bool {
    (actual.as_secs_f64() - seconds).abs() < 0.15
}

fn paused_at(seen: &[Event]) -> Vec<Duration> {
    seen.iter()
        .filter_map(|e| match e {
            Event::RecordingPaused { at, .. } => Some(*at),
            _ => None,
        })
        .collect()
}

fn segments(seen: &[Event]) -> Vec<(Source, f64, String)> {
    seen.iter()
        .filter_map(|e| match e {
            Event::Segment(s) => {
                Some((s.voice.source(), s.span.start.as_secs_f64(), s.text.clone()))
            }
            _ => None,
        })
        .collect()
}

#[test]
fn a_pause_captures_nothing_and_takes_no_meeting_time() {
    let setup = setup();
    let room = room();
    let config = config(&setup, FakeModels::default()).with_capture(room.clone());
    let (engine, events) = Engine::start(config).unwrap();
    engine.send(Command::StartRecording).unwrap();
    let mut seen = until(&events, |e| matches!(e, Event::RecordingStarted { .. }));
    let Some(Event::RecordingStarted { meeting }) = seen.last().cloned() else {
        unreachable!()
    };
    let epoch = *room.epoch.get().unwrap();

    sleep_until(epoch, 1.2);
    engine.send(Command::PauseRecording).unwrap();
    // A second press changes nothing.
    engine.send(Command::PauseRecording).unwrap();
    seen.extend(until(&events, |e| {
        matches!(e, Event::RecordingPaused { .. })
    }));
    assert_eq!(room.running.load(Ordering::SeqCst), 0, "devices released");
    // The speech before the pause is stored during the pause, without
    // waiting for the silence after it.
    seen.extend(until(&events, |e| matches!(e, Event::Segment(_))));

    sleep_until(epoch, 2.6);
    engine.send(Command::ResumeRecording).unwrap();
    seen.extend(until(&events, |e| {
        matches!(e, Event::RecordingResumed { .. })
    }));
    sleep_until(epoch, 4.0);
    engine.send(Command::StopRecording).unwrap();
    seen.extend(until(&events, ready(meeting)));

    let paused_at = paused_at(&seen);
    assert_eq!(paused_at.len(), 1, "{seen:#?}");
    assert!(near(paused_at[0], 1.2), "paused at {:?}", paused_at[0]);
    let resumed = seen
        .iter()
        .position(|e| matches!(e, Event::RecordingResumed { .. }))
        .unwrap();
    let before = segments(&seen[..resumed]);
    assert!(
        matches!(&before[..], [(Source::System, _, text)] if text == "alpha beta gamma delta"),
        "{before:?}"
    );

    // What was said during the pause is not there, and the speech after it
    // carries straight on from the pause point: 3.0 s less the 1.4 s pause.
    let transcript: Vec<_> = engine
        .store()
        .transcript(meeting)
        .unwrap()
        .into_iter()
        .map(|s| (s.voice.source(), s.span.start, s.text))
        .collect();
    assert_eq!(transcript.len(), 2, "{transcript:?}");
    assert!(
        transcript
            .iter()
            .all(|(source, ..)| *source == Source::System)
    );
    assert!(near(transcript[0].1, 0.3), "{transcript:?}");
    assert_eq!(transcript[1].2, "one two three four");
    assert!(near(transcript[1].1, 1.6), "{transcript:?}");

    let pauses = engine.store().pauses(meeting).unwrap();
    assert_eq!(pauses.len(), 1);
    assert!(near(pauses[0].at, 1.2), "{pauses:?}");
    assert!(near(pauses[0].length.unwrap(), 1.4), "{pauses:?}");
    // Both tracks hold the recorded time only.
    for track in engine.store().tracks(meeting).unwrap() {
        let length = opus_file::duration(&track.audio_path).unwrap();
        assert!(near(length, 2.6), "{:?} track is {length:?}", track.source);
    }
    // The meeting's own length is wall-clock time, pause included.
    let found = engine.store().meeting(meeting).unwrap().unwrap();
    let ended_at = found.state.ended_at().unwrap();
    assert!(near(
        ended_at.duration_since(found.started_at).unwrap(),
        4.0
    ));
    engine.shutdown().unwrap();
}

#[test]
fn new_devices_take_over_a_recording_without_a_pause() {
    let setup = setup();
    let room = room();
    let config = config(&setup, FakeModels::default()).with_capture(room.clone());
    let (engine, events) = Engine::start(config).unwrap();
    engine.send(Command::StartRecording).unwrap();
    let seen = until(&events, |e| matches!(e, Event::RecordingStarted { .. }));
    let Some(Event::RecordingStarted { meeting }) = seen.last().cloned() else {
        unreachable!()
    };
    let epoch = *room.epoch.get().unwrap();

    sleep_until(epoch, 1.0);
    // Devices that do not exist, so no real one opens: their tracks get
    // silence while capture keeps looking for them.
    engine
        .send(Command::UseDevices(CpalSource {
            mic: Some("monday test: no such mic".into()),
            system: Some("monday test: no such output".into()),
        }))
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    while room.running.load(Ordering::SeqCst) > 0 {
        assert!(
            Instant::now() < deadline,
            "the old devices were not released"
        );
        thread::sleep(Duration::from_millis(10));
    }
    sleep_until(epoch, 2.0);
    engine.send(Command::StopRecording).unwrap();
    until(&events, ready(meeting));

    assert!(engine.store().pauses(meeting).unwrap().is_empty());
    // The tracks run the whole meeting: the room, then the new devices'
    // silence.
    for track in engine.store().tracks(meeting).unwrap() {
        let length = opus_file::duration(&track.audio_path).unwrap();
        assert!(near(length, 2.0), "{:?} track is {length:?}", track.source);
    }
    engine.shutdown().unwrap();
}

#[test]
fn several_pauses_and_the_recorded_time_add_up_to_the_meeting() {
    let setup = setup();
    let room = room();
    let config = config(&setup, FakeModels::default()).with_capture(room.clone());
    let (engine, events) = Engine::start(config).unwrap();
    engine.send(Command::StartRecording).unwrap();
    let Some(Event::RecordingStarted { meeting }) = until(&events, |_| true).pop() else {
        panic!("expected RecordingStarted")
    };
    let epoch = *room.epoch.get().unwrap();
    let mut seen = Vec::new();
    for (pause, resume) in [(0.5, 0.8), (1.1, 1.4)] {
        sleep_until(epoch, pause);
        engine.send(Command::PauseRecording).unwrap();
        seen.extend(until(&events, |e| {
            matches!(e, Event::RecordingPaused { .. })
        }));
        sleep_until(epoch, resume);
        engine.send(Command::ResumeRecording).unwrap();
        seen.extend(until(&events, |e| {
            matches!(e, Event::RecordingResumed { .. })
        }));
    }
    sleep_until(epoch, 2.0);
    engine.send(Command::StopRecording).unwrap();
    seen.extend(until(&events, ready(meeting)));

    // The second pause is at 1.1 s less the first pause's 0.3 s.
    let pauses = engine.store().pauses(meeting).unwrap();
    assert_eq!(pauses.len(), 2, "{pauses:?}");
    assert!(
        near(pauses[0].at, 0.5) && near(pauses[1].at, 0.8),
        "{pauses:?}"
    );
    let resumed: Vec<Duration> = seen
        .iter()
        .filter_map(|e| match e {
            Event::RecordingResumed { paused_for, .. } => Some(*paused_for),
            _ => None,
        })
        .collect();
    for (pause, told) in pauses.iter().zip(&resumed) {
        let length = pause.length.unwrap();
        assert!(near(length, 0.3), "{pauses:?}");
        // The event and the store agree, to the stored millisecond.
        assert_eq!(length.as_millis(), told.as_millis());
    }
    // Recorded time and the pauses make up the whole meeting, with no
    // time counted twice.
    let all_paused: Duration = pauses.iter().filter_map(|p| p.length).sum();
    let found = engine.store().meeting(meeting).unwrap().unwrap();
    let wall = found
        .state
        .ended_at()
        .unwrap()
        .duration_since(found.started_at)
        .unwrap();
    for track in engine.store().tracks(meeting).unwrap() {
        let length = opus_file::duration(&track.audio_path).unwrap();
        assert!(near(length, 1.4), "{:?} track is {length:?}", track.source);
        assert!(
            near(length + all_paused, wall.as_secs_f64()),
            "{length:?} + {all_paused:?} paused vs {wall:?}"
        );
    }
    engine.shutdown().unwrap();
}

#[test]
fn a_quick_resume_still_ends_the_speech_at_the_pause() {
    let setup = setup();
    let room = room();
    let config = config(&setup, FakeModels::default()).with_capture(room.clone());
    let (engine, events) = Engine::start(config).unwrap();
    engine.send(Command::StartRecording).unwrap();
    let Some(Event::RecordingStarted { meeting }) = until(&events, |_| true).pop() else {
        panic!("expected RecordingStarted")
    };
    let epoch = *room.epoch.get().unwrap();
    // Mid-sentence on the mic, which is loud from 1.5 s to 2.3 s.
    sleep_until(epoch, 1.9);
    engine.send(Command::PauseRecording).unwrap();
    engine.send(Command::ResumeRecording).unwrap();
    let mut seen = until(&events, |e| matches!(e, Event::RecordingResumed { .. }));
    sleep_until(epoch, 2.8);
    engine.send(Command::StopRecording).unwrap();
    seen.extend(until(&events, ready(meeting)));

    // The speech splits at the pause: no line spans it.
    let at = paused_at(&seen)[0].as_secs_f64();
    let mic: Vec<_> = engine
        .store()
        .transcript(meeting)
        .unwrap()
        .into_iter()
        .filter(|s| s.voice.source() == Source::Mic)
        .map(|s| (s.span.start.as_secs_f64(), s.span.end().as_secs_f64()))
        .collect();
    assert_eq!(mic.len(), 2, "pause at {at}: {mic:?}");
    // Line times come from the words, which the fake places on 10 ms blocks.
    assert!(mic[0].1 <= at + 0.05, "pause at {at}: {mic:?}");
    assert!(mic[1].0 >= at - 0.05, "pause at {at}: {mic:?}");
    engine.shutdown().unwrap();
}

#[test]
fn a_resume_that_cannot_start_capture_stays_paused() {
    let setup = setup();
    let room = room();
    let config = config(&setup, FakeModels::default()).with_capture(room.clone());
    let (engine, events) = Engine::start(config).unwrap();
    engine.send(Command::StartRecording).unwrap();
    let Some(Event::RecordingStarted { meeting }) = until(&events, |_| true).pop() else {
        panic!("expected RecordingStarted")
    };
    let epoch = *room.epoch.get().unwrap();
    sleep_until(epoch, 0.5);
    engine.send(Command::PauseRecording).unwrap();
    until(&events, |e| matches!(e, Event::RecordingPaused { .. }));

    room.refuse.store(true, Ordering::SeqCst);
    engine.send(Command::ResumeRecording).unwrap();
    let failed = until(&events, |e| matches!(e, Event::Error(_)));
    assert!(
        matches!(failed.last(), Some(Event::Error(EngineError::Capture(_)))),
        "{failed:?}"
    );
    assert_eq!(room.running.load(Ordering::SeqCst), 0);
    // Still paused: the pause is open, and pausing again changes nothing.
    engine.send(Command::PauseRecording).unwrap();
    assert!(matches!(
        &engine.store().pauses(meeting).unwrap()[..],
        [Pause { length: None, .. }]
    ));

    // The device is back; trying again resumes.
    sleep_until(epoch, 1.0);
    engine.send(Command::ResumeRecording).unwrap();
    let resumed = until(&events, |e| matches!(e, Event::RecordingResumed { .. }));
    assert!(
        resumed
            .iter()
            .all(|e| !matches!(e, Event::RecordingPaused { .. })),
        "{resumed:?}"
    );
    assert_eq!(room.running.load(Ordering::SeqCst), 1);
    sleep_until(epoch, 1.5);
    engine.send(Command::StopRecording).unwrap();
    until(&events, ready(meeting));
    let pauses = engine.store().pauses(meeting).unwrap();
    assert!(
        matches!(&pauses[..], [Pause { length: Some(length), .. }] if near(*length, 0.5)),
        "{pauses:?}"
    );
    engine.shutdown().unwrap();
}

#[test]
fn stopping_while_paused_ends_the_tracks_at_the_pause() {
    let setup = setup();
    let room = room();
    let config = config(&setup, FakeModels::default()).with_capture(room.clone());
    let (engine, events) = Engine::start(config).unwrap();
    // Pausing and resuming need a recording.
    engine.send(Command::PauseRecording).unwrap();
    engine.send(Command::ResumeRecording).unwrap();
    for _ in 0..2 {
        assert_eq!(
            until(&events, |_| true),
            [Event::Error(EngineError::NotRecording)]
        );
    }
    engine.send(Command::StartRecording).unwrap();
    let Some(Event::RecordingStarted { meeting }) = until(&events, |_| true).pop() else {
        panic!("expected RecordingStarted")
    };
    let epoch = *room.epoch.get().unwrap();
    sleep_until(epoch, 1.2);
    engine.send(Command::PauseRecording).unwrap();
    until(&events, |e| matches!(e, Event::RecordingPaused { .. }));
    sleep_until(epoch, 2.0);
    engine.send(Command::StopRecording).unwrap();
    until(&events, ready(meeting));

    let pauses = engine.store().pauses(meeting).unwrap();
    assert!(
        matches!(&pauses[..], [Pause { length: Some(length), .. }] if near(*length, 0.8)),
        "{pauses:?}"
    );
    for track in engine.store().tracks(meeting).unwrap() {
        let length = opus_file::duration(&track.audio_path).unwrap();
        assert!(near(length, 1.2), "{:?} track is {length:?}", track.source);
    }
    engine.shutdown().unwrap();
}

#[test]
fn a_crash_while_paused_keeps_everything_from_before_the_pause() {
    let setup = setup();
    let room = room();
    let config = config(&setup, FakeModels::default()).with_capture(room.clone());
    let (engine, events) = Engine::start(config.clone()).unwrap();
    engine.send(Command::StartRecording).unwrap();
    let Some(Event::RecordingStarted { meeting }) = until(&events, |_| true).pop() else {
        panic!("expected RecordingStarted")
    };
    let epoch = *room.epoch.get().unwrap();
    sleep_until(epoch, 1.2);
    engine.send(Command::PauseRecording).unwrap();
    until(&events, |e| matches!(e, Event::Segment(_)));
    // Wait until the paused workers have put their audio on disk.
    let tracks = engine.store().tracks(meeting).unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    while !tracks
        .iter()
        .all(|t| opus_file::duration(&t.audio_path).is_ok_and(|d| d.as_secs_f64() > 1.1))
    {
        assert!(Instant::now() < deadline, "audio never reached the disk");
        thread::sleep(Duration::from_millis(20));
    }
    // The app dies while paused: its threads never finish their files.
    std::mem::forget(engine);
    std::mem::forget(events);

    let (engine, events) = Engine::start(config).unwrap();
    let found = engine.store().meeting(meeting).unwrap().unwrap();
    assert_eq!(found.state, MeetingState::Interrupted);
    assert!(matches!(
        &engine.store().pauses(meeting).unwrap()[..],
        [Pause { length: None, .. }]
    ));
    assert_eq!(engine.store().transcript(meeting).unwrap().len(), 1);
    engine.send(Command::ProcessMeeting(meeting)).unwrap();
    until(&events, ready(meeting));
    let found = engine.store().meeting(meeting).unwrap().unwrap();
    let length = found
        .state
        .ended_at()
        .unwrap()
        .duration_since(found.started_at)
        .unwrap();
    // The audio runs to the pause point; how long the pause went on is lost.
    assert!(near(length, 1.2), "{length:?}");
    engine.shutdown().unwrap();
}

// ---- importing files (#16) ------------------------------------------------

fn imported(seen: &[Event]) -> MeetingId {
    seen.iter()
        .find_map(|e| match e {
            Event::Imported { meeting } => Some(*meeting),
            _ => None,
        })
        .unwrap_or_else(|| panic!("no Imported event in {seen:#?}"))
}

fn import_ended(e: &Event) -> bool {
    matches!(
        e,
        Event::MeetingReady { .. }
            | Event::MeetingFailed { .. }
            | Event::ImportCancelled
            | Event::ImportFailed { .. }
    )
}

/// Scratch tracks of imports left in the audio folder.
fn scratch_tracks(data: &DataDir) -> Vec<PathBuf> {
    std::fs::read_dir(data.audio()).map_or_default(|entries| {
        entries
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.to_string_lossy().ends_with(".opus.part"))
            .collect()
    })
}

/// A file with a loud stretch at 2–4 s, which the fake models hear as
/// speech, and a fake diarizer slow enough to cancel during.
fn slow_diarizing(setup: &Setup) -> (PathBuf, FakeModels) {
    let file = setup.dir.path().join("call.wav");
    wav(&file, 48_000, 1, &[(2.0, 0.0), (2.0, 0.5), (2.0, 0.0)]);
    let models = FakeModels {
        diarize_delay: Duration::from_secs(2),
        ..FakeModels::default()
    };
    (file, models)
}

#[test]
fn an_imported_file_becomes_a_ready_meeting_with_only_remote_speakers() {
    let setup = setup();
    // A 44.1 kHz stereo recording with two loud stretches.
    let file = setup.dir.path().join("Standup notes.wav");
    wav(
        &file,
        44_100,
        2,
        &[(1.0, 0.0), (1.5, 0.5), (1.0, 0.0), (1.5, 0.5), (1.0, 0.0)],
    );
    let (engine, events) = Engine::start(config(&setup, FakeModels::default())).unwrap();
    engine.send(Command::ImportFile(file.clone())).unwrap();
    let seen = until(&events, import_ended);
    assert!(
        matches!(seen.last(), Some(Event::MeetingReady { .. })),
        "{seen:#?}"
    );
    assert!(matches!(
        seen.first(),
        Some(Event::Importing { file: f, progress }) if *f == file && *progress == 0.0
    ));
    let meeting = imported(&seen);

    let store = engine.store();
    let found = store.meeting(meeting).unwrap().unwrap();
    assert_eq!(found.title.as_deref(), Some("Standup notes"));
    // The meeting ends when the file was last written, and lasts as long.
    let modified = std::fs::metadata(&file).unwrap().modified().unwrap();
    let MeetingState::Ready { ended_at } = found.state else {
        panic!("{:?}", found.state)
    };
    let ms = |t: SystemTime| {
        t.duration_since(SystemTime::UNIX_EPOCH)
            .unwrap()
            .as_millis()
    };
    assert_eq!(ms(ended_at), ms(modified));
    let length = ended_at.duration_since(found.started_at).unwrap();
    assert!((length.as_secs_f64() - 6.0).abs() < 0.05, "{length:?}");

    // One mono track, kept as the system track.
    let tracks = store.tracks(meeting).unwrap();
    assert_eq!(tracks.len(), 1);
    assert_eq!(tracks[0].source, Source::System);
    assert_eq!(tracks[0].channels.get(), 1);
    let audio = opus_file::duration(&tracks[0].audio_path).unwrap();
    assert!((audio.as_secs_f64() - 6.0).abs() < 0.05, "{audio:?}");
    assert!(scratch_tracks(&setup.data).is_empty());

    // No "Me": every line belongs to a diarized speaker.
    let transcript = store.transcript(meeting).unwrap();
    assert_eq!(transcript.len(), 2, "{transcript:#?}");
    assert!(
        transcript
            .iter()
            .all(|s| matches!(s.voice, Voice::Remote(Some(_))))
    );
    let second = transcript[1].span.start.as_secs_f64();
    assert!((second - 3.5).abs() < 0.1, "{second}");
    assert_eq!(store.speakers(meeting).unwrap().len(), 1);
    engine.shutdown().unwrap();
}

#[test]
fn speech_in_any_channel_of_a_multichannel_file_is_kept() {
    let setup = setup();
    // Four channels at 48 kHz; only the fourth carries "speech".
    let file = setup.dir.path().join("surround.wav");
    let spec = hound::WavSpec {
        channels: 4,
        sample_rate: 48_000,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let mut writer = hound::WavWriter::create(&file, spec).unwrap();
    for frame in 0..48_000 * 5 {
        let level = if (48_000..48_000 * 3).contains(&frame) {
            0.9
        } else {
            0.0
        };
        for channel in 0..4 {
            writer
                .write_sample(if channel == 3 { level } else { 0.0 })
                .unwrap();
        }
    }
    writer.finalize().unwrap();

    let (engine, events) = Engine::start(config(&setup, FakeModels::default())).unwrap();
    engine.send(Command::ImportFile(file)).unwrap();
    let seen = until(&events, import_ended);
    let meeting = imported(&seen);
    assert_eq!(engine.store().tracks(meeting).unwrap()[0].channels.get(), 1);
    assert_eq!(engine.store().transcript(meeting).unwrap().len(), 1);
    engine.shutdown().unwrap();
}

#[test]
fn an_import_cancelled_while_transcribing_leaves_nothing() {
    let setup = setup();
    let file = setup.dir.path().join("long.wav");
    let parts: Vec<(f64, f32)> = (0..10).flat_map(|_| [(0.7, 0.0), (0.5, 0.5)]).collect();
    wav(&file, 48_000, 1, &parts);
    let models = FakeModels {
        transcribe_delay: Duration::from_millis(300),
        ..FakeModels::default()
    };
    let (engine, events) = Engine::start(config(&setup, models)).unwrap();
    engine.send(Command::ImportFile(file.clone())).unwrap();
    until(&events, |e| matches!(e, Event::Importing { .. }));
    // One import at a time.
    engine.send(Command::ImportFile(file)).unwrap();
    assert!(matches!(
        until(&events, |e| matches!(e, Event::Error(_))).pop(),
        Some(Event::Error(EngineError::NotAllowed(_)))
    ));
    engine.send(Command::CancelImport).unwrap();
    let seen = until(&events, import_ended);
    assert!(
        matches!(seen.last(), Some(Event::ImportCancelled)),
        "{seen:#?}"
    );
    assert!(!seen.iter().any(|e| matches!(e, Event::Imported { .. })));
    assert!(engine.store().meetings().unwrap().is_empty());
    assert!(scratch_tracks(&setup.data).is_empty());
    // Cancelling with nothing running is harmless.
    engine.send(Command::CancelImport).unwrap();
    engine.shutdown().unwrap();
}

#[test]
fn an_import_cancelled_while_diarizing_deletes_its_meeting() {
    let setup = setup();
    let (file, models) = slow_diarizing(&setup);
    let (engine, events) = Engine::start(config(&setup, models)).unwrap();
    engine.send(Command::ImportFile(file)).unwrap();
    let meeting = imported(&until(&events, |e| matches!(e, Event::Imported { .. })));
    until(&events, |e| matches!(e, Event::Processing { .. }));
    engine.send(Command::CancelImport).unwrap();
    let seen = until(&events, import_ended);
    let ending: Vec<_> = seen.iter().rev().take(2).rev().cloned().collect();
    assert_eq!(
        ending,
        [Event::MeetingDeleted { meeting }, Event::ImportCancelled]
    );
    assert!(engine.store().meetings().unwrap().is_empty());
    assert!(!setup.data.meeting_audio(meeting).exists());
    engine.shutdown().unwrap();
}

#[test]
fn quitting_while_an_import_diarizes_processes_it_on_the_next_start() {
    let setup = setup();
    let (file, models) = slow_diarizing(&setup);
    let config = config(&setup, models);
    let (engine, events) = Engine::start(config.clone()).unwrap();
    engine.send(Command::ImportFile(file)).unwrap();
    let meeting = imported(&until(&events, |e| matches!(e, Event::Imported { .. })));
    until(&events, |e| matches!(e, Event::Processing { .. }));
    engine.shutdown().unwrap();
    let found = Store::open(&setup.data)
        .unwrap()
        .meeting(meeting)
        .unwrap()
        .unwrap();
    assert!(matches!(found.state, MeetingState::Processing { .. }));

    let (engine, events) = Engine::start(config).unwrap();
    until(&events, ready(meeting));
    engine.shutdown().unwrap();
}

#[test]
fn a_cancel_still_wins_when_the_app_quits_right_after() {
    let setup = setup();
    let (file, models) = slow_diarizing(&setup);
    let (engine, events) = Engine::start(config(&setup, models)).unwrap();
    engine.send(Command::ImportFile(file)).unwrap();
    until(&events, |e| matches!(e, Event::Imported { .. }));
    until(&events, |e| matches!(e, Event::Processing { .. }));
    engine.send(Command::CancelImport).unwrap();
    engine.shutdown().unwrap();
    assert!(
        Store::open(&setup.data)
            .unwrap()
            .meetings()
            .unwrap()
            .is_empty()
    );
}

#[test]
fn a_file_that_is_not_audio_fails_and_leaves_nothing() {
    let setup = setup();
    let file = setup.dir.path().join("notes.txt");
    std::fs::write(&file, "not audio at all").unwrap();
    let (engine, events) = Engine::start(config(&setup, FakeModels::default())).unwrap();
    for file in [file, setup.dir.path().join("missing.wav")] {
        engine.send(Command::ImportFile(file)).unwrap();
        let seen = until(&events, import_ended);
        assert!(
            matches!(seen.last(), Some(Event::ImportFailed { .. })),
            "{seen:#?}"
        );
    }
    assert!(engine.store().meetings().unwrap().is_empty());
    assert!(scratch_tracks(&setup.data).is_empty());
    engine.shutdown().unwrap();
}

#[test]
fn only_stale_import_tracks_are_removed_at_start() {
    let setup = setup();
    let audio = setup.data.audio();
    std::fs::create_dir_all(&audio).unwrap();
    // One left by a crash an hour ago, one another process is writing now.
    let stale = audio.join("import-1-1.opus.part");
    let live = audio.join("import-2-2.opus.part");
    std::fs::write(&stale, b"half an import").unwrap();
    std::fs::write(&live, b"an import in progress").unwrap();
    std::fs::File::options()
        .write(true)
        .open(&stale)
        .unwrap()
        .set_modified(SystemTime::now() - Duration::from_secs(3_600))
        .unwrap();
    let (engine, _events) = Engine::start(config(&setup, FakeModels::default())).unwrap();
    assert!(!stale.exists());
    assert!(live.exists());
    engine.shutdown().unwrap();
}

/// Writes notes with the general template.
fn write_notes(meeting: MeetingId, provider: Provider) -> Command {
    Command::WriteNotes {
        meeting,
        template: TemplateId::default(),
        provider,
    }
}

/// A stand-in for Ollama on this machine. Each chat request's body is kept
/// for the test to read, and answered with what `answer` makes of it.
struct FakeOllama {
    url: String,
    requests: Arc<Mutex<Vec<String>>>,
}

impl FakeOllama {
    /// Answers with one point citing the first transcript line, in the first
    /// section the request's schema asks for.
    fn start() -> Self {
        Self::answering(|body| {
            let line = body
                .split('[')
                .find_map(|part| part.split(']').next()?.parse::<u64>().ok())
                .unwrap_or(0);
            let request: serde_json::Value = serde_json::from_str(body).unwrap();
            let key = request["format"]["required"][0].as_str().unwrap();
            format!(r#"{{"{key}":[{{"text":"They counted.","sources":[{line}]}}]}}"#)
        })
    }

    fn answering(answer: fn(&str) -> String) -> Self {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let requests = Arc::new(Mutex::new(Vec::new()));
        let seen = requests.clone();
        thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { return };
                let body = read_request(&mut stream);
                let content = answer(&body);
                seen.lock().unwrap().push(body);
                let reply = serde_json::json!({ "message": { "content": content } }).to_string();

                let _ = std::io::Write::write_all(
                    &mut stream,
                    format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{reply}",
                        reply.len()
                    )
                    .as_bytes(),
                );
            }
        });
        Self { url, requests }
    }

    fn provider(&self) -> Provider {
        Provider::Ollama {
            url: self.url.clone(),
            model: "fake-model".into(),
        }
    }
}

/// Reads one HTTP request and returns its body.
fn read_request(stream: &mut std::net::TcpStream) -> String {
    use std::io::{BufRead, BufReader, Read};
    let mut reader = BufReader::new(stream);
    let mut length = 0;
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line).unwrap_or(0) == 0 || line == "\r\n" {
            break;
        }
        if let Some((name, value)) = line.split_once(':')
            && name.eq_ignore_ascii_case("content-length")
        {
            length = value.trim().parse().unwrap_or(0);
        }
    }
    let mut body = vec![0; length];
    let _ = reader.read_exact(&mut body);
    String::from_utf8_lossy(&body).into_owned()
}

#[test]
fn automatic_notes_from_a_local_provider_are_written_once_the_meeting_is_ready() {
    let setup = setup();
    let ollama = FakeOllama::start();
    let config = config(&setup, FakeModels::default()).with_notes(NotesSetup {
        provider: Some(ollama.provider()),
        automatic: true,
        template: TemplateId::BuiltIn(BuiltIn::OneOnOne),
    });
    let (engine, events) = Engine::start(config).unwrap();
    let (meeting, _) = record(&engine, &events);
    assert_eq!(
        until(&events, |e| matches!(e, Event::NotesReady { .. })),
        [
            Event::WritingNotes { meeting },
            Event::NotesReady { meeting }
        ]
    );
    let notes = engine.store().notes(meeting).unwrap().unwrap();
    assert_eq!(
        notes.author,
        Author {
            provider: ProviderKind::Ollama,
            model: Some("fake-model".into())
        }
    );
    let one_on_one = TemplateId::BuiltIn(BuiltIn::OneOnOne);
    assert_eq!(notes.template, Some(one_on_one));
    let first_line = engine.store().transcript(meeting).unwrap()[0].id;
    assert_eq!(notes.items.len(), 1);
    assert_eq!(
        notes.items[0].section,
        Section::new("What we discussed", false)
    );
    assert_eq!(notes.items[0].text, "They counted.");
    assert_eq!(notes.items[0].sources, [first_line]);

    // The model got the transcript, numbered by segment, and a context
    // window.
    let requests = ollama.requests.lock().unwrap().clone();
    assert_eq!(requests.len(), 1);
    let request: serde_json::Value = serde_json::from_str(&requests[0]).unwrap();
    assert_eq!(request["model"], "fake-model");
    assert!(request["options"]["num_ctx"].as_u64().unwrap() >= 8192);
    let transcript = request["messages"][1]["content"].as_str().unwrap();
    assert!(
        transcript.contains(&format!("[{first_line}] 0:01 Me: one two three four")),
        "{transcript}"
    );

    assert!(
        transcript.starts_with("Write notes for this one-on-one conversation."),
        "{transcript}"
    );

    // An edit marks the notes edited; asking again replaces them.
    engine
        .send(Command::EditNote {
            note: notes.items[0].id,
            text: "They counted to four.".into(),
        })
        .unwrap();
    assert_eq!(
        until(&events, |_| true),
        [Event::MeetingChanged { meeting }]
    );
    let edited = engine.store().notes(meeting).unwrap().unwrap();
    assert!(edited.edited);
    assert_eq!(edited.items[0].text, "They counted to four.");
    // Another template can be picked. Its prompt is read each time, so an
    // edit applies at once.
    std::fs::write(
        engine.data_dir().notes_prompt(),
        "Only actions, please.
{{TRANSCRIPT}}",
    )
    .unwrap();
    engine
        .send(write_notes(meeting, ollama.provider()))
        .unwrap();
    until(&events, |e| matches!(e, Event::NotesReady { .. }));
    let rewritten = engine.store().notes(meeting).unwrap().unwrap();
    assert!(!rewritten.edited);
    assert_eq!(rewritten.template, Some(TemplateId::default()));
    assert_eq!(rewritten.items[0].text, "They counted.");
    let requests = ollama.requests.lock().unwrap().clone();
    let request: serde_json::Value = serde_json::from_str(&requests[1]).unwrap();
    let prompt = request["messages"][1]["content"].as_str().unwrap();
    assert!(
        prompt.starts_with(&format!(
            "Only actions, please.
[{first_line}] 0:01 Me: one two three four
"
        )),
        "{prompt}"
    );

    // A template deleted meanwhile says so, and the notes are kept.
    engine
        .send(Command::WriteNotes {
            meeting,
            template: TemplateId::Own(1),
            provider: ollama.provider(),
        })
        .unwrap();
    let seen = until(&events, |e| matches!(e, Event::NotesFailed { .. }));
    assert!(
        matches!(seen.last(), Some(Event::NotesFailed { error, .. }) if error.contains("deleted")),
        "{seen:?}"
    );
    assert_eq!(engine.store().notes(meeting).unwrap().unwrap(), rewritten);
    engine.shutdown().unwrap();
}

#[test]
fn finding_speakers_again_keeps_the_notes() {
    let setup = setup();
    let ollama = FakeOllama::start();
    let config = config(&setup, FakeModels::default()).with_notes(NotesSetup {
        provider: Some(ollama.provider()),
        automatic: true,
        template: TemplateId::default(),
    });
    let (engine, events) = Engine::start(config).unwrap();
    let (meeting, _) = record(&engine, &events);
    until(&events, |e| matches!(e, Event::NotesReady { .. }));
    let written = engine.store().notes(meeting).unwrap().unwrap();

    // The meeting stays ready, so no automatic notes are written. The
    // notes thread works in order, so they would start before this failing
    // request's.
    redo(&engine, &events, meeting, Redo::Speakers, None);
    engine
        .send(Command::WriteNotes {
            meeting,
            template: TemplateId::Own(1),
            provider: ollama.provider(),
        })
        .unwrap();
    let seen = until(&events, |e| matches!(e, Event::NotesFailed { .. }));
    let writing = seen
        .iter()
        .filter(|e| matches!(e, Event::WritingNotes { .. }))
        .count();
    assert_eq!(writing, 1, "{seen:?}");
    assert_eq!(engine.store().notes(meeting).unwrap().unwrap(), written);
    engine.shutdown().unwrap();
}

#[test]
fn notes_wait_to_be_asked_for_unless_automatic_and_local() {
    let ollama = FakeOllama::start();
    // Automatic notes never send the transcript off the device.
    notes_wait_to_be_asked_for(
        &ollama,
        NotesSetup {
            provider: Some(Provider::Claude { model: None }),
            automatic: true,
            ..NotesSetup::default()
        },
    );
    // And a local provider waits too unless the user turned them on.
    notes_wait_to_be_asked_for(
        &ollama,
        NotesSetup {
            provider: Some(ollama.provider()),
            automatic: false,
            ..NotesSetup::default()
        },
    );
}

fn notes_wait_to_be_asked_for(ollama: &FakeOllama, notes: NotesSetup) {
    let setup = setup();
    let before = ollama.requests.lock().unwrap().len();
    let config = config(&setup, FakeModels::default()).with_notes(notes);
    let (engine, events) = Engine::start(config).unwrap();
    let (meeting, _) = record(&engine, &events);

    // The notes thread handles requests in order, so if the ready meeting
    // had started notes, `WritingNotes` would come before this one's.
    engine
        .send(Command::UseNotes(NotesSetup {
            provider: Some(ollama.provider()),
            automatic: false,
            ..NotesSetup::default()
        }))
        .unwrap();
    engine
        .send(write_notes(meeting, ollama.provider()))
        .unwrap();
    assert_eq!(
        until(&events, |e| matches!(e, Event::NotesReady { .. })),
        [
            Event::WritingNotes { meeting },
            Event::NotesReady { meeting }
        ]
    );
    assert_eq!(ollama.requests.lock().unwrap().len(), before + 1);
    engine.shutdown().unwrap();
}

/// Waits for the end of a dictation, ignoring its levels. Returns its other
/// events.
fn dictation(events: &Receiver<Event>) -> Vec<DictationEvent> {
    until(events, |e| {
        matches!(
            e,
            Event::Dictation(
                DictationEvent::Done(_) | DictationEvent::Cancelled | DictationEvent::Failed(_)
            )
        )
    })
    .into_iter()
    .filter_map(|e| match e {
        Event::Dictation(DictationEvent::Level(_)) => None,
        Event::Dictation(d) => Some(d),
        other => panic!("not dictation: {other:?}"),
    })
    .collect()
}

/// Dictates whatever the mic plays and returns the events.
fn dictate(engine: &Engine, events: &Receiver<Event>, recipe: Recipe) -> Vec<DictationEvent> {
    engine.send(Command::StartDictation).unwrap();
    engine.send(Command::UseRecipe(recipe)).unwrap();
    dictation(events)
}

/// The text a dictation ended with, and why it was not written, if so.
fn done(seen: &[DictationEvent]) -> Dictated {
    match seen.last() {
        Some(DictationEvent::Done(dictated)) => dictated.clone(),
        other => panic!("the dictation did not finish: {other:?}"),
    }
}

fn exact() -> Recipe {
    Recipe::exact(SpeechModel::default())
}

fn written(task: Task, writer: Writer) -> Recipe {
    Recipe {
        writing: Some(Writing { task, writer }),
        ..exact()
    }
}

fn tidied(style: Style) -> Recipe {
    written(Task::Tidy(style), Writer::Device(CleanupModel::S1Mini))
}

fn casual() -> Style {
    Style {
        styling: Styling::Casual,
        ..Style::default()
    }
}

/// A config whose mic plays `parts` in real time.
fn live(setup: &Setup, models: FakeModels, parts: &[(f64, f32)]) -> Config {
    wav(&setup.mic, 16_000, 1, parts);
    config(setup, models).with_capture(ReplaySource {
        mic: setup.mic.clone(),
        system: setup.system.clone(),
        pace: Pace::RealTime,
    })
}

#[test]
fn a_dictation_is_text_from_the_mic_and_not_a_meeting() {
    let setup = setup();
    let models = FakeModels::default();
    let transcribers = models.transcribers.clone();
    let (engine, events) = Engine::start(config(&setup, models)).unwrap();

    // The replayed mic ends on its own, as if the key were let go.
    let heard = Dictated {
        text: SOFT_WORDS.join(" "),
        heard: SOFT_WORDS.join(" "),
        unwritten: None,
    };
    assert_eq!(
        dictate(&engine, &events, exact()),
        [
            DictationEvent::Listening { loading: true },
            DictationEvent::Listening { loading: false },
            DictationEvent::Transcribing,
            DictationEvent::Done(heard.clone()),
        ]
    );
    // The model stays loaded for the next one.
    let second = dictate(&engine, &events, exact());
    assert_eq!(second[0], DictationEvent::Listening { loading: false });
    assert_eq!(done(&second), heard);
    assert_eq!(transcribers.load(Ordering::Relaxed), 1);

    assert_eq!(engine.store().meetings().unwrap(), []);
    engine.shutdown().unwrap();
    // No audio was saved.
    let saved = std::fs::read_dir(setup.data.audio()).map_or(0, Iterator::count);
    assert_eq!(saved, 0);
}

#[test]
fn a_dictation_uses_the_word_list_snippets_too() {
    use monday_core::word_list::{NewRule, RuleKind};
    let setup = setup();
    let (engine, events) = Engine::start(config(&setup, FakeModels::default())).unwrap();
    let rule = |kind, heard: &str, write: &str| NewRule {
        kind,
        heard: vec![heard.into()],
        write: write.into(),
    };
    let store = engine.store();
    store
        .add_word_rule(&rule(RuleKind::Fix, "two three", "2-3"))
        .unwrap();
    store
        .add_word_rule(&rule(RuleKind::Snippet, "four", "Thanks,\nAlex"))
        .unwrap();

    let seen = done(&dictate(&engine, &events, exact()));
    assert_eq!(seen.text, "one 2-3 Thanks,\nAlex");
    // To write it again, the words are needed as they were said.
    assert_eq!(seen.heard, SOFT_WORDS.join(" "));
    engine.shutdown().unwrap();
}

#[test]
fn cleanup_tidies_a_dictation_in_the_chosen_style() {
    let setup = setup();
    let models = FakeModels::default();
    let cleanups = models.cleanups.clone();
    let (engine, events) = Engine::start(config(&setup, models)).unwrap();

    let seen = dictate(&engine, &events, tidied(casual()));
    assert_eq!(
        seen[seen.len() - 2..],
        [
            DictationEvent::Writing,
            DictationEvent::Done(Dictated {
                text: format!("{}.", SOFT_WORDS.join(" ")),
                heard: SOFT_WORDS.join(" "),
                unwritten: None,
            }),
        ]
    );
    assert_eq!(
        *cleanups.lock().unwrap(),
        [(Task::Tidy(casual()), SOFT_WORDS.join(" "))]
    );

    // The next dictation is made its own way, here as heard.
    let next = done(&dictate(&engine, &events, exact()));
    assert_eq!(next.text, SOFT_WORDS.join(" "));
    engine.shutdown().unwrap();
    assert_eq!(cleanups.lock().unwrap().len(), 1);
}

#[test]
fn a_dictation_is_kept_as_heard_when_it_cannot_be_written() {
    let setup = setup();
    let follow = Task::Follow("Write it as a pirate.".into());
    for (models, recipe, why) in [
        (
            FakeModels {
                cleanup_goes: Goes::Wrong,
                ..FakeModels::default()
            },
            tidied(Style::default()),
            "exploded",
        ),
        (
            FakeModels {
                cleanup_missing: true,
                ..FakeModels::default()
            },
            tidied(Style::default()),
            "not downloaded",
        ),
        (
            FakeModels::default(),
            written(follow, Writer::Device(CleanupModel::S1Mini)),
            "only tidy",
        ),
    ] {
        let (engine, events) = Engine::start(config(&setup, models)).unwrap();
        let seen = done(&dictate(&engine, &events, recipe));
        assert_eq!(seen.text, SOFT_WORDS.join(" "));
        let said = seen.unwritten.unwrap();
        assert!(said.contains(why), "{said}");
        engine.shutdown().unwrap();
    }
}

#[test]
fn cleanup_runs_before_the_word_list_so_snippets_are_never_rewritten() {
    use monday_core::word_list::{NewRule, RuleKind};
    let setup = setup();
    let models = FakeModels::default();
    let cleanups = models.cleanups.clone();
    let (engine, events) = Engine::start(config(&setup, models)).unwrap();
    engine
        .store()
        .add_word_rule(&NewRule {
            kind: RuleKind::Snippet,
            heard: vec!["four".into()],
            write: "Thanks,\nAlex".into(),
        })
        .unwrap();

    let seen = done(&dictate(&engine, &events, tidied(Style::default())));
    assert_eq!(seen.text, "one two three Thanks,\nAlex.");
    // The model saw the words as heard, not the snippet.
    assert_eq!(
        *cleanups.lock().unwrap(),
        [(Task::Tidy(Style::default()), SOFT_WORDS.join(" "))]
    );
    engine.shutdown().unwrap();
}

#[test]
fn a_cleanup_model_is_not_deleted_while_a_dictation_needs_it() {
    let setup = setup();
    let config = live(&setup, FakeModels::default(), &[(30.0, 0.3)]);
    let (engine, events) = Engine::start(config).unwrap();
    let s1 = Pack::Cleanup(CleanupModel::S1Mini);
    engine.send(Command::StartDictation).unwrap();
    engine
        .send(Command::UseRecipe(tidied(Style::default())))
        .unwrap();
    engine.send(Command::DeleteModels(s1)).unwrap();
    let refused = until(&events, |e| !matches!(e, Event::Dictation(_)));
    assert!(
        matches!(
            refused.last(),
            Some(Event::Error(EngineError::NotAllowed(_)))
        ),
        "{refused:?}"
    );

    // One it does not need can go, and so can this one afterwards.
    let qwen = Pack::Cleanup(CleanupModel::Qwen2b);
    let deleted = |pack| {
        engine.send(Command::DeleteModels(pack)).unwrap();
        until(&events, |e| *e == Event::ModelsDeleted(pack));
    };
    deleted(qwen);
    engine.send(Command::CancelDictation).unwrap();
    deleted(s1);
    engine.shutdown().unwrap();
}

#[test]
fn a_new_cleanup_model_is_loaded_for_the_next_dictation() {
    let setup = setup();
    let models = FakeModels::default();
    let (cleaners, cleanups) = (models.cleaners.clone(), models.cleanups.clone());
    let (engine, events) = Engine::start(config(&setup, models)).unwrap();
    let with = |model, style| written(Task::Tidy(style), Writer::Device(model));
    dictate(
        &engine,
        &events,
        with(CleanupModel::S1Mini, Style::default()),
    );
    // A new style keeps the model loaded; a new model replaces it.
    for model in [CleanupModel::S1Mini, CleanupModel::Qwen2b] {
        dictate(&engine, &events, with(model, casual()));
    }
    engine.shutdown().unwrap();
    assert_eq!(
        *cleaners.lock().unwrap(),
        [CleanupModel::S1Mini, CleanupModel::Qwen2b]
    );
    let tasks: Vec<Task> = cleanups
        .lock()
        .unwrap()
        .iter()
        .map(|(task, _)| task.clone())
        .collect();
    assert_eq!(
        tasks,
        [Style::default(), casual(), casual()].map(Task::Tidy)
    );
}

/// Another speech model than the default.
const OTHER_SPEECH: SpeechModel = SpeechModel::Orukeet;

/// Waits until `count` chunks have been transcribed.
fn transcribed(count: &AtomicUsize, target: usize) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while count.load(Ordering::SeqCst) < target {
        assert!(Instant::now() < deadline, "nothing was transcribed");
        thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn what_was_said_before_the_recipe_is_kept() {
    let setup = setup();
    let models = FakeModels::default();
    let loaded = models.speech_models.clone();
    let config = live(&setup, models, &[(1.5, 0.3), (30.0, 0.0)]);
    let (engine, events) = Engine::start(config).unwrap();
    engine.send(Command::StartDictation).unwrap();
    thread::sleep(Duration::from_millis(2_500));
    // It does not load a model before it knows which.
    assert!(loaded.lock().unwrap().is_empty());
    let other = Recipe::exact(OTHER_SPEECH);
    engine.send(Command::UseRecipe(other)).unwrap();
    engine.send(Command::StopDictation).unwrap();
    assert_eq!(done(&dictation(&events)).text, SOFT_WORDS.join(" "));
    assert_eq!(*loaded.lock().unwrap(), [OTHER_SPEECH]);

    // Stopped before any recipe came, it is kept as heard.
    engine.send(Command::StartDictation).unwrap();
    thread::sleep(Duration::from_millis(500));
    engine.send(Command::StopDictation).unwrap();
    assert_eq!(done(&dictation(&events)).text, SOFT_WORDS.join(" "));
    engine.shutdown().unwrap();
}

#[test]
fn another_speech_model_hears_the_whole_dictation_again() {
    let setup = setup();
    let models = FakeModels {
        shouting: Some(OTHER_SPEECH),
        ..FakeModels::default()
    };
    let (loaded, count) = (models.speech_models.clone(), models.transcribed.clone());
    let config = live(
        &setup,
        models,
        &[(1.0, 0.3), (2.0, 0.0), (1.0, 0.3), (30.0, 0.0)],
    );
    let (engine, events) = Engine::start(config).unwrap();
    engine.send(Command::StartDictation).unwrap();
    engine.send(Command::UseRecipe(exact())).unwrap();
    transcribed(&count, 1);
    engine
        .send(Command::UseRecipe(Recipe::exact(OTHER_SPEECH)))
        .unwrap();
    // The first chunk again, then the second.
    transcribed(&count, 3);
    engine.send(Command::StopDictation).unwrap();
    let said = SOFT_WORDS.join(" ").to_uppercase();
    assert_eq!(done(&dictation(&events)).text, format!("{said} {said}"));
    assert_eq!(
        *loaded.lock().unwrap(),
        [SpeechModel::default(), OTHER_SPEECH]
    );
    assert_eq!(count.load(Ordering::SeqCst), 3);
    engine.shutdown().unwrap();
}

/// A microphone that, like a real one, drops what nobody takes in time. It
/// plays `parts` much faster than they last, then stays open and silent.
struct Hurried {
    parts: Vec<(f64, f32)>,
    played: Arc<AtomicBool>,
}

struct HurriedCapture(Arc<Mutex<Option<Sinks>>>);

impl Capture for HurriedCapture {
    fn format(&self, _: Source) -> Format {
        ROOM_FORMAT
    }
}

impl Drop for HurriedCapture {
    fn drop(&mut self) {
        self.0.lock().unwrap().take();
    }
}

impl CaptureSource for Hurried {
    fn start(&self, _: Instant, _: Duration, sinks: Sinks) -> Result<Box<dyn Capture>, BoxError> {
        let sinks = Arc::new(Mutex::new(Some(sinks)));
        let (open, played) = (sinks.clone(), self.played.clone());
        let blocks: Vec<f32> = self
            .parts
            .iter()
            .flat_map(|&(seconds, level)| vec![level; (seconds * 100.0) as usize])
            .collect();
        thread::spawn(move || {
            for (n, level) in blocks.into_iter().enumerate() {
                if n % 50 == 0 {
                    thread::sleep(Duration::from_millis(5));
                }
                let buffer = Buffer {
                    source: Source::Mic,
                    at: ROOM_BLOCK * n as u32,
                    sample_rate_hz: ROOM_FORMAT.sample_rate_hz,
                    channels: ROOM_FORMAT.channels,
                    samples: vec![level; 480],
                };
                let Some(sinks) = &*open.lock().unwrap() else {
                    return;
                };
                let _ = sinks.mic.try_send(Feed::Audio(buffer));
            }
            played.store(true, Ordering::SeqCst);
        });
        Ok(Box::new(HurriedCapture(sinks)))
    }
}

#[test]
fn nothing_said_is_lost_while_a_slow_model_transcribes() {
    let setup = setup();
    let models = FakeModels {
        transcribe_delay: Duration::from_secs(4),
        ..FakeModels::default()
    };
    let count = models.transcribed.clone();
    let played = Arc::new(AtomicBool::new(false));
    // More than a minute goes by while the first words are transcribed.
    let config = config(&setup, models).with_capture(Hurried {
        parts: vec![(1.0, 0.3), (80.0, 0.0), (1.0, 0.5), (1.0, 0.0)],
        played: played.clone(),
    });
    let (engine, events) = Engine::start(config).unwrap();
    engine.send(Command::StartDictation).unwrap();
    engine.send(Command::UseRecipe(exact())).unwrap();
    transcribed(&count, 1);
    let deadline = Instant::now() + Duration::from_secs(20);
    while !played.load(Ordering::SeqCst) {
        assert!(Instant::now() < deadline, "the microphone is stuck");
        thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(count.load(Ordering::SeqCst), 1, "still on the first words");
    engine.send(Command::StopDictation).unwrap();
    assert_eq!(
        done(&dictation(&events)).text,
        format!("{} {}", SOFT_WORDS.join(" "), LOUD_WORDS.join(" "))
    );
    engine.shutdown().unwrap();
}

#[test]
fn a_speech_model_that_does_not_work_leaves_it_to_the_one_for_recordings() {
    let setup = setup();
    let broken = [
        FakeModels {
            unloadable: Some(OTHER_SPEECH),
            ..FakeModels::default()
        },
        FakeModels {
            failing: Some(OTHER_SPEECH),
            ..FakeModels::default()
        },
    ];
    for models in broken {
        let loaded = models.speech_models.clone();
        let (engine, events) = Engine::start(config(&setup, models)).unwrap();
        let seen = dictate(&engine, &events, Recipe::exact(OTHER_SPEECH));
        assert_eq!(done(&seen).text, SOFT_WORDS.join(" "));
        assert_eq!(
            *loaded.lock().unwrap(),
            [OTHER_SPEECH, SpeechModel::default()]
        );
        engine.shutdown().unwrap();
    }

    // With no other model to turn to, it fails.
    let models = FakeModels {
        unloadable: Some(SpeechModel::default()),
        ..FakeModels::default()
    };
    let (engine, events) = Engine::start(config(&setup, models)).unwrap();
    let seen = dictate(&engine, &events, exact());
    assert!(
        matches!(
            seen.last(),
            Some(DictationEvent::Failed(DictationError::Transcription(_)))
        ),
        "{seen:?}"
    );
    engine.shutdown().unwrap();
}

#[test]
fn audio_that_ends_before_the_recipe_waits_for_it() {
    let setup = setup();
    let models = FakeModels::default();
    let loaded = models.speech_models.clone();
    let (engine, events) = Engine::start(config(&setup, models)).unwrap();
    engine.send(Command::StartDictation).unwrap();
    thread::sleep(Duration::from_millis(700));
    // The app only sends a recipe while it is told of listening.
    let early: Vec<Event> = events.try_iter().collect();
    assert!(
        !early.contains(&Event::Dictation(DictationEvent::Transcribing)),
        "{early:?}"
    );
    engine
        .send(Command::UseRecipe(Recipe::exact(OTHER_SPEECH)))
        .unwrap();
    assert_eq!(done(&dictation(&events)).text, SOFT_WORDS.join(" "));
    assert_eq!(*loaded.lock().unwrap(), [OTHER_SPEECH]);
    engine.shutdown().unwrap();
}

#[test]
fn speaking_is_heard_while_a_model_loads_to_write_an_earlier_dictation_again() {
    let setup = setup();
    let models = FakeModels {
        cleanup_load: Duration::from_secs(2),
        ..FakeModels::default()
    };
    let cleaners = models.cleaners.clone();
    let room = LiveRoom {
        mic: vec![(0.4, 1.2, 0.3)],
        ..room()
    };
    let config = config(&setup, models).with_capture(room.clone());
    let (engine, events) = Engine::start(config).unwrap();
    engine
        .send(Command::WriteAgain {
            heard: "one".into(),
            writing: tidied(casual()).writing,
        })
        .unwrap();
    while cleaners.lock().unwrap().is_empty() {
        thread::sleep(Duration::from_millis(5));
    }
    let epoch = *room.epoch.get_or_init(Instant::now);
    engine.send(Command::StartDictation).unwrap();
    engine.send(Command::UseRecipe(exact())).unwrap();
    sleep_until(epoch, 1.6);
    engine.send(Command::StopDictation).unwrap();
    assert_eq!(
        until(&events, |_| true),
        [Event::WriteAgain(WriteAgainEvent::Cancelled)]
    );
    assert_eq!(done(&dictation(&events)).text, SOFT_WORDS.join(" "));
    engine.shutdown().unwrap();
}

#[test]
fn another_way_of_writing_transcribes_nothing_twice() {
    let setup = setup();
    let models = FakeModels::default();
    let (cleanups, count) = (models.cleanups.clone(), models.transcribed.clone());
    let config = live(&setup, models, &[(1.0, 0.3), (30.0, 0.0)]);
    let (engine, events) = Engine::start(config).unwrap();
    engine.send(Command::StartDictation).unwrap();
    engine
        .send(Command::UseRecipe(tidied(Style::default())))
        .unwrap();
    transcribed(&count, 1);
    engine.send(Command::UseRecipe(tidied(casual()))).unwrap();
    engine.send(Command::StopDictation).unwrap();
    done(&dictation(&events));
    // All of it is written the new way, and only that way.
    assert_eq!(
        *cleanups.lock().unwrap(),
        [(Task::Tidy(casual()), SOFT_WORDS.join(" "))]
    );
    assert_eq!(count.load(Ordering::SeqCst), 1);
    engine.shutdown().unwrap();
}

#[test]
fn passing_over_modes_loads_only_the_last_ones_model() {
    let setup = setup();
    let models = FakeModels::default();
    let cleaners = models.cleaners.clone();
    let config = live(&setup, models, &[(30.0, 0.3)]);
    let (engine, events) = Engine::start(config).unwrap();
    engine.send(Command::StartDictation).unwrap();
    engine.send(Command::UseRecipe(exact())).unwrap();
    until(&events, |e| {
        *e == Event::Dictation(DictationEvent::Listening { loading: false })
    });
    for model in [
        CleanupModel::S1Mini,
        CleanupModel::Cleanup1,
        CleanupModel::Qwen4b,
    ] {
        let recipe = written(Task::Tidy(Style::default()), Writer::Device(model));
        engine.send(Command::UseRecipe(recipe)).unwrap();
        thread::sleep(Duration::from_millis(100));
    }
    thread::sleep(Duration::from_millis(1_000));
    assert_eq!(*cleaners.lock().unwrap(), [CleanupModel::Qwen4b]);
    engine.send(Command::StopDictation).unwrap();
    done(&dictation(&events));
    assert_eq!(*cleaners.lock().unwrap(), [CleanupModel::Qwen4b]);
    engine.shutdown().unwrap();
}

#[test]
fn a_dictation_being_written_can_be_cancelled() {
    let setup = setup();
    let models = FakeModels {
        cleanup_goes: Goes::OnForever,
        ..FakeModels::default()
    };
    let (engine, events) = Engine::start(config(&setup, models)).unwrap();
    let silent = Writer::Provider {
        provider: never_answers(),
        thinking: None,
    };
    for writer in [Writer::Device(CleanupModel::S1Mini), silent] {
        engine.send(Command::StartDictation).unwrap();
        let recipe = written(Task::Tidy(Style::default()), writer);
        engine.send(Command::UseRecipe(recipe)).unwrap();
        until(&events, |e| *e == Event::Dictation(DictationEvent::Writing));
        engine.send(Command::CancelDictation).unwrap();
        assert_eq!(dictation(&events), [DictationEvent::Cancelled]);
    }
    engine.shutdown().unwrap();
}

#[test]
fn a_provider_writes_a_dictation() {
    let setup = setup();
    let ollama = FakeOllama::answering(|body| {
        if body.contains("pirate") {
            r#"{"text": "Arr, the count be four."}"#.into()
        } else {
            r#"{"text": "One, two, three, four."}"#.into()
        }
    });
    let by = |ollama: &FakeOllama| Writer::Provider {
        provider: ollama.provider(),
        thinking: None,
    };
    let (engine, events) = Engine::start(config(&setup, FakeModels::default())).unwrap();
    let tidy = written(Task::Tidy(Style::default()), by(&ollama));
    let seen = done(&dictate(&engine, &events, tidy));
    assert_eq!(seen.text, "One, two, three, four.");
    assert_eq!(seen.unwritten, None);

    // Instructions may ask for other words than were said.
    let follow = written(Task::Follow("Write it as a pirate.".into()), by(&ollama));
    let seen = done(&dictate(&engine, &events, follow));
    assert_eq!(seen.text, "Arr, the count be four.");

    // Tidying may not.
    let chatty = FakeOllama::answering(|_| r#"{"text": "Sure! Which numbers?"}"#.into());
    let tidy = written(Task::Tidy(Style::default()), by(&chatty));
    let seen = done(&dictate(&engine, &events, tidy));
    assert_eq!(seen.text, SOFT_WORDS.join(" "));
    assert!(seen.unwritten.is_some());

    // Nor may it leave nothing of them.
    let silent = FakeOllama::answering(|_| r#"{"text": ""}"#.into());
    let tidy = written(Task::Tidy(Style::default()), by(&silent));
    let seen = done(&dictate(&engine, &events, tidy));
    assert_eq!(seen.text, SOFT_WORDS.join(" "));
    assert!(seen.unwritten.is_some());
    engine.shutdown().unwrap();
}

#[test]
fn a_dictation_can_be_written_again() {
    let setup = setup();
    let models = FakeModels::default();
    let cleanups = models.cleanups.clone();
    let (engine, events) = Engine::start(config(&setup, models)).unwrap();
    let heard = done(&dictate(&engine, &events, exact())).heard;
    let again = |recipe: Recipe| Command::WriteAgain {
        heard: heard.clone(),
        writing: recipe.writing,
    };
    engine.send(again(tidied(casual()))).unwrap();
    assert_eq!(
        until(&events, |_| true),
        [Event::WriteAgain(WriteAgainEvent::Done(format!(
            "{heard}."
        )))]
    );
    engine.send(again(exact())).unwrap();
    assert_eq!(
        until(&events, |_| true),
        [Event::WriteAgain(WriteAgainEvent::Done(heard.clone()))]
    );
    assert_eq!(cleanups.lock().unwrap().len(), 1);

    // Speaking does not wait for it.
    let slow = Writer::Provider {
        provider: never_answers(),
        thinking: None,
    };
    engine
        .send(again(written(Task::Tidy(Style::default()), slow)))
        .unwrap();
    engine.send(Command::StartDictation).unwrap();
    engine.send(Command::UseRecipe(exact())).unwrap();
    assert_eq!(
        until(&events, |_| true),
        [Event::WriteAgain(WriteAgainEvent::Cancelled)]
    );
    assert_eq!(done(&dictation(&events)).text, heard);
    engine.shutdown().unwrap();
}

#[test]
fn a_cancelled_dictation_keeps_nothing() {
    let setup = setup();
    wav(&setup.mic, 16_000, 1, &[(30.0, 0.3)]);
    let config = config(&setup, FakeModels::default()).with_capture(ReplaySource {
        mic: setup.mic.clone(),
        system: setup.system.clone(),
        pace: Pace::RealTime,
    });
    let (engine, events) = Engine::start(config).unwrap();
    engine.send(Command::StartDictation).unwrap();
    engine.send(Command::UseRecipe(exact())).unwrap();
    until(&events, |e| {
        matches!(
            e,
            Event::Dictation(DictationEvent::Listening { loading: false })
        )
    });
    engine.send(Command::CancelDictation).unwrap();
    assert_eq!(dictation(&events), [DictationEvent::Cancelled]);

    // A stop says what was heard so far.
    engine.send(Command::StartDictation).unwrap();
    engine.send(Command::UseRecipe(exact())).unwrap();
    thread::sleep(Duration::from_millis(1_500));
    engine.send(Command::StopDictation).unwrap();
    let seen = dictation(&events);
    assert!(
        matches!(seen.last(), Some(DictationEvent::Done(done)) if done.text == SOFT_WORDS.join(" ")),
        "{seen:?}"
    );
    engine.shutdown().unwrap();
}

#[test]
fn dictation_during_recording_reuses_model_and_respects_toggle() {
    let setup = setup();
    // Long real-time mic & system tracks so we can dictate during the recording.
    wav(&setup.mic, 16_000, 1, &[(20.0, 0.3)]);
    wav(&setup.system, 16_000, 1, &[(20.0, 0.0)]);
    let models = FakeModels::default();
    let transcribers = models.transcribers.clone();
    let cfg = config(&setup, models).with_capture(ReplaySource {
        mic: setup.mic.clone(),
        system: setup.system.clone(),
        pace: Pace::RealTime,
    });
    let (engine, events) = Engine::start(cfg).unwrap();

    // Start recording with record_dictation_in_meeting = false (default).
    engine.send(Command::StartRecording).unwrap();
    let seen = until(&events, |e| matches!(e, Event::RecordingStarted { .. }));
    let Some(Event::RecordingStarted { meeting }) = seen.last().cloned() else {
        unreachable!()
    };

    let collect_dictation = || -> (Vec<DictationEvent>, Vec<monday_core::meeting::Segment>) {
        let mut dict = Vec::new();
        let mut segs = Vec::new();
        for event in until(&events, |e| {
            matches!(
                e,
                Event::Dictation(
                    DictationEvent::Done(_) | DictationEvent::Cancelled | DictationEvent::Failed(_)
                )
            )
        }) {
            match event {
                Event::Dictation(DictationEvent::Level(_)) => {}
                Event::Dictation(d) => dict.push(d),
                Event::Segment(s) => segs.push(s),
                other => panic!("unexpected event: {other:?}"),
            }
        }
        (dict, segs)
    };

    // Dictate while recording (toggle OFF): dictation works without loading a
    // second speech model, and the meeting's mic track is muted during dictation.
    engine.send(Command::StartDictation).unwrap();
    engine.send(Command::UseRecipe(exact())).unwrap();
    thread::sleep(Duration::from_millis(900));
    engine.send(Command::StopDictation).unwrap();
    let (seen, off_segments) = collect_dictation();
    assert_eq!(seen[0], DictationEvent::Listening { loading: false });
    assert!(
        matches!(seen.last(), Some(DictationEvent::Done(done)) if !done.text.is_empty()),
        "{seen:?}"
    );
    assert!(
        off_segments.iter().all(|s| !s.dictation),
        "toggle OFF must not produce dictation segments: {off_segments:?}"
    );
    // Only the recording's single speech model was loaded.
    assert_eq!(transcribers.load(Ordering::Relaxed), 1);

    // Flip toggle ON and dictate again: dictation lines are recorded in the
    // meeting and labeled with `dictation == true`.
    engine
        .send(Command::RecordDictationInMeeting(true))
        .unwrap();
    engine.send(Command::StartDictation).unwrap();
    engine.send(Command::UseRecipe(exact())).unwrap();
    thread::sleep(Duration::from_millis(900));
    engine.send(Command::StopDictation).unwrap();
    let (seen, _on_segments) = collect_dictation();
    assert_eq!(seen[0], DictationEvent::Listening { loading: false });
    assert!(
        matches!(seen.last(), Some(DictationEvent::Done(done)) if !done.text.is_empty()),
        "{seen:?}"
    );

    engine.send(Command::StopRecording).unwrap();
    until(&events, ready(meeting));

    let transcript = engine.store().transcript(meeting).unwrap();
    assert!(
        transcript.iter().any(|s| s.dictation),
        "expected at least one dictation-labeled segment: {transcript:?}"
    );

    // Still only 1 transcriber loaded across the recording + both dictations.
    assert_eq!(transcribers.load(Ordering::Relaxed), 1);
    engine.shutdown().unwrap();

    // Without models, dictation still fails with ModelsMissing.
    let models = FakeModels {
        missing: true,
        ..FakeModels::default()
    };
    let (engine, events) = Engine::start(config(&setup, models)).unwrap();
    engine.send(Command::StartDictation).unwrap();
    engine.send(Command::UseRecipe(exact())).unwrap();
    assert_eq!(
        dictation(&events),
        [DictationEvent::Failed(DictationError::ModelsMissing)]
    );
    engine.shutdown().unwrap();
}

#[test]
fn an_unused_speech_model_is_unloaded_when_asked() {
    let setup = setup();
    let models = FakeModels::default();
    let transcribers = models.transcribers.clone();
    let config = config(&setup, models).with_keep_speech_model(Some(Duration::from_millis(50)));
    let (engine, events) = Engine::start(config).unwrap();
    engine.send(Command::StartDictation).unwrap();
    engine.send(Command::UseRecipe(exact())).unwrap();
    dictation(&events);
    thread::sleep(Duration::from_millis(300));
    engine.send(Command::StartDictation).unwrap();
    engine.send(Command::UseRecipe(exact())).unwrap();
    assert_eq!(
        dictation(&events)[0],
        DictationEvent::Listening { loading: true }
    );

    // Kept loaded again from here.
    engine.send(Command::KeepSpeechModel(None)).unwrap();
    thread::sleep(Duration::from_millis(300));
    engine.send(Command::StartDictation).unwrap();
    engine.send(Command::UseRecipe(exact())).unwrap();
    assert_eq!(
        dictation(&events)[0],
        DictationEvent::Listening { loading: false }
    );
    engine.shutdown().unwrap();
    assert_eq!(transcribers.load(Ordering::Relaxed), 2);
}

#[test]
fn an_instruction_gets_fixes_but_no_snippets_or_cleanup() {
    use monday_core::word_list::{NewRule, RuleKind};
    let setup = setup();
    let models = FakeModels::default();
    let cleanups = models.cleanups.clone();
    let (engine, events) = Engine::start(config(&setup, models)).unwrap();
    let rule = |kind, heard: &str, write: &str| NewRule {
        kind,
        heard: vec![heard.into()],
        write: write.into(),
    };
    let store = engine.store();
    store
        .add_word_rule(&rule(RuleKind::Fix, "two three", "2-3"))
        .unwrap();
    store
        .add_word_rule(&rule(RuleKind::Snippet, "four", "Thanks, Alex"))
        .unwrap();

    engine.send(Command::StartInstruction).unwrap();
    let seen = dictation(&events);
    assert!(!seen.contains(&DictationEvent::Writing), "{seen:?}");
    assert_eq!(done(&seen).text, "one 2-3 four");
    assert!(cleanups.lock().unwrap().is_empty());
    engine.shutdown().unwrap();
}

/// A provider that accepts a request and never answers it.
fn never_answers() -> Provider {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let provider = Provider::Ollama {
        url: format!("http://{}", listener.local_addr().unwrap()),
        model: "slow".into(),
    };
    thread::spawn(move || {
        let held: Vec<_> = listener.incoming().collect();
        drop(held);
    });
    provider
}

fn rewrite_ended(events: &Receiver<Event>) -> RewriteEvent {
    match until(events, |e| matches!(e, Event::Rewrite(_))).pop() {
        Some(Event::Rewrite(end)) => end,
        other => panic!("no rewrite ended: {other:?}"),
    }
}

#[test]
fn a_rewrite_sends_the_instruction_and_selection_and_returns_the_text() {
    let setup = setup();
    let ollama = FakeOllama::answering(|_| r#"{"text": "Ship Friday."}"#.into());
    let (engine, events) = Engine::start(config(&setup, FakeModels::default())).unwrap();

    engine
        .send(Command::Rewrite {
            writer: Writer::Provider {
                provider: ollama.provider(),
                thinking: None,
            },
            selection: "We are going to ship on Friday, I think.\n".into(),
            instruction: "make it shorter".into(),
        })
        .unwrap();
    assert_eq!(
        rewrite_ended(&events),
        RewriteEvent::Done(Rewritten {
            text: "Ship Friday.\n".into(),
            author: Author {
                provider: ProviderKind::Ollama,
                model: Some("fake-model".into()),
            }
            .to_string(),
        })
    );
    let requests = ollama.requests.lock().unwrap().clone();
    let request: serde_json::Value = serde_json::from_str(&requests[0]).unwrap();
    let message = request["messages"][1]["content"].as_str().unwrap();
    assert!(
        message.starts_with("Instruction: make it shorter"),
        "{message}"
    );
    assert!(message.contains("<text>\nWe are going to ship on Friday, I think.\n\n</text>"));
    assert_eq!(request["format"]["required"], serde_json::json!(["text"]));
    engine.shutdown().unwrap();
}

#[test]
fn a_rewrite_can_be_cancelled_and_a_bad_reply_fails() {
    let setup = setup();
    let silent = never_answers();
    let (engine, events) = Engine::start(config(&setup, FakeModels::default())).unwrap();
    let rewrite = |provider: Provider| Command::Rewrite {
        writer: Writer::Provider {
            provider,
            thinking: None,
        },
        selection: "Hello.".into(),
        instruction: "translate to French".into(),
    };

    engine.send(rewrite(silent)).unwrap();
    engine.send(Command::CancelRewrite).unwrap();
    assert_eq!(rewrite_ended(&events), RewriteEvent::Cancelled);

    let chatty = FakeOllama::answering(|_| "Sure! Bonjour.".into());
    engine.send(rewrite(chatty.provider())).unwrap();
    assert!(matches!(
        rewrite_ended(&events),
        RewriteEvent::Failed(RewriteError::BadReply(_))
    ));
    engine.shutdown().unwrap();
}

/// Meeting notes in Obsidian, end to end: the engine's Obsidian thread runs
/// the real `note.js` through a stand-in for the `obsidian` command line
/// (tests/fixtures/fake-obsidian.mjs), which keeps the vault on disk. Needs
/// `node` and a Unix shell; skipped without them. The real-Obsidian test at
/// the end runs everywhere.
mod obsidian {
    use std::fs;

    use monday_core::calendar::CalendarSource;
    use monday_core::obsidian::{
        NamePattern, NoteLink, ObsidianEvent, ObsidianSetup, Subject, VaultFolder,
    };

    use super::*;

    struct Vault {
        home: PathBuf,
        program: PathBuf,
    }

    impl Vault {
        /// A running Obsidian with one vault, "Work", open.
        #[cfg(not(unix))]
        fn new(_dir: &Path) -> Option<Self> {
            eprintln!("skipped: the Obsidian stand-in is a shell script");
            None
        }

        /// A running Obsidian with one vault, "Work", open.
        #[cfg(unix)]
        fn new(dir: &Path) -> Option<Self> {
            use std::os::unix::fs::PermissionsExt as _;

            if std::process::Command::new("node")
                .arg("--version")
                .output()
                .is_err()
            {
                eprintln!("skipped: the Obsidian tests need node");
                return None;
            }
            let home = dir.join("obsidian");
            fs::create_dir_all(home.join("vaults/Work")).unwrap();
            let script =
                Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/fake-obsidian.mjs");
            let program = dir.join("obsidian-cli");
            fs::write(
                &program,
                format!(
                    "#!/bin/sh\nFAKE_OBSIDIAN_HOME='{}' exec node '{}' \"$@\"\n",
                    home.display(),
                    script.display()
                ),
            )
            .unwrap();
            fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
            let vault = Self { home, program };
            vault.set_running(true);
            Some(vault)
        }

        fn set_running(&self, running: bool) {
            let state = format!(r#"{{"running":{running},"active":"Work","vaults":["Work"]}}"#);
            fs::write(self.home.join("state.json"), state).unwrap();
        }

        fn setup(&self) -> ObsidianSetup {
            ObsidianSetup {
                program: self.program.clone(),
                vault: None,
                folder: VaultFolder::default(),
                name: NamePattern::default(),
                template: None,
                create_on_record: false,
                include_transcript: true,
            }
        }

        fn path(&self, note: &str) -> PathBuf {
            self.home.join("vaults/Work").join(note)
        }

        fn read(&self, note: &str) -> String {
            fs::read_to_string(self.path(note)).unwrap()
        }

        /// Every note in the vault, relative to it.
        fn notes(&self) -> Vec<String> {
            fn walk(dir: &Path, rel: &str, out: &mut Vec<String>) {
                for entry in fs::read_dir(dir).unwrap() {
                    let entry = entry.unwrap();
                    let name = entry.file_name().to_string_lossy().into_owned();
                    let rel = if rel.is_empty() {
                        name
                    } else {
                        format!("{rel}/{name}")
                    };
                    if entry.file_type().unwrap().is_dir() {
                        walk(&entry.path(), &rel, out);
                    } else if Path::new(&rel).extension().is_some_and(|e| e == "md") {
                        out.push(rel);
                    }
                }
            }
            let mut out = Vec::new();
            walk(&self.home.join("vaults/Work"), "", &mut out);
            out.sort();
            out
        }
    }

    fn opened(subject: Subject) -> impl Fn(&Event) -> bool {
        move |e| matches!(e, Event::Obsidian(ObsidianEvent::NoteOpened { subject: s, .. }) if *s == subject)
    }

    fn link_changed(meeting: MeetingId) -> impl Fn(&Event) -> bool {
        move |e| matches!(e, Event::Obsidian(ObsidianEvent::LinkChanged { meeting: m }) if *m == meeting)
    }

    fn no_failure(seen: &[Event]) {
        for event in seen {
            assert!(
                !matches!(event, Event::Obsidian(ObsidianEvent::Failed { .. })),
                "{event:?}"
            );
        }
    }

    fn rename(engine: &Engine, events: &Receiver<Event>, meeting: MeetingId, name: &str) {
        let speaker = engine.store().speakers(meeting).unwrap()[0].id;
        engine
            .send(Command::RenameSpeaker {
                speaker,
                name: Some(name.into()),
            })
            .unwrap();
        no_failure(&until(events, link_changed(meeting)));
    }

    /// Turns the transcript off, then on, and reads the note after each.
    fn toggle_transcript(
        engine: &Engine,
        events: &Receiver<Event>,
        meeting: MeetingId,
        setup: &ObsidianSetup,
        read: impl Fn() -> String,
    ) -> [String; 2] {
        [false, true].map(|include_transcript| {
            let setup = ObsidianSetup {
                include_transcript,
                ..setup.clone()
            };
            engine.send(Command::UseObsidian(Some(setup))).unwrap();
            no_failure(&until(events, link_changed(meeting)));
            read()
        })
    }

    #[test]
    fn turning_the_transcript_off_and_on_updates_notes_already_made() {
        let setup = setup();
        let Some(vault) = Vault::new(setup.dir.path()) else {
            return;
        };
        let config = config(&setup, FakeModels::default()).with_obsidian(Some(vault.setup()));
        let (engine, events) = Engine::start(config).unwrap();
        let (meeting, _) = record(&engine, &events);
        engine.send(Command::SendToObsidian(meeting)).unwrap();
        no_failure(&until(&events, opened(Subject::Meeting(meeting))));
        let [path] = &vault.notes()[..] else {
            panic!("{:?}", vault.notes())
        };
        let before = vault.read(path);
        assert!(before.contains("alpha beta gamma delta"), "{before}");

        let [off, on] = toggle_transcript(&engine, &events, meeting, &vault.setup(), || {
            vault.read(path)
        });
        assert!(!off.contains("Transcript"), "{off}");
        assert!(!off.contains("alpha beta gamma delta"), "{off}");
        assert_eq!(off.matches("<!-- monday:begin").count(), 1, "{off}");
        assert_eq!(on, before);
        engine.shutdown().unwrap();
    }

    #[test]
    fn a_sent_meeting_keeps_one_block_that_follows_renames_and_waits_for_obsidian() {
        let setup = setup();
        let Some(vault) = Vault::new(setup.dir.path()) else {
            return;
        };
        let config = config(&setup, FakeModels::default()).with_obsidian(Some(vault.setup()));
        let (engine, events) = Engine::start(config).unwrap();
        let (meeting, _) = record(&engine, &events);
        // No note yet: a meeting goes to Obsidian when asked.
        assert!(vault.notes().is_empty());

        engine.send(Command::SendToObsidian(meeting)).unwrap();
        let seen = until(&events, opened(Subject::Meeting(meeting)));
        no_failure(&seen);
        let notes = vault.notes();
        let [path] = notes.as_slice() else {
            panic!("{notes:?}")
        };
        assert!(
            path.starts_with("calendar/meetings/") && path.ends_with(" Meeting 1.md"),
            "{path}"
        );
        let text = vault.read(path);
        for part in [
            "monday-note: \"mn-",
            "## Notes",
            "<!-- monday:begin mn-",
            "> [!quote]- Transcript",
            "alpha beta gamma delta",
        ] {
            assert!(text.contains(part), "{part} missing from:\n{text}");
        }
        assert_eq!(
            engine.store().note_link(meeting).unwrap(),
            Some(NoteLink::Sent {
                vault: "Work".into(),
                path: path.clone()
            })
        );

        // The user writes in the note, then moves and renames it.
        let mine = text.replace("## Notes\n", "## Notes\nMy own words.\n");
        fs::write(vault.path("Planning.md"), &mine).unwrap();
        fs::remove_file(vault.path(path)).unwrap();

        // A change in Monday rewrites only its block, in the moved note.
        rename(&engine, &events, meeting, "Ada");
        assert_eq!(vault.notes(), ["Planning.md"]);
        let text = vault.read("Planning.md");
        assert!(text.contains("My own words.\n"), "{text}");
        assert!(text.contains("People: [[Ada]]"), "{text}");
        assert!(
            text.contains("**[0:02] Ada:** alpha beta gamma delta"),
            "{text}"
        );
        assert_eq!(text.matches("<!-- monday:begin").count(), 1, "{text}");

        // Obsidian closes: the change waits, and the note is untouched.
        vault.set_running(false);
        rename(&engine, &events, meeting, "Ada Lovelace");
        assert!(
            matches!(
                engine.store().note_link(meeting).unwrap(),
                Some(NoteLink::Waiting { ref reason, .. }) if reason == "Obsidian is not open."
            ),
            "{:?}",
            engine.store().note_link(meeting)
        );
        assert_eq!(vault.read("Planning.md"), text);

        // It is open again: the next change writes the latest block.
        vault.set_running(true);
        rename(&engine, &events, meeting, "Ada L.");
        let text = vault.read("Planning.md");
        assert!(text.contains("**[0:02] Ada L.:**"), "{text}");
        assert!(matches!(
            engine.store().note_link(meeting).unwrap(),
            Some(NoteLink::Sent { ref path, .. }) if path == "Planning.md"
        ));
        engine.shutdown().unwrap();
    }

    /// The same against a real Obsidian, run by hand: set
    /// `MONDAY_OBSIDIAN_CLI` to the `obsidian` command and
    /// `MONDAY_OBSIDIAN_VAULT_DIR` to the open vault's folder. Writes one
    /// note into `monday-test/` in that vault. Use a scratch vault.
    #[test]
    #[ignore = "needs a running Obsidian and a scratch vault"]
    fn a_meeting_goes_into_a_real_obsidian() {
        let (Ok(program), Ok(dir)) = (
            std::env::var("MONDAY_OBSIDIAN_CLI"),
            std::env::var("MONDAY_OBSIDIAN_VAULT_DIR"),
        ) else {
            panic!("set MONDAY_OBSIDIAN_CLI and MONDAY_OBSIDIAN_VAULT_DIR");
        };
        let setup = setup();
        let obsidian = ObsidianSetup {
            program: program.into(),
            vault: None,
            folder: VaultFolder::parse("monday-test").unwrap(),
            name: NamePattern::parse("{date} {time} {title} {title}").unwrap(),
            template: None,
            create_on_record: false,
            include_transcript: true,
        };
        let config = config(&setup, FakeModels::default()).with_obsidian(Some(obsidian.clone()));
        let (engine, events) = Engine::start(config).unwrap();
        let (meeting, _) = record(&engine, &events);
        engine.send(Command::SendToObsidian(meeting)).unwrap();
        no_failure(&until(&events, opened(Subject::Meeting(meeting))));
        let Some(NoteLink::Sent { path, .. }) = engine.store().note_link(meeting).unwrap() else {
            panic!("{:?}", engine.store().note_link(meeting));
        };
        let file = Path::new(&dir).join(&path);
        let text = fs::read_to_string(&file).unwrap();
        assert!(
            text.contains("monday-note:") && text.contains("<!-- monday:begin"),
            "{text}"
        );

        // The user writes in the note; a change in Monday keeps it.
        fs::write(
            &file,
            text.replace("## Notes\n", "## Notes\nTyped in Obsidian.\n"),
        )
        .unwrap();
        std::thread::sleep(Duration::from_secs(2));
        rename(&engine, &events, meeting, "Ada");
        let text = fs::read_to_string(&file).unwrap();
        assert!(
            text.contains("Typed in Obsidian.") && text.contains("[[Ada]]"),
            "{text}"
        );
        assert_eq!(text.matches("<!-- monday:begin").count(), 1, "{text}");
        eprintln!("{}:\n{text}", file.display());

        let [off, on] = toggle_transcript(&engine, &events, meeting, &obsidian, || {
            fs::read_to_string(&file).unwrap()
        });
        assert!(!off.contains("Transcript"), "{off}");
        assert!(off.contains("Typed in Obsidian."), "{off}");
        assert_eq!(on, text);
        engine.shutdown().unwrap();
    }

    #[test]
    fn a_recording_for_a_prepped_event_joins_its_note() {
        let setup = setup();
        let Some(vault) = Vault::new(setup.dir.path()) else {
            return;
        };
        // An event on now, with two people invited.
        let start = SystemTime::now() - Duration::from_mins(10);
        let fmt = |at: SystemTime| {
            chrono::DateTime::<chrono::Utc>::from(at)
                .format("%Y%m%dT%H%M%SZ")
                .to_string()
        };
        let ics = setup.dir.path().join("work.ics");
        fs::write(
            &ics,
            format!(
                "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//Test//EN\r\nBEGIN:VEVENT\r\n\
                 UID:plan@example.com\r\nDTSTART:{}\r\nDTEND:{}\r\nSUMMARY:Planning\r\n\
                 ORGANIZER;CN=Ada Lovelace:mailto:ada@example.com\r\n\
                 ATTENDEE;CN=Bob:mailto:bob@example.com\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n",
                fmt(start),
                fmt(start + Duration::from_hours(1)),
            ),
        )
        .unwrap();
        let start_ms = chrono::DateTime::<chrono::Utc>::from(start).timestamp() * 1000;
        let event = format!("plan@example.com@{start_ms}");
        let config = config(&setup, FakeModels::default())
            .with_calendar(CalendarSource::File(ics))
            .with_obsidian(Some(vault.setup()));
        let (engine, events) = Engine::start(config).unwrap();

        engine.send(Command::PrepNote(event.clone())).unwrap();
        no_failure(&until(&events, opened(Subject::Event(event.clone()))));
        // Prepping twice opens the same note.
        engine.send(Command::PrepNote(event.clone())).unwrap();
        no_failure(&until(&events, opened(Subject::Event(event.clone()))));
        let notes = vault.notes();
        let [path] = notes.as_slice() else {
            panic!("{notes:?}")
        };
        assert!(path.ends_with(" Planning.md"), "{path}");
        let prepped = vault.read(path);
        assert!(
            prepped.contains("Ada Lovelace") && prepped.contains("Bob"),
            "{prepped}"
        );
        assert!(!prepped.contains("monday:begin"), "{prepped}");

        engine
            .send(Command::StartRecordingForEvent {
                title: "Planning".into(),
                event: event.clone(),
            })
            .unwrap();
        let seen = until(&events, |e| matches!(e, Event::RecordingStarted { .. }));
        let Some(Event::RecordingStarted { meeting }) = seen.last().cloned() else {
            unreachable!()
        };
        engine.send(Command::StopRecording).unwrap();
        until(&events, ready(meeting));
        // Written quietly once the meeting is ready.
        until(&events, |e| {
            link_changed(meeting)(e)
                && matches!(
                    engine.store().note_link(meeting),
                    Ok(Some(NoteLink::Sent { .. }))
                )
        });
        assert_eq!(vault.notes(), notes);
        let text = vault.read(path);
        assert!(text.contains("<!-- monday:begin"), "{text}");
        assert!(
            text.contains(&format!("calendar-event: \"{event}\"")),
            "{text}"
        );
        assert_eq!(
            engine
                .store()
                .meetings_for_events(std::slice::from_ref(&event))
                .unwrap()[&event],
            [meeting]
        );
        engine.shutdown().unwrap();
    }
}

#[test]
fn moments_are_marked_while_recording_and_can_be_deleted() {
    let setup = setup();
    let (engine, events) = Engine::start(config(&setup, FakeModels::default())).unwrap();

    // Marking outside a recording fails cleanly.
    engine.send(Command::MarkMoment).unwrap();
    let seen = until(&events, |e| matches!(e, Event::Error(_)));
    assert!(matches!(
        seen.last(),
        Some(Event::Error(EngineError::NotRecording))
    ));

    engine.send(Command::StartRecording).unwrap();
    let seen = until(&events, |e| matches!(e, Event::RecordingStarted { .. }));
    let Some(Event::RecordingStarted { meeting }) = seen.last().cloned() else {
        unreachable!()
    };

    engine.send(Command::MarkMoment).unwrap();
    let seen = until(&events, |e| matches!(e, Event::MomentMarked { .. }));
    let Some(Event::MomentMarked {
        meeting: marked_meeting,
        moment,
    }) = seen.last().cloned()
    else {
        unreachable!()
    };
    assert_eq!(marked_meeting, meeting);
    assert_eq!(engine.store().moments(meeting).unwrap(), [moment]);

    engine.send(Command::StopRecording).unwrap();
    until(
        &events,
        |e| matches!(e, Event::MeetingReady { meeting: id } if *id == meeting),
    );
    assert_eq!(engine.store().moments(meeting).unwrap(), [moment]);

    engine.send(Command::DeleteMoment(moment.id)).unwrap();
    until(
        &events,
        |e| matches!(e, Event::MeetingChanged { meeting: id } if *id == meeting),
    );
    assert!(engine.store().moments(meeting).unwrap().is_empty());

    // Moments can also be added after the fact (e.g. on an imported or ready meeting).
    engine
        .send(Command::AddMoment {
            meeting,
            at: Duration::from_secs(15),
        })
        .unwrap();
    let seen = until(
        &events,
        |e| matches!(e, Event::MeetingChanged { meeting: id } if *id == meeting),
    );
    assert!(
        !seen.iter().any(|e| matches!(e, Event::MomentMarked { .. })),
        "adding a moment after the fact should not trigger the live overlay event"
    );
    let stored = engine.store().moments(meeting).unwrap();
    assert_eq!(stored.len(), 1);
    assert_eq!(stored[0].at, Duration::from_secs(15));

    engine.shutdown().unwrap();
}
