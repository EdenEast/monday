//! Capture on the real audio devices. Ignored by default; run with
//! `cargo test -p monday-core --test devices -- --ignored`.

use std::sync::mpsc;
use std::time::{Duration, Instant};

use monday_core::capture::cpal::CpalSource;
use monday_core::capture::{CaptureSource, Sinks};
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
            Sinks {
                mic,
                system,
                notices,
            },
        )
        .unwrap();
    println!(
        "formats: mic {:?}, system {:?}",
        capture.format(Source::Mic),
        capture.format(Source::System)
    );
    std::thread::sleep(Duration::from_secs(2));
    drop(capture);

    let buffers: Vec<_> = mic_rx.try_iter().collect();
    let system: Vec<_> = system_rx.try_iter().collect();
    let notices: Vec<_> = notice_rx.try_iter().collect();
    println!(
        "mic: {} buffers, system: {} buffers, notices: {notices:?}",
        buffers.len(),
        system.len()
    );
    assert!(
        buffers.len() > 100,
        "mic sent {} buffers in 2 s",
        buffers.len()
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
