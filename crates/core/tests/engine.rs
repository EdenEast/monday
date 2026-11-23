//! The engine end to end, through its command/event API, with WAV replay
//! for capture and fake models: lifecycle, live segments, processing,
//! crash recovery, retries and labelling.
#![allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "test signal arithmetic on small numbers"
)]

use std::num::NonZeroU32;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::Receiver;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

use monday_core::Compute;
use monday_core::asr::{Transcriber, Transcript};
use monday_core::audio::opus_file;
use monday_core::capture::replay::{Pace, ReplaySource};
use monday_core::capture::{Capture, CaptureSource, Sinks};
use monday_core::data_dir::DataDir;
use monday_core::diarize::{Diarizer, Turn};
use monday_core::meeting::{MeetingId, MeetingState, Source, Span, Voice, Word};
use monday_core::models::ModelFile;
use monday_core::pipeline::Models;
use monday_core::store::Store;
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

/// One remote speaker for the whole track. Fails while `failures` is above
/// zero, counting down.
struct FakeDiarizer {
    samples: usize,
    failures: Arc<AtomicUsize>,
}

impl Diarizer for FakeDiarizer {
    fn feed(&mut self, samples: &[f32]) -> Result<Vec<Turn>, BoxError> {
        self.samples += samples.len();
        Ok(vec![])
    }

    fn flush(&mut self) -> Result<Vec<Turn>, BoxError> {
        if self
            .failures
            .fetch_update(Ordering::SeqCst, Ordering::SeqCst, |n| n.checked_sub(1))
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

#[derive(Default, Clone)]
struct FakeModels {
    missing: bool,
    diarizer_failures: Arc<AtomicUsize>,
    /// Where each transcriber was built, in order.
    transcribers: Arc<Mutex<Vec<Compute>>>,
    /// Where each diarizer was built, in order.
    diarizers: Arc<Mutex<Vec<Compute>>>,
}

impl Models for FakeModels {
    fn missing(&self) -> Vec<ModelFile> {
        if self.missing {
            monday_core::models::MANIFEST.to_vec()
        } else {
            vec![]
        }
    }

    fn vad(&self, source: Source) -> Result<Box<dyn Vad>, BoxError> {
        Ok(Box::new(Chunker::new(
            Loud,
            source,
            ChunkerConfig::default(),
        )))
    }

    fn transcriber(&self, compute: Compute) -> Result<Box<dyn Transcriber>, BoxError> {
        self.transcribers.lock().unwrap().push(compute);
        Ok(Box::new(FakeTranscriber))
    }

    fn diarizer(&self, compute: Compute) -> Result<Box<dyn Diarizer>, BoxError> {
        self.diarizers.lock().unwrap().push(compute);
        Ok(Box::new(FakeDiarizer {
            samples: 0,
            failures: self.diarizer_failures.clone(),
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

struct Setup {
    _dir: tempfile::TempDir,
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
        _dir: dir,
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
fn stop_while_idle_and_start_while_recording_are_rejected() {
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
    engine.send(Command::StopRecording).unwrap();
    until(&events, ready(meeting));
    engine.shutdown().unwrap();
}

#[test]
fn a_compute_change_applies_from_the_next_recording() {
    let setup = setup();
    let models = FakeModels::default();
    let (transcribers, diarizers) = (models.transcribers.clone(), models.diarizers.clone());
    let (engine, events) = Engine::start(config(&setup, models)).unwrap();

    // Switched mid-recording: this meeting stays on the CPU throughout.
    engine.send(Command::StartRecording).unwrap();
    let seen = until(&events, |e| matches!(e, Event::RecordingStarted { .. }));
    let Some(Event::RecordingStarted { meeting }) = seen.last().cloned() else {
        unreachable!()
    };
    engine.send(Command::UseCompute(Compute::Gpu)).unwrap();
    engine.send(Command::StopRecording).unwrap();
    until(&events, ready(meeting));

    // The next one runs on the GPU.
    record(&engine, &events);
    engine.shutdown().unwrap();
    assert_eq!(*transcribers.lock().unwrap(), [Compute::Cpu, Compute::Gpu]);
    assert_eq!(*diarizers.lock().unwrap(), [Compute::Cpu, Compute::Gpu]);
}

#[test]
fn recording_needs_the_models() {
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
    assert_eq!(engine.store().meetings().unwrap(), []);
    engine.shutdown().unwrap();
}

struct BrokenCapture;

impl CaptureSource for BrokenCapture {
    fn start(&self, _: Instant, _: Sinks) -> Result<Box<dyn Capture>, BoxError> {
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
    let hits = engine.store().search("gamma", 10).unwrap();
    assert_eq!(hits.len(), 1);

    let audio = setup.data.meeting_audio(meeting);
    assert!(audio.exists());
    engine.send(Command::DeleteMeeting(meeting)).unwrap();
    assert_eq!(
        until(&events, |_| true),
        [Event::MeetingDeleted { meeting }]
    );
    assert!(!audio.exists());
    assert_eq!(engine.store().search("gamma", 10).unwrap(), []);
    engine.shutdown().unwrap();
}

#[test]
fn a_meeting_cannot_be_deleted_while_recording() {
    let setup = setup();
    let (engine, events) = Engine::start(config(&setup, FakeModels::default())).unwrap();
    engine.send(Command::StartRecording).unwrap();
    let Some(Event::RecordingStarted { meeting }) = until(&events, |_| true).pop() else {
        panic!("expected RecordingStarted")
    };
    engine.send(Command::DeleteMeeting(meeting)).unwrap();
    assert!(matches!(
        until(&events, |e| matches!(e, Event::Error(_))).pop(),
        Some(Event::Error(EngineError::NotAllowed(_)))
    ));
    engine.send(Command::StopRecording).unwrap();
    until(&events, ready(meeting));
    engine.shutdown().unwrap();
}

#[test]
fn shutdown_closes_the_event_channel() {
    let setup = setup();
    let (engine, events) = Engine::start(config(&setup, FakeModels::default())).unwrap();
    engine.shutdown().unwrap();
    assert!(events.recv().is_err(), "channel should be closed");
}
