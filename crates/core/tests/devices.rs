//! Capture on the real audio devices. Ignored by default; run with
//! `cargo test -p monday-core --test devices -- --ignored`.

use std::sync::mpsc;
use std::time::{Duration, Instant};

use monday_core::capture::cpal::CpalSource;
use monday_core::capture::{Buffer, CaptureSource, Feed, Sinks};
use monday_core::meeting::Source;

#[test]
#[ignore = "needs a microphone"]
fn mic_buffers_arrive_on_the_meeting_clock() {
    let (mic, mic_rx) = mpsc::sync_channel(512);
    let (system, system_rx) = mpsc::sync_channel(512);
    let (notices, notice_rx) = mpsc::channel();
    let origin = Instant::now();
    let capture = CpalSource::default()
        .start(
            origin,
            Duration::ZERO,
            Sinks {
                mic,
                system,
                notices,
            },
        )
        .unwrap();
    let mic_format = capture.format(Source::Mic);
    println!(
        "formats: mic {:?}, system {:?}",
        capture.format(Source::Mic),
        capture.format(Source::System)
    );
    std::thread::sleep(Duration::from_secs(2));
    drop(capture);

    let buffers: Vec<_> = mic_rx.try_iter().filter_map(audio).collect();
    let system: Vec<_> = system_rx.try_iter().filter_map(audio).collect();
    let notices: Vec<_> = notice_rx.try_iter().collect();
    println!(
        "mic: {} buffers, system: {} buffers, notices: {notices:?}",
        buffers.len(),
        system.len()
    );
    // Callback sizes vary by audio host; check captured duration instead.
    let frames: usize = buffers
        .iter()
        .map(|buffer| buffer.samples.len() / usize::from(buffer.channels.get()))
        .sum();
    let minimum_frames = u64::from(mic_format.sample_rate_hz.get()) * 17 / 10;
    assert!(
        u64::try_from(frames).unwrap() >= minimum_frames,
        "mic captured {frames} frames in 2 s; expected at least {minimum_frames}"
    );
    let first = buffers[0].at;
    let last = buffers.last().unwrap().at;
    assert!(
        first < Duration::from_millis(200),
        "first buffer at {first:?}"
    );
    assert!(
        last > Duration::from_millis(1_700) && last < Duration::from_millis(2_100),
        "last buffer at {last:?}"
    );
    for pair in buffers.windows(2) {
        assert!(pair[1].at >= pair[0].at, "timestamps go backwards");
    }
}

#[test]
#[ignore = "needs a microphone"]
fn a_resumed_capture_starts_at_its_pause_point() {
    // As after a 5 s pause at 3 s: the origin moved forward, and capture
    // must begin at the pause point with nothing from before it.
    let paused_at = Duration::from_secs(3);
    let (mic, mic_rx) = mpsc::sync_channel(512);
    let (system, _system_rx) = mpsc::sync_channel(512);
    let (notices, _notice_rx) = mpsc::channel();
    let origin = Instant::now().checked_sub(paused_at).unwrap();
    let capture = CpalSource::default()
        .start(
            origin,
            paused_at,
            Sinks {
                mic,
                system,
                notices,
            },
        )
        .unwrap();
    std::thread::sleep(Duration::from_secs(1));
    drop(capture);
    let buffers: Vec<_> = mic_rx.try_iter().filter_map(audio).collect();
    let first = buffers.first().expect("no mic buffers").at;
    let last = buffers.last().unwrap().at;
    println!("first buffer at {first:?}, last at {last:?}");
    assert!(
        first >= paused_at && first < paused_at + Duration::from_millis(300),
        "first buffer at {first:?}"
    );
    assert!(
        last > paused_at + Duration::from_millis(700),
        "last buffer at {last:?}"
    );
}

#[test]
#[ignore = "needs PipeWire devices"]
#[cfg(target_os = "linux")]
fn named_microphones_do_not_resolve_to_loopback_sinks() {
    use cpal::traits::DeviceTrait;
    use monday_core::capture::cpal::{devices, find};

    let host = cpal::default_host();
    assert_eq!(host.id(), cpal::HostId::PipeWire);
    let inputs = devices().unwrap().inputs;
    assert!(!inputs.is_empty(), "needs at least one microphone");
    for name in inputs {
        let device = find(&host, false, &name).unwrap().unwrap();
        assert!(
            !device.supports_output(),
            "microphone {name} resolved to a sink"
        );
    }
}

/// Only capture sends to the tracks here, so every item is audio.
fn audio(feed: Feed) -> Option<Buffer> {
    match feed {
        Feed::Audio(buffer) => Some(buffer),
        Feed::Paused(_) => None,
    }
}
