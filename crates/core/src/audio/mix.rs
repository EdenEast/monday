//! A meeting's tracks as one, so both sides of a call are heard together.

use std::io;
use std::path::Path;
use std::time::Duration;

use super::opus_file::Reader;
use super::resample::remix;

/// Samples in a block: 100 ms of 48 kHz stereo.
const BLOCK: usize = 9_600;

/// Reads tracks from the same point on the meeting clock and adds them up, as
/// interleaved 48 kHz stereo. A track that ends first is silent from there.
pub struct Mix {
    tracks: Vec<Track>,
    remaining: usize,
}

struct Track {
    reader: Reader,
    /// Stereo, decoded and not yet mixed.
    pending: Vec<f32>,
}

impl Mix {
    pub fn open<P: AsRef<Path>>(paths: &[P], from: Duration) -> io::Result<Self> {
        let tracks = paths
            .iter()
            .map(|path| {
                Ok(Track {
                    reader: Reader::open(path.as_ref(), from)?,
                    pending: Vec::new(),
                })
            })
            .collect::<io::Result<_>>()?;
        Ok(Self {
            tracks,
            remaining: usize::MAX,
        })
    }

    /// Ends this mix after `duration`, measured in the original audio.
    #[must_use]
    pub fn take(mut self, duration: Duration) -> Self {
        let frames = duration.as_nanos() * 48_000 / 1_000_000_000;
        self.remaining = usize::try_from(frames)
            .unwrap_or(usize::MAX / 2)
            .saturating_mul(2);
        self
    }

    /// The next 100 ms, or less at the end. `None` once every track has ended.
    pub fn next_block(&mut self) -> Option<Vec<f32>> {
        if self.remaining == 0 {
            return None;
        }
        let mut block = Vec::with_capacity(BLOCK);
        for track in &mut self.tracks {
            let channels = usize::from(track.reader.channels());
            while track.pending.len() < BLOCK
                && let Some(samples) = track.reader.next_samples()
            {
                remix(samples, channels, 2, &mut track.pending);
            }
            let ready = track.pending.len().min(BLOCK);
            if block.len() < ready {
                block.resize(ready, 0.0);
            }
            for (sum, sample) in block.iter_mut().zip(track.pending.drain(..ready)) {
                *sum += sample;
            }
        }
        for sample in &mut block {
            *sample = sample.clamp(-1.0, 1.0);
        }
        block.truncate(self.remaining);
        self.remaining -= block.len();
        (!block.is_empty()).then_some(block)
    }
}

#[cfg(test)]
#[allow(
    clippy::cast_precision_loss,
    reason = "test signal arithmetic on small numbers"
)]
mod tests {
    use std::path::PathBuf;

    use super::*;
    use crate::audio::opus_file::OpusWriter;

    const SECOND: usize = 48_000;

    /// A track with a tone in one second of it, and silence around that.
    fn track(dir: &Path, channels: u16, seconds: usize, loud: usize) -> PathBuf {
        let path = dir.join(format!("{channels}.opus"));
        let mut writer = OpusWriter::create(&path, channels).unwrap();
        for i in 0..seconds * SECOND {
            let s = if i / SECOND == loud {
                (i as f32 * 0.05).sin() * 0.5
            } else {
                0.0
            };
            writer.write(&vec![s; usize::from(channels)]).unwrap();
        }
        writer.finish().unwrap();
        path
    }

    fn mixed(paths: &[PathBuf], from_ms: u64) -> Vec<f32> {
        let mut mix = Mix::open(paths, Duration::from_millis(from_ms)).unwrap();
        std::iter::from_fn(|| mix.next_block()).flatten().collect()
    }

    /// Whether the tone is heard in the middle of each second.
    fn heard(mixed: &[f32]) -> Vec<bool> {
        mixed
            .chunks(SECOND * 2)
            .map(|second| {
                let middle = &second[second.len() / 4..second.len() * 3 / 4];
                middle.iter().any(|s| s.abs() > 0.2)
            })
            .collect()
    }

    #[test]
    fn a_clip_stops_at_its_boundary_even_between_blocks() {
        let dir = tempfile::tempdir().unwrap();
        let paths = [track(dir.path(), 1, 2, 1)];
        let mut clip = Mix::open(&paths, Duration::from_secs(1))
            .unwrap()
            .take(Duration::from_millis(150));
        let samples: Vec<_> = std::iter::from_fn(|| clip.next_block()).flatten().collect();
        assert_eq!(samples.len(), 14_400);
        assert!(samples.iter().any(|s| s.abs() > 0.2));
        assert!(clip.next_block().is_none());
        let mut empty = Mix::open(&paths, Duration::ZERO)
            .unwrap()
            .take(Duration::ZERO);
        assert!(empty.next_block().is_none());
    }

    #[test]
    fn both_tracks_are_heard_to_the_end_of_the_longer_one() {
        let dir = tempfile::tempdir().unwrap();
        // The microphone ends before the computer's audio.
        let paths = [track(dir.path(), 1, 2, 1), track(dir.path(), 2, 4, 3)];
        let all = mixed(&paths, 0);
        assert_eq!(all.len(), 4 * SECOND * 2);
        assert_eq!(heard(&all), [false, true, false, true]);
        assert_eq!(heard(&mixed(&paths, 1_000)), [true, false, true]);
        assert_eq!(heard(&mixed(&paths, 3_000)), [true]);
        assert!(mixed(&paths, 4_000).is_empty());
    }
}
