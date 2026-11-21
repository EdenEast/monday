//! Engine lifecycle, observed through its public command/event API.

use std::sync::mpsc::Receiver;

use monday_core::meeting::MeetingId;
use monday_core::{Command, Config, Engine, EngineError, Event};

const FIRST: MeetingId = MeetingId::new(1);
const SECOND: MeetingId = MeetingId::new(2);

fn start() -> (Engine, Receiver<Event>) {
    Engine::start(Config::default()).expect("start engine")
}

/// Shuts the engine down and returns every event it emitted.
fn finish(engine: Engine, events: &Receiver<Event>) -> Vec<Event> {
    engine.shutdown().expect("engine thread panicked");
    // The thread has exited, so every event is already queued.
    events.try_iter().collect()
}

#[test]
fn start_then_stop_emits_lifecycle_in_order() {
    let (engine, events) = start();
    engine.send(Command::StartRecording).unwrap();
    engine.send(Command::StopRecording).unwrap();

    assert_eq!(
        finish(engine, &events),
        [
            Event::RecordingStarted { meeting: FIRST },
            Event::RecordingStopped { meeting: FIRST },
            Event::MeetingReady { meeting: FIRST },
        ]
    );
}

#[test]
fn each_recording_is_a_new_meeting() {
    let (engine, events) = start();
    for _ in 0..2 {
        engine.send(Command::StartRecording).unwrap();
        engine.send(Command::StopRecording).unwrap();
    }

    let started: Vec<_> = finish(engine, &events)
        .into_iter()
        .filter(|event| matches!(event, Event::RecordingStarted { .. }))
        .collect();
    assert_eq!(
        started,
        [
            Event::RecordingStarted { meeting: FIRST },
            Event::RecordingStarted { meeting: SECOND },
        ]
    );
}

#[test]
fn stop_while_idle_is_rejected() {
    let (engine, events) = start();
    engine.send(Command::StopRecording).unwrap();

    assert_eq!(
        finish(engine, &events),
        [Event::Error(EngineError::NotRecording)]
    );
}

#[test]
fn start_while_recording_is_rejected_and_keeps_the_meeting() {
    let (engine, events) = start();
    engine.send(Command::StartRecording).unwrap();
    engine.send(Command::StartRecording).unwrap();
    engine.send(Command::StopRecording).unwrap();

    assert_eq!(
        finish(engine, &events),
        [
            Event::RecordingStarted { meeting: FIRST },
            Event::Error(EngineError::AlreadyRecording { meeting: FIRST }),
            Event::RecordingStopped { meeting: FIRST },
            Event::MeetingReady { meeting: FIRST },
        ]
    );
}

#[test]
fn shutdown_while_recording_stops_the_meeting() {
    let (engine, events) = start();
    engine.send(Command::StartRecording).unwrap();

    assert_eq!(
        finish(engine, &events),
        [
            Event::RecordingStarted { meeting: FIRST },
            Event::RecordingStopped { meeting: FIRST },
            Event::MeetingReady { meeting: FIRST },
        ]
    );
}

#[test]
fn shutdown_closes_the_event_channel() {
    let (engine, events) = start();
    engine.shutdown().expect("engine thread panicked");

    assert!(events.recv().is_err(), "channel should be closed");
}
