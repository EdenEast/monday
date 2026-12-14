//! A microphone test: opens the mic the way dictation does, reports what
//! arrives many times a second, and keeps the last few seconds so the user
//! can hear them back.
//!
//! Both tracks feed one channel, because on Android the mic feeds the system
//! track (see [`super::cpal`]).

use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use super::{Capture, CaptureSource, Feed, Notice, QUEUE, Sinks};
use crate::BoxError;

/// How often a reading is reported.
const EVERY: Duration = Duration::from_millis(50);
/// How much audio is kept for playing back.
pub const KEEP: Duration = Duration::from_secs(5);
/// A sample this close to full scale counts as clipped.
const CLIP: f32 = 0.99;

/// What the mic sent since the last reading.
#[derive(Debug, Clone, PartialEq)]
pub struct Reading {
    /// Loudness from 0 (silence) to 1, as dictation shows it.
    pub level: f32,
    /// The loudest sample, from 0 to 1.
    pub peak: f32,
    pub clipped: bool,
    /// The format of the latest buffer; `None` until audio arrives.
    pub sample_rate_hz: Option<u32>,
    pub channels: Option<u16>,
    /// Audio received since the test started.
    pub heard: Duration,
    /// Why there is no audio, if capture said so.
    pub problem: Option<String>,
}

/// The last [`KEEP`] of the mic, mixed to mono.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Clip {
    pub samples: Vec<f32>,
    pub sample_rate_hz: u32,
}

/// A running test. Dropping it closes the mic.
pub struct MicTest {
    capture: Option<Box<dyn Capture>>,
    thread: Option<JoinHandle<()>>,
    clip: Arc<Mutex<Clip>>,
}

impl MicTest {
    /// Opens the mic and calls `report` with a reading every [`EVERY`] until
    /// the test is dropped.
    pub fn start(
        source: &dyn CaptureSource,
        report: impl Fn(Reading) + Send + 'static,
    ) -> Result<Self, BoxError> {
        let (track, buffers) = mpsc::sync_channel(QUEUE);
        let (notices, notice_inbox) = mpsc::channel();
        let sinks = Sinks {
            mic: track.clone(),
            system: track,
            notices,
        };
        let capture = source.start_mic(Instant::now(), sinks)?;
        let clip = Arc::default();
        let kept = Arc::clone(&clip);
        let thread = thread::Builder::new()
            .name("mic-test".into())
            .spawn(move || listen(&buffers, &notice_inbox, &kept, &report))?;
        Ok(Self {
            capture: Some(capture),
            thread: Some(thread),
            clip,
        })
    }

    /// The audio kept so far.
    pub fn clip(&self) -> Clip {
        self.clip
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

impl Drop for MicTest {
    fn drop(&mut self) {
        // Dropping the capture drops the senders, which ends the thread.
        self.capture = None;
        if let Some(thread) = self.thread.take()
            && thread.join().is_err()
        {
            log::error!("the mic test thread panicked");
        }
    }
}

fn listen(
    buffers: &Receiver<Feed>,
    notices: &Receiver<Notice>,
    clip: &Mutex<Clip>,
    report: &impl Fn(Reading),
) {
    let mut squares = 0.0_f32;
    let mut count = 0_usize;
    let mut reading = Reading {
        level: 0.0,
        peak: 0.0,
        clipped: false,
        sample_rate_hz: None,
        channels: None,
        heard: Duration::ZERO,
        problem: None,
    };
    let mut next = Instant::now() + EVERY;
    loop {
        match buffers.recv_timeout(next.saturating_duration_since(Instant::now())) {
            Ok(Feed::Audio(buffer)) => {
                let rate = buffer.sample_rate_hz.get();
                let channels = usize::from(buffer.channels.get());
                squares += buffer.samples.iter().map(|s| s * s).sum::<f32>();
                count += buffer.samples.len();
                let peak = buffer.samples.iter().fold(0.0_f32, |m, s| m.max(s.abs()));
                reading.peak = reading.peak.max(peak);
                reading.clipped |= peak >= CLIP;
                reading.sample_rate_hz = Some(rate);
                reading.channels = Some(buffer.channels.get());
                reading.problem = None;
                #[expect(clippy::cast_precision_loss, reason = "frame counts fit")]
                let seconds = (buffer.samples.len() / channels) as f64 / f64::from(rate);
                reading.heard += Duration::from_secs_f64(seconds);
                keep(
                    &mut clip.lock().unwrap_or_else(PoisonError::into_inner),
                    &buffer.samples,
                    channels,
                    rate,
                );
            }
            Ok(Feed::Paused(_)) | Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return,
        }
        if Instant::now() < next {
            continue;
        }
        next = Instant::now() + EVERY;
        if let Some(problem) = notices.try_iter().find_map(|notice| match notice {
            Notice::NoDevice { reason, .. } => Some(reason),
            _ => None,
        }) {
            reading.problem = Some(problem);
        }
        #[expect(clippy::cast_precision_loss, reason = "a level, not a count")]
        let rms = if count == 0 {
            0.0
        } else {
            (squares / count as f32).sqrt()
        };
        reading.level = crate::dictation::loudness(rms);
        report(reading.clone());
        squares = 0.0;
        count = 0;
        reading.peak = 0.0;
        reading.clipped = false;
    }
}

/// Adds interleaved `samples` to the clip as mono, dropping the oldest
/// beyond [`KEEP`]. A new rate starts the clip over.
fn keep(clip: &mut Clip, samples: &[f32], channels: usize, rate: u32) {
    if clip.sample_rate_hz != rate {
        *clip = Clip {
            samples: Vec::new(),
            sample_rate_hz: rate,
        };
    }
    #[expect(clippy::cast_precision_loss, reason = "channel counts are small")]
    let width = channels as f32;
    clip.samples.extend(
        samples
            .chunks_exact(channels)
            .map(|frame| frame.iter().sum::<f32>() / width),
    );
    let limit = usize::try_from(u64::from(rate) * KEEP.as_secs()).unwrap_or(usize::MAX);
    let excess = clip.samples.len().saturating_sub(limit);
    clip.samples.drain(..excess);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_the_latest_seconds_as_mono() {
        let mut clip = Clip::default();
        keep(&mut clip, &[0.2, 0.4, 0.6, 0.8], 2, 10);
        assert_eq!(clip.sample_rate_hz, 10);
        assert_eq!(clip.samples.len(), 2);
        assert!((clip.samples[0] - 0.3).abs() < 1e-6);
        keep(&mut clip, &vec![0.0; 200], 2, 10);
        assert_eq!(clip.samples.len(), 50, "5 s at 10 Hz");
        keep(&mut clip, &[1.0], 1, 20);
        assert_eq!(clip.samples, [1.0], "a new rate starts over");
    }
}
