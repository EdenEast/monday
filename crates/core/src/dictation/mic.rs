//! The microphone of one dictation, and how loud it is.

use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, TryRecvError};
use std::thread;
use std::time::{Duration, Instant};

use super::POLL;
use crate::capture::{self, Buffer, Capture, CaptureSource, Feed, Notice, Sinks};
use crate::meeting::Source;

/// How often the microphone's level is reported while listening.
const LEVEL_EVERY: Duration = Duration::from_millis(50);

/// Where dictation gets its microphone audio.
pub(crate) enum AudioInput {
    /// Opens the microphone directly (outside a meeting, or while paused).
    Capture(Arc<dyn CaptureSource>),
    /// Taps the active recording's microphone stream.
    Tap {
        buffers: Receiver<Feed>,
        /// Notifies the mic track worker when dictation closes.
        stop: Box<dyn FnOnce() + Send>,
    },
}

/// What came from the microphone.
pub(super) enum Heard {
    Audio(Buffer),
    /// There is no microphone, for this reason. Nothing more comes.
    Missing(String),
}

/// A microphone, open until this is closed or dropped. A thread of its own
/// takes the audio, from the moment dictation starts. So none is lost while
/// the dictation thread loads a model, transcribes, or finishes other work.
pub(crate) struct Mic {
    /// Unbounded, since waiting here would drop speech. Ends when the
    /// microphone has closed, or when the source runs out.
    pub(super) heard: Receiver<Heard>,
    /// Dropped to close the microphone.
    open: Option<Sender<()>>,
}

impl Mic {
    pub(crate) fn open(input: AudioInput) -> Self {
        let (sender, heard) = mpsc::channel();
        let (open, closed) = mpsc::channel();
        let listening = sender.clone();
        let spawned = thread::Builder::new()
            .name("dictation-mic".into())
            .spawn(move || listen(input, &listening, &closed));
        if let Err(error) = spawned {
            let _ = sender.send(Heard::Missing(error.to_string()));
        }
        Self {
            heard,
            open: Some(open),
        }
    }

    /// Closes the microphone. Yields what it heard before closing.
    pub(super) fn close(&mut self) -> impl Iterator<Item = Heard> + '_ {
        self.open = None;
        self.heard.iter()
    }
}

/// Passes on what the microphone hears until `closed` hangs up.
fn listen(input: AudioInput, heard: &Sender<Heard>, closed: &Receiver<()>) {
    let mut device = match Device::open(input) {
        Ok(device) => device,
        Err(why) => {
            let _ = heard.send(Heard::Missing(why));
            return;
        }
    };
    let pass_on = |feed| {
        if let Feed::Audio(buffer) = feed {
            // Nobody listens any more once the dictation is cancelled.
            let _ = heard.send(Heard::Audio(buffer));
        }
    };
    while closed.try_recv() == Err(TryRecvError::Empty) {
        if let Some(why) = device.missing() {
            let _ = heard.send(Heard::Missing(why));
            return;
        }
        match device.buffers.recv_timeout(POLL) {
            Ok(feed) => pass_on(feed),
            Err(RecvTimeoutError::Timeout) => {}
            // The source ran out, as a replayed file or stopped meeting does.
            Err(RecvTimeoutError::Disconnected) => return,
        }
    }
    device.close().for_each(pass_on);
}

/// The open microphone, or a tap on the meeting's microphone.
struct Device {
    capture: Option<Box<dyn Capture>>,
    stop_tap: Option<Box<dyn FnOnce() + Send>>,
    buffers: Receiver<Feed>,
    notices: Option<Receiver<Notice>>,
}

impl Device {
    fn open(input: AudioInput) -> Result<Self, String> {
        match input {
            AudioInput::Capture(source) => {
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

impl Drop for Device {
    fn drop(&mut self) {
        self.close().for_each(drop);
    }
}

/// The microphone's loudness over the latest [`LEVEL_EVERY`].
#[derive(Default)]
pub(super) struct Level {
    squares: f32,
    samples: usize,
    since: Option<Instant>,
}

impl Level {
    pub(super) fn add(&mut self, samples: &[f32]) {
        self.squares += samples.iter().map(|s| s * s).sum::<f32>();
        self.samples += samples.len();
        self.since.get_or_insert_with(Instant::now);
    }

    /// The loudness since the last one, once it is time for another.
    pub(super) fn due(&mut self) -> Option<f32> {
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
}
