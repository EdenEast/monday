//! Plays audio through an output device with `cpal`: a segment of a
//! meeting's track in the app, or a test file in `monday-cli play`.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SampleFormat, SizedSample};

use super::resample::{Resampler, remix};
use crate::BoxError;

/// Audio playing on a device. Dropping it stops playback.
pub struct Playback {
    _stream: cpal::Stream,
    finished: Arc<AtomicBool>,
}

impl Playback {
    pub fn is_finished(&self) -> bool {
        self.finished.load(Ordering::Relaxed)
    }
}

/// Plays interleaved `samples` on the default output, or the first output
/// whose name contains `device`. The audio is converted to the device's
/// rate and channel count first.
pub fn play(
    samples: &[f32],
    rate: u32,
    channels: u16,
    device: Option<&str>,
) -> Result<Playback, BoxError> {
    let host = cpal::default_host();
    let output = match device {
        Some(name) => host
            .output_devices()?
            .find(|d| d.to_string().contains(name)),
        None => host.default_output_device(),
    }
    .ok_or("no such output device")?;
    let config = output.default_output_config()?;
    let device_channels = usize::from(config.channels());
    let mut converted = Vec::with_capacity(samples.len());
    remix(
        samples,
        usize::from(channels),
        device_channels,
        &mut converted,
    );
    if config.sample_rate() != rate {
        // Resample each channel separately.
        let frames = converted.len() / device_channels;
        let mut per_channel: Vec<Vec<f32>> = Vec::with_capacity(device_channels);
        for channel in 0..device_channels {
            let mono: Vec<f32> = (0..frames)
                .map(|f| converted[f * device_channels + channel])
                .collect();
            let mut resampler = Resampler::new(rate, config.sample_rate());
            let mut out = Vec::new();
            resampler.process(&mono, &mut out);
            resampler.flush(&mut out);
            per_channel.push(out);
        }
        let frames = per_channel.first().map_or(0, Vec::len);
        converted = (0..frames)
            .flat_map(|f| per_channel.iter().map(move |c| c[f]))
            .collect();
    }
    let audio: Arc<[f32]> = converted.into();
    let finished = Arc::new(AtomicBool::new(false));
    let stream = match config.sample_format() {
        SampleFormat::F32 => build::<f32>(&output, &config, audio, finished.clone())?,
        SampleFormat::I16 => build::<i16>(&output, &config, audio, finished.clone())?,
        SampleFormat::I32 => build::<i32>(&output, &config, audio, finished.clone())?,
        other => return Err(format!("output sample format {other} is not supported").into()),
    };
    stream.play()?;
    Ok(Playback {
        _stream: stream,
        finished,
    })
}

fn build<T>(
    device: &cpal::Device,
    config: &cpal::SupportedStreamConfig,
    audio: Arc<[f32]>,
    finished: Arc<AtomicBool>,
) -> Result<cpal::Stream, BoxError>
where
    T: SizedSample + FromSample<f32> + Send + 'static,
{
    let position = AtomicUsize::new(0);
    let stream = device.build_output_stream::<T, _, _>(
        config.config(),
        move |out: &mut [T], _| {
            let start = position.load(Ordering::Relaxed);
            for (i, slot) in out.iter_mut().enumerate() {
                *slot = T::from_sample(audio.get(start + i).copied().unwrap_or(0.0));
            }
            let end = start + out.len();
            position.store(end, Ordering::Relaxed);
            if end >= audio.len() {
                finished.store(true, Ordering::Relaxed);
            }
        },
        |error| log::warn!("playback: {error}"),
        None,
    )?;
    Ok(stream)
}
