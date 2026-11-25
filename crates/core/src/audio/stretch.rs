//! Faster and slower speech at its own pitch, for listening to a meeting.
//!
//! WSOLA (waveform-similarity overlap-add): the output is built from
//! overlapping pieces of the input, spaced `speed` times further apart there
//! than in the output. Each piece is moved by up to [`SEEK`] to where it best
//! continues the piece before it, so voices neither warble nor change pitch.
//! Feeding a signal in pieces of any size gives the same output.

use std::f32::consts::PI;

/// Frames from one output piece to the next: 20 ms at 48 kHz. A piece is two
/// hops long, which holds at least two periods of the lowest voice.
const HOP: usize = 960;
/// How far a piece may move either way to fit: 10 ms.
const SEEK: usize = 480;
/// Only every few samples are compared: enough for the pitch of speech.
const STRIDE: usize = 4;

/// Stretches interleaved 48 kHz stereo.
pub struct Stretch {
    /// Input frames per output frame.
    speed: f64,
    /// Input not yet fully used. `input[0]` is absolute frame `base`.
    input: Vec<[f32; 2]>,
    base: usize,
    /// Pieces added so far.
    pieces: usize,
    /// Where in the input the last piece would carry on.
    follow: usize,
    /// The last piece's second half, faded out, to add to the next.
    tail: Vec<[f32; 2]>,
}

impl Stretch {
    /// Panics unless `speed` is positive.
    pub fn new(speed: f64) -> Self {
        assert!(speed > 0.0, "speed {speed}");
        Self {
            speed,
            input: Vec::new(),
            base: 0,
            pieces: 0,
            follow: 0,
            tail: vec![[0.0; 2]; HOP],
        }
    }

    /// Stretches the next piece of input, appending to `out`.
    pub fn process(&mut self, interleaved: &[f32], out: &mut Vec<f32>) {
        #[expect(clippy::float_cmp, reason = "exactly normal speed, not a result")]
        if self.speed == 1.0 {
            out.extend_from_slice(interleaved);
            return;
        }
        let (frames, _) = interleaved.as_chunks::<2>();
        self.input.extend_from_slice(frames);
        while self.base + self.input.len() >= self.needed() {
            self.add_piece(out);
        }
    }

    /// Ends the stream: emits what was waiting for look-ahead.
    pub fn flush(&mut self, out: &mut Vec<f32>) {
        let end = self.base + self.input.len();
        while self.nominal() < end {
            let needed = self.needed() - self.base;
            if self.input.len() < needed {
                self.input.resize(needed, [0.0; 2]);
            }
            self.add_piece(out);
        }
    }

    /// Where in the input the next piece belongs, before it moves to fit.
    #[expect(
        clippy::cast_precision_loss,
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "frame counts of recordings fit in f64"
    )]
    fn nominal(&self) -> usize {
        ((self.pieces * HOP) as f64 * self.speed) as usize
    }

    /// Where the input must reach before the next piece can be added.
    fn needed(&self) -> usize {
        self.nominal().max(self.follow) + SEEK + 2 * HOP
    }

    fn add_piece(&mut self, out: &mut Vec<f32>) {
        let start = self.best_start();
        let piece = &self.input[start - self.base..][..2 * HOP];
        for (i, (old, new)) in self.tail.iter().zip(piece).enumerate() {
            // The two fades add up to 1. There is nothing to fade from at
            // the start.
            let gain = if self.pieces == 0 { 1.0 } else { fade_in(i) };
            out.extend([old[0] + new[0] * gain, old[1] + new[1] * gain]);
        }
        for (i, (old, new)) in self.tail.iter_mut().zip(&piece[HOP..]).enumerate() {
            *old = new.map(|s| s * (1.0 - fade_in(i)));
        }
        self.pieces += 1;
        self.follow = start + HOP;
        let keep_from = self.nominal().saturating_sub(SEEK).min(self.follow);
        let used = keep_from.saturating_sub(self.base);
        self.input.drain(..used);
        self.base += used;
    }

    /// The start near the nominal one whose audio is most like what followed
    /// the last piece, by normalised cross-correlation.
    fn best_start(&self) -> usize {
        let nominal = self.nominal();
        if self.pieces == 0 {
            return nominal;
        }
        let mono = |at: usize| {
            let [left, right] = self.input[at - self.base];
            left + right
        };
        // Silence is like nothing, and stays where it belongs.
        let mut best = (0.0, nominal);
        for start in nominal.saturating_sub(SEEK).max(self.base)..=nominal + SEEK {
            let (mut product, mut energy) = (0.0f32, 1e-9f32);
            for i in (0..HOP).step_by(STRIDE) {
                let s = mono(start + i);
                product += s * mono(self.follow + i);
                energy += s * s;
            }
            let likeness = product / energy.sqrt();
            if likeness > best.0 {
                best = (likeness, start);
            }
        }
        best.1
    }
}

fn fade_in(frame: usize) -> f32 {
    #[expect(clippy::cast_precision_loss, reason = "less than HOP")]
    let x = frame as f32 / HOP as f32;
    0.5 - 0.5 * (PI * x).cos()
}

#[cfg(test)]
#[allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "test signal arithmetic on small numbers"
)]
mod tests {
    use super::*;

    const RATE: usize = 48_000;

    /// A tone, at half the level on the right.
    fn tone(seconds: f64, hz: f64) -> Vec<f32> {
        (0..(seconds * RATE as f64) as usize)
            .flat_map(|i| {
                let s = (2.0 * std::f64::consts::PI * hz * i as f64 / RATE as f64).sin() as f32;
                [s * 0.5, s * 0.25]
            })
            .collect()
    }

    fn stretch(input: &[f32], speed: f64, piece: usize) -> Vec<f32> {
        let mut stretch = Stretch::new(speed);
        let mut out = Vec::new();
        for piece in input.chunks(piece) {
            stretch.process(piece, &mut out);
        }
        stretch.flush(&mut out);
        out
    }

    fn seconds(stereo: &[f32]) -> f64 {
        stereo.len() as f64 / 2.0 / RATE as f64
    }

    #[test]
    fn a_voice_gets_shorter_or_longer_but_keeps_its_pitch_and_level() {
        let input = tone(3.0, 220.0);
        for speed in [0.75, 1.0, 1.25, 1.5, 2.0] {
            let out = stretch(&input, speed, 4_096);
            let length = seconds(&out);
            assert!((length - 3.0 / speed).abs() < 0.05, "{speed}: {length} s");
            // The middle, away from where the tone starts and stops.
            let quarter = out.len() / 8 * 2;
            let middle = &out[quarter..3 * quarter];
            for (channel, level) in [(0, 0.5f32), (1, 0.25)] {
                let heard: Vec<f32> = middle.iter().skip(channel).step_by(2).copied().collect();
                let rises = heard.windows(2).filter(|w| w[0] < 0.0 && w[1] >= 0.0);
                let hz = rises.count() as f64 / seconds(middle);
                assert!((hz - 220.0).abs() < 4.0, "{speed}: {hz} Hz");
                let power = heard.iter().map(|s| s * s).sum::<f32>() / heard.len() as f32;
                let rms = power.sqrt();
                let expected = level / 2f32.sqrt();
                assert!((rms - expected).abs() < expected * 0.05, "{speed}: {rms}");
            }
        }
    }

    #[test]
    fn a_sound_keeps_its_place_in_the_meeting() {
        // A beep after 2 s of silence is heard after 2 s / speed.
        for speed in [0.75, 1.5, 2.0] {
            let mut input = vec![0.0; 2 * RATE * 2];
            input.extend(tone(1.0, 300.0));
            let out = stretch(&input, speed, 1_000);
            let first = out.iter().position(|s| s.abs() > 0.1).unwrap();
            let heard = seconds(&out[..first]);
            assert!((heard - 2.0 / speed).abs() < 0.04, "{speed}: {heard} s");
        }
    }

    #[test]
    fn the_size_of_the_pieces_does_not_matter() {
        let input = tone(1.0, 180.0);
        let whole = stretch(&input, 1.5, input.len());
        assert!(!whole.is_empty());
        assert_eq!(stretch(&input, 1.5, 2), whole);
    }
}
