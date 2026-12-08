//! The optional sounds that mark a recording starting and stopping (#18).
//!
//! Loopback records everything the output plays, Monday's own sounds too
//! (ARCHITECTURE D15), and the microphone hears the speakers. So the shell
//! keeps each chime out of the recording by time: the start chime plays to
//! its end before capture starts, and the stop chime plays once capture has
//! stopped.

use std::thread;
use std::time::{Duration, Instant};

use monday_core::audio::playback;

const RATE: u32 = 48_000;
/// One note's length.
const NOTE: Duration = Duration::from_millis(130);
/// Between the two notes.
const GAP: Duration = Duration::from_millis(30);
/// Silence after the notes. The device plays a little behind what it has
/// been given, so this lets the sound leave the speakers, and the room,
/// before capture starts.
const TAIL: Duration = Duration::from_millis(400);
/// How loud, of full scale. A cue, not an alarm.
const LEVEL: f32 = 0.2;
/// Gives up on a device that stops taking audio.
const TIMEOUT: Duration = Duration::from_secs(3);

/// The pitches, in hertz: E5 and A5.
const LOW: f32 = 659.25;
const HIGH: f32 = 880.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Chime {
    /// Rises.
    Start,
    /// Falls.
    Stop,
}

impl Chime {
    /// Mono samples at [`RATE`], ending in [`TAIL`]'s silence.
    pub fn samples(self) -> Vec<f32> {
        let (first, second) = match self {
            Self::Start => (LOW, HIGH),
            Self::Stop => (HIGH, LOW),
        };
        let mut samples = note(first);
        samples.extend(silence(GAP));
        samples.extend(note(second));
        samples.extend(silence(TAIL));
        samples
    }

    /// Plays on `output` (or the default output) and returns once the device
    /// has taken every sample, tail included.
    pub fn play(self, output: Option<&str>) -> Result<(), String> {
        let playing =
            playback::play(&self.samples(), RATE, 1, output).map_err(|e| e.to_string())?;
        let since = Instant::now();
        while !playing.is_finished() {
            if since.elapsed() > TIMEOUT {
                return Err("the output stopped taking audio".into());
            }
            thread::sleep(Duration::from_millis(10));
        }
        Ok(())
    }
}

fn count(length: Duration) -> usize {
    // Whole samples; the lengths here are a fraction of a second.
    #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let samples = (length.as_secs_f64() * f64::from(RATE)) as usize;
    samples
}

fn silence(length: Duration) -> impl Iterator<Item = f32> {
    std::iter::repeat_n(0.0, count(length))
}

/// A sine with a quick rise and a smooth fall, so it starts and ends without
/// a click.
#[expect(clippy::cast_precision_loss, reason = "sample indices are small")]
fn note(pitch: f32) -> Vec<f32> {
    let samples = count(NOTE);
    let rise = count(Duration::from_millis(8)) as f32;
    (0..samples)
        .map(|i| {
            let t = i as f32 / RATE as f32;
            let left = (samples - i) as f32 / samples as f32;
            let envelope = (i as f32 / rise).min(1.0) * left * left;
            LEVEL * envelope * (std::f32::consts::TAU * pitch * t).sin()
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_chime_is_quiet_short_and_ends_in_silence() {
        for chime in [Chime::Start, Chime::Stop] {
            let samples = chime.samples();
            assert!(samples.iter().all(|s| s.abs() <= LEVEL));
            assert!(samples.len() < RATE as usize, "under a second");
            let tail = &samples[samples.len() - count(TAIL)..];
            assert!(tail.iter().all(|&s| s == 0.0));
            // Starts without a click.
            assert!(samples[0].abs() < 0.001);
        }
        assert_ne!(Chime::Start.samples(), Chime::Stop.samples());
    }
}
