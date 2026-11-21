//! Reading WAV files, for `monday-cli transcribe` and file replay.

use std::io;
use std::path::Path;

use super::resample::{Resampler, downmix};

/// A WAV file's audio as interleaved f32 samples.
#[derive(Debug, Clone, PartialEq)]
pub struct Wav {
    pub sample_rate: u32,
    pub channels: u16,
    pub samples: Vec<f32>,
}

impl Wav {
    /// Reads PCM (8–32 bit) or float WAV.
    pub fn read(path: &Path) -> io::Result<Self> {
        let mut reader = hound::WavReader::open(path).map_err(io::Error::other)?;
        let spec = reader.spec();
        let samples = match spec.sample_format {
            hound::SampleFormat::Float => reader
                .samples::<f32>()
                .collect::<Result<Vec<_>, _>>()
                .map_err(io::Error::other)?,
            hound::SampleFormat::Int => {
                #[expect(clippy::cast_precision_loss, reason = "a power of two")]
                let scale = (1u64 << (spec.bits_per_sample - 1)) as f32;
                reader
                    .samples::<i32>()
                    .map(|s| {
                        #[expect(clippy::cast_precision_loss, reason = "audio samples")]
                        s.map(|s| s as f32 / scale)
                    })
                    .collect::<Result<Vec<_>, _>>()
                    .map_err(io::Error::other)?
            }
        };
        Ok(Self {
            sample_rate: spec.sample_rate,
            channels: spec.channels,
            samples,
        })
    }

    /// Mixed down to mono and resampled to `rate`.
    pub fn mono(&self, rate: u32) -> Vec<f32> {
        let mut mono = Vec::with_capacity(self.samples.len() / usize::from(self.channels));
        downmix(&self.samples, usize::from(self.channels), &mut mono);
        let mut resampler = Resampler::new(self.sample_rate, rate);
        let mut out = Vec::with_capacity(mono.len());
        resampler.process(&mono, &mut out);
        resampler.flush(&mut out);
        out
    }
}
