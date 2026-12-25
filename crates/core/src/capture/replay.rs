//! Replays a mic and a system WAV file as if they were being captured, so
//! the whole pipeline can run without audio devices: `stenna-cli record
//! --replay`, and engine tests.
//!
//! Unlike a device callback, replay may block: it sends with `send`, so
//! nothing is dropped however fast it runs.
//!
//! A replay started from a pause point carries on from that point of the
//! files, so pausing a replayed recording pauses the files too.

use std::num::{NonZeroU16, NonZeroU32};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use super::{Buffer, Capture, CaptureSource, Feed, Format, Sinks};
use crate::BoxError;
use crate::audio::wav::Wav;
use crate::meeting::Source;

/// How fast to replay.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pace {
    /// Like a live recording. Stopping cuts the replay short.
    RealTime,
    /// As fast as the pipeline takes it. Stopping waits for the end, so
    /// the result does not depend on timing.
    Fast,
}

#[derive(Debug, Clone)]
pub struct ReplaySource {
    pub mic: PathBuf,
    pub system: PathBuf,
    pub pace: Pace,
}

/// 10 ms blocks, like WASAPI.
const BLOCK: Duration = Duration::from_millis(10);

impl CaptureSource for ReplaySource {
    fn start(
        &self,
        origin: Instant,
        from: Duration,
        sinks: Sinks,
    ) -> Result<Box<dyn Capture>, BoxError> {
        let read = |path: &PathBuf| {
            Wav::read(path).map_err(|error| format!("reading {}: {error}", path.display()))
        };
        let wavs = [read(&self.mic)?, read(&self.system)?];
        let formats = wavs.each_ref().map(|wav| Format {
            sample_rate_hz: NonZeroU32::new(wav.sample_rate).unwrap_or(NonZeroU32::MIN),
            channels: NonZeroU16::new(wav.channels).unwrap_or(NonZeroU16::MIN),
        });
        let stop = Arc::new(AtomicBool::new(false));
        let pace = self.pace;
        let thread_stop = stop.clone();
        let thread = thread::Builder::new()
            .name("replay".into())
            .spawn(move || replay(&wavs, formats, pace, origin, from, &sinks, &thread_stop))?;
        Ok(Box::new(Running {
            formats,
            pace,
            stop,
            thread: Some(thread),
        }))
    }
}

fn replay(
    wavs: &[Wav; 2],
    formats: [Format; 2],
    pace: Pace,
    origin: Instant,
    from: Duration,
    sinks: &Sinks,
    stop: &AtomicBool,
) {
    let first = u32::try_from(from.as_nanos() / BLOCK.as_nanos()).unwrap_or(u32::MAX);
    for step in first.. {
        let at = BLOCK * step;
        if pace == Pace::RealTime {
            if stop.load(Ordering::Relaxed) {
                return;
            }
            if let Some(wait) = (origin + at).checked_duration_since(Instant::now()) {
                thread::sleep(wait);
            }
        }
        let mut sent = false;
        for ((wav, format), source) in wavs.iter().zip(formats).zip(Source::ALL) {
            let channels = usize::from(wav.channels);
            let frames = usize::try_from(u64::from(wav.sample_rate) * u64::from(step) / 100)
                .unwrap_or(usize::MAX);
            let next = usize::try_from(u64::from(wav.sample_rate) * u64::from(step + 1) / 100)
                .unwrap_or(usize::MAX);
            let (from, to) = (frames * channels, (next * channels).min(wav.samples.len()));
            if from >= to {
                continue;
            }
            sent = true;
            let buffer = Buffer {
                source,
                at,
                sample_rate_hz: format.sample_rate_hz,
                channels: format.channels,
                samples: wav.samples[from..to].to_vec(),
            };
            if sinks.track(source).send(Feed::Audio(buffer)).is_err() {
                return;
            }
        }
        if !sent {
            return;
        }
    }
}

struct Running {
    formats: [Format; 2],
    pace: Pace,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Capture for Running {
    fn format(&self, source: Source) -> Format {
        match source {
            Source::Mic => self.formats[0],
            Source::System => self.formats[1],
        }
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        if self.pace == Pace::RealTime {
            self.stop.store(true, Ordering::Relaxed);
        }
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}
