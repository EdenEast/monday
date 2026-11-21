//! Audio capture seam (D2, D15). No implementation yet.
//!
//! The first implementation uses `cpal`: the mic as an input device, and system
//! audio by opening the output device as an input (WASAPI loopback). See D15
//! for the rules learned in spike S2, such as filling loopback silence.

use std::num::{NonZeroU16, NonZeroU32};
use std::sync::mpsc::SyncSender;
use std::time::Duration;

use crate::BoxError;
use crate::meeting::Source;

/// A block of device-rate samples from one track.
#[derive(Debug, Clone, PartialEq)]
pub struct Buffer {
    pub source: Source,
    /// When the first sample was captured, as an offset on the meeting clock.
    pub at: Duration,
    pub sample_rate_hz: NonZeroU32,
    pub channels: NonZeroU16,
    /// Interleaved samples.
    pub samples: Vec<f32>,
}

/// Captures one track. Capture stops when the value is dropped.
pub trait Capture {
    /// Starts delivering buffers to `sink`.
    ///
    /// The audio callback must never block (D12), so implementations send with
    /// `try_send` and report an overflow instead of waiting.
    fn start(&mut self, sink: SyncSender<Buffer>) -> Result<(), BoxError>;
}
