//! Plays audio through an output device with `cpal`: a meeting's tracks or
//! one of its segments in the app, or a test file in `monday-cli play`.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, SyncSender, TryRecvError, sync_channel};
use std::thread;
use std::time::Duration;

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SampleFormat, SizedSample};

use super::mix::Mix;
use super::opus_file;
use super::resample::{Resampler, remix};
use super::stretch::Stretch;
use crate::BoxError;

/// Blocks of a meeting decoded ahead of the device: half a second at normal
/// speed.
const QUEUE: usize = 5;

/// Audio playing on a device. Dropping it stops playback.
pub struct Playback {
    _stream: cpal::Stream,
    finished: Arc<AtomicBool>,
    /// Samples given to the device.
    played: Arc<AtomicU64>,
    /// The audio that one second of samples holds, in seconds.
    speed: f64,
    samples_per_second: f64,
}

impl Playback {
    pub fn is_finished(&self) -> bool {
        self.finished.load(Ordering::Relaxed)
    }

    /// How much of the audio has been played.
    pub fn played(&self) -> Duration {
        #[expect(clippy::cast_precision_loss, reason = "sample counts fit in f64")]
        let samples = self.played.load(Ordering::Relaxed) as f64;
        Duration::from_secs_f64(samples / self.samples_per_second * self.speed)
    }
}

/// Plays interleaved `samples` on the default output, or the output named
/// `device` (see [`crate::capture::cpal::find`]).
pub fn play(
    samples: &[f32],
    rate: u32,
    channels: u16,
    device: Option<&str>,
) -> Result<Playback, BoxError> {
    let output = Output::find(device)?;
    let mut converter = output.converter(channels, rate);
    let mut audio = Vec::new();
    converter.process(samples, &mut audio);
    converter.flush(&mut audio);
    let (queue, blocks) = sync_channel(1);
    queue.send(audio)?;
    drop(queue);
    output.start(blocks, 1.0)
}

/// Plays a meeting's tracks to their end, decoding a little ahead of the
/// device, `speed` times as fast as they were recorded and at the same pitch.
pub fn play_mix(mix: Mix, speed: f64, device: Option<&str>) -> Result<Playback, BoxError> {
    let output = Output::find(device)?;
    let converter = output.converter(2, opus_file::RATE);
    let (queue, blocks) = sync_channel(QUEUE);
    // Ends once the stream, and so the other end of the queue, is dropped.
    thread::Builder::new()
        .name("playback-decode".into())
        .spawn(move || feed(mix, Stretch::new(speed), converter, &queue))?;
    output.start(blocks, speed)
}

fn feed(
    mut mix: Mix,
    mut stretch: Stretch,
    mut converter: Converter,
    queue: &SyncSender<Vec<f32>>,
) {
    let mut stretched = Vec::new();
    while let Some(block) = mix.next_block() {
        stretched.clear();
        stretch.process(&block, &mut stretched);
        let mut out = Vec::new();
        converter.process(&stretched, &mut out);
        if queue.send(out).is_err() {
            return;
        }
    }
    stretched.clear();
    stretch.flush(&mut stretched);
    let mut out = Vec::new();
    converter.process(&stretched, &mut out);
    converter.flush(&mut out);
    // Playback may have stopped meanwhile.
    let _ = queue.send(out);
}

/// Turns interleaved audio into a device's channels and rate.
struct Converter {
    channels: usize,
    /// One per device channel.
    resamplers: Vec<Resampler>,
}

impl Converter {
    fn process(&mut self, samples: &[f32], out: &mut Vec<f32>) {
        let width = self.resamplers.len();
        let mut remixed = Vec::with_capacity(samples.len() / self.channels * width);
        remix(samples, self.channels, width, &mut remixed);
        let mut channel = Vec::with_capacity(remixed.len() / width);
        self.resample(out, |index, resampler, resampled| {
            channel.clear();
            channel.extend(remixed.iter().skip(index).step_by(width));
            resampler.process(&channel, resampled);
        });
    }

    /// Ends the audio: emits what the resamplers hold back.
    fn flush(&mut self, out: &mut Vec<f32>) {
        self.resample(out, |_, resampler, resampled| resampler.flush(resampled));
    }

    /// Runs `f` on each channel and interleaves what it gives.
    fn resample(
        &mut self,
        out: &mut Vec<f32>,
        mut f: impl FnMut(usize, &mut Resampler, &mut Vec<f32>),
    ) {
        let per_channel: Vec<Vec<f32>> = self
            .resamplers
            .iter_mut()
            .enumerate()
            .map(|(index, resampler)| {
                let mut resampled = Vec::new();
                f(index, resampler, &mut resampled);
                resampled
            })
            .collect();
        let frames = per_channel.first().map_or(0, Vec::len);
        out.extend((0..frames).flat_map(|f| per_channel.iter().map(move |c| c[f])));
    }
}

/// An output device and how it wants its audio.
struct Output {
    device: cpal::Device,
    config: cpal::SupportedStreamConfig,
}

impl Output {
    fn find(name: Option<&str>) -> Result<Self, BoxError> {
        let host = cpal::default_host();
        let device = match name {
            Some(name) => crate::capture::cpal::find(&host, true, name)?,
            None => host.default_output_device(),
        }
        .ok_or("no such output device")?;
        let config = device.default_output_config()?;
        Ok(Self { device, config })
    }

    fn converter(&self, channels: u16, rate: u32) -> Converter {
        Converter {
            channels: usize::from(channels),
            resamplers: (0..self.config.channels())
                .map(|_| Resampler::new(rate, self.config.sample_rate()))
                .collect(),
        }
    }

    /// Plays blocks of converted audio until their sender is dropped.
    fn start(self, blocks: Receiver<Vec<f32>>, speed: f64) -> Result<Playback, BoxError> {
        let finished = Arc::new(AtomicBool::new(false));
        let played = Arc::new(AtomicU64::new(0));
        let source = Source {
            blocks,
            block: Vec::new(),
            used: 0,
            finished: finished.clone(),
            played: played.clone(),
        };
        let stream = match self.config.sample_format() {
            SampleFormat::F32 => self.build::<f32>(source)?,
            SampleFormat::I16 => self.build::<i16>(source)?,
            SampleFormat::I32 => self.build::<i32>(source)?,
            other => return Err(format!("output sample format {other} is not supported").into()),
        };
        stream.play()?;
        Ok(Playback {
            _stream: stream,
            finished,
            played,
            speed,
            samples_per_second: f64::from(self.config.sample_rate())
                * f64::from(self.config.channels()),
        })
    }

    fn build<T>(&self, mut source: Source) -> Result<cpal::Stream, BoxError>
    where
        T: SizedSample + FromSample<f32> + Send + 'static,
    {
        Ok(self.device.build_output_stream::<T, _, _>(
            self.config.config(),
            move |out: &mut [T], _| source.fill(out),
            |error| log::warn!("playback: {error}"),
            None,
        )?)
    }
}

/// What the device callback plays from.
struct Source {
    blocks: Receiver<Vec<f32>>,
    block: Vec<f32>,
    /// How much of `block` has been played.
    used: usize,
    finished: Arc<AtomicBool>,
    played: Arc<AtomicU64>,
}

impl Source {
    /// Fills the device's buffer, with silence if the next block is late.
    fn fill<T: SizedSample + FromSample<f32>>(&mut self, out: &mut [T]) {
        let mut filled = 0;
        while filled < out.len() {
            if self.used == self.block.len() {
                match self.blocks.try_recv() {
                    Ok(block) => (self.block, self.used) = (block, 0),
                    Err(error) => {
                        if error == TryRecvError::Disconnected {
                            self.finished.store(true, Ordering::Relaxed);
                        }
                        break;
                    }
                }
            }
            let ready = &self.block[self.used..];
            let count = ready.len().min(out.len() - filled);
            for (slot, &sample) in out[filled..].iter_mut().zip(ready) {
                *slot = T::from_sample(sample);
            }
            self.used += count;
            filled += count;
        }
        out[filled..].fill_with(|| T::from_sample(0.0));
        self.played.fetch_add(filled as u64, Ordering::Relaxed);
    }
}

#[cfg(test)]
#[allow(clippy::float_cmp, reason = "samples are copied, not computed")]
mod tests {
    use super::*;

    #[test]
    fn late_blocks_are_silence_and_only_real_audio_counts_as_played() {
        let (queue, blocks) = sync_channel(2);
        let finished = Arc::new(AtomicBool::new(false));
        let played = Arc::new(AtomicU64::new(0));
        let mut source = Source {
            blocks,
            block: Vec::new(),
            used: 0,
            finished: finished.clone(),
            played: played.clone(),
        };
        let mut device = [9.0f32; 4];
        source.fill(&mut device);
        assert_eq!(device, [0.0; 4]);
        assert_eq!(played.load(Ordering::Relaxed), 0);

        // Audio runs on across blocks and device buffers of other sizes.
        queue.send(vec![0.1, 0.2, 0.3]).unwrap();
        queue.send(vec![0.4, 0.5, 0.6]).unwrap();
        source.fill(&mut device);
        assert_eq!(device, [0.1, 0.2, 0.3, 0.4]);
        source.fill(&mut device);
        assert_eq!(device, [0.5, 0.6, 0.0, 0.0]);
        assert_eq!(played.load(Ordering::Relaxed), 6);
        assert!(!finished.load(Ordering::Relaxed));

        drop(queue);
        source.fill(&mut device);
        assert!(finished.load(Ordering::Relaxed));
    }

    #[test]
    fn audio_is_converted_to_the_devices_channels_and_rate_in_pieces() {
        let mut converter = Converter {
            channels: 1,
            resamplers: (0..2).map(|_| Resampler::new(48_000, 24_000)).collect(),
        };
        let mut out = Vec::new();
        for _ in 0..10 {
            converter.process(&[0.5; 480], &mut out);
        }
        converter.flush(&mut out);
        assert_eq!(out.len(), 2_400 * 2);
        let middle = &out[1_000..3_000];
        assert!(middle.iter().all(|s| (s - 0.5).abs() < 0.01));
    }
}
