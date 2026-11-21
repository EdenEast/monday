//! A streaming windowed-sinc resampler for one channel.
//!
//! Spike S3's offline resampler (Hann window, 16 zero crossings, one
//! precomputed kernel per phase), reworked to take input in pieces of any
//! size. Feeding a signal in pieces gives exactly the output of feeding it
//! at once. The kernel is symmetric, so output sample `n` sits at input time
//! `n / to` with no delay; the price is waiting for `HALF` input samples of
//! look-ahead.

use std::f64::consts::PI;

pub struct Resampler {
    kind: Kind,
}

enum Kind {
    Passthrough,
    Sinc(Box<Sinc>),
}

struct Sinc {
    from: u64,
    to: u64,
    gcd: u64,
    half: i64,
    taps: usize,
    table: Vec<f32>,
    /// Input not yet fully used. `input[0]` is absolute sample `base`.
    input: Vec<f32>,
    base: i64,
    /// Absolute index of the next output sample.
    next: u64,
    /// Input samples received in total.
    received: u64,
}

impl Resampler {
    pub fn new(from_hz: u32, to_hz: u32) -> Self {
        if from_hz == to_hz {
            return Self {
                kind: Kind::Passthrough,
            };
        }
        let gcd = u64::from(gcd(from_hz, to_hz));
        let (from, to) = (u64::from(from_hz), u64::from(to_hz));
        // Cutoff as a fraction of the input Nyquist, below the lower rate.
        #[expect(clippy::cast_precision_loss, reason = "sample rates fit in f64")]
        let fc = (to as f64 / from as f64).min(1.0) * 0.92;
        #[expect(clippy::cast_possible_truncation, reason = "a small tap count")]
        let half = (8.0 / fc).ceil() as i64;
        let phases = usize::try_from(to / gcd).unwrap_or(1);
        let taps = usize::try_from(2 * half).unwrap_or(1);
        let mut table = vec![0f32; phases * taps];
        for phase in 0..phases {
            #[expect(clippy::cast_precision_loss, reason = "small integers")]
            let frac = (phase as u64 * gcd) as f64 / to as f64;
            for (j, d) in (-half + 1..=half).enumerate() {
                #[expect(clippy::cast_precision_loss, reason = "small integers")]
                let u = frac - d as f64;
                #[expect(clippy::cast_precision_loss, reason = "small integers")]
                let window = 0.5 + 0.5 * (PI * u / half as f64).cos();
                #[expect(clippy::cast_possible_truncation, reason = "f32 kernel")]
                let tap = (fc * sinc(fc * u) * window) as f32;
                table[phase * taps + j] = tap;
            }
        }
        Self {
            kind: Kind::Sinc(Box::new(Sinc {
                from,
                to,
                gcd,
                half,
                taps,
                table,
                input: Vec::new(),
                base: 0,
                next: 0,
                received: 0,
            })),
        }
    }

    /// Resamples the next piece of input, appending to `out`.
    pub fn process(&mut self, input: &[f32], out: &mut Vec<f32>) {
        match &mut self.kind {
            Kind::Passthrough => out.extend_from_slice(input),
            Kind::Sinc(sinc) => {
                sinc.input.extend_from_slice(input);
                sinc.received += input.len() as u64;
                sinc.run(out, false);
            }
        }
    }

    /// Ends the stream: emits the output that was waiting for look-ahead.
    /// The total output is `floor(input × to / from)` samples.
    pub fn flush(&mut self, out: &mut Vec<f32>) {
        if let Kind::Sinc(sinc) = &mut self.kind {
            sinc.run(out, true);
        }
    }
}

impl Sinc {
    fn run(&mut self, out: &mut Vec<f32>, end: bool) {
        let available = self.base + i64::try_from(self.input.len()).unwrap_or(i64::MAX);
        loop {
            let n = self.next;
            // Past the end of the signal: done.
            if end && n * self.from >= self.received * self.to {
                break;
            }
            let center = i64::try_from(n * self.from / self.to).unwrap_or(i64::MAX);
            if !end && center + self.half >= available {
                break;
            }
            let phase = usize::try_from((n * self.from % self.to) / self.gcd).unwrap_or(0);
            let kernel = &self.table[phase * self.taps..(phase + 1) * self.taps];
            let lo = center - self.half + 1;
            let mut acc = 0f32;
            for (j, &tap) in kernel.iter().enumerate() {
                let i = lo + i64::try_from(j).unwrap_or(0) - self.base;
                if let Some(&x) = usize::try_from(i).ok().and_then(|i| self.input.get(i)) {
                    acc += x * tap;
                }
            }
            out.push(acc);
            self.next += 1;
        }
        // Drop input that no later output sample can reach.
        let center = i64::try_from(self.next * self.from / self.to).unwrap_or(i64::MAX);
        let keep_from = center - self.half + 1;
        let drop = usize::try_from(keep_from - self.base)
            .unwrap_or(0)
            .min(self.input.len());
        self.input.drain(..drop);
        self.base += i64::try_from(drop).unwrap_or(0);
    }
}

fn sinc(x: f64) -> f64 {
    if x.abs() < 1e-12 {
        1.0
    } else {
        (PI * x).sin() / (PI * x)
    }
}

fn gcd(a: u32, b: u32) -> u32 {
    if b == 0 { a } else { gcd(b, a % b) }
}

/// Averages interleaved frames down to one channel, appending to `out`.
pub fn downmix(interleaved: &[f32], channels: usize, out: &mut Vec<f32>) {
    if channels <= 1 {
        out.extend_from_slice(interleaved);
        return;
    }
    #[expect(clippy::cast_precision_loss, reason = "a channel count")]
    let scale = 1.0 / channels as f32;
    out.extend(
        interleaved
            .chunks_exact(channels)
            .map(|frame| frame.iter().sum::<f32>() * scale),
    );
}

/// Converts interleaved frames from `from` channels to `to`. Anything to
/// mono averages; mono to more duplicates; otherwise channels are kept in
/// order, extra input channels dropped and extra output channels silent.
pub fn remix(interleaved: &[f32], from: usize, to: usize, out: &mut Vec<f32>) {
    match (from, to) {
        (from, to) if from == to => out.extend_from_slice(interleaved),
        (_, 1) => downmix(interleaved, from, out),
        (1, to) => out.extend(interleaved.iter().flat_map(|&s| std::iter::repeat_n(s, to))),
        (from, to) => out.extend(
            interleaved
                .chunks_exact(from)
                .flat_map(|frame| (0..to).map(move |c| frame.get(c).copied().unwrap_or(0.0))),
        ),
    }
}

#[cfg(test)]
#[allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap,
    reason = "test signal arithmetic on small numbers"
)]
mod tests {
    use super::*;

    fn tone(rate: u32, seconds: f64, freq: f64) -> Vec<f32> {
        let n = (f64::from(rate) * seconds) as usize;
        (0..n)
            .map(|i| ((2.0 * PI * freq * i as f64 / f64::from(rate)).sin() * 0.5) as f32)
            .collect()
    }

    fn run(resampler: &mut Resampler, input: &[f32], piece: usize) -> Vec<f32> {
        let mut out = Vec::new();
        for chunk in input.chunks(piece) {
            resampler.process(chunk, &mut out);
        }
        resampler.flush(&mut out);
        out
    }

    fn rms(x: &[f32]) -> f32 {
        (x.iter().map(|s| s * s).sum::<f32>() / x.len() as f32).sqrt()
    }

    #[test]
    fn keeps_a_tone_and_its_length() {
        let input = tone(48_000, 1.0, 440.0);
        let out = run(&mut Resampler::new(48_000, 16_000), &input, 480);
        assert_eq!(out.len(), 16_000);
        let level = rms(&out[1_000..15_000]);
        assert!((level - 0.5 / 2f32.sqrt()).abs() < 0.01, "rms {level}");
    }

    #[test]
    fn handles_rates_with_no_simple_ratio() {
        let input = tone(44_100, 1.0, 1_000.0);
        let out = run(&mut Resampler::new(44_100, 48_000), &input, 441);
        assert_eq!(out.len(), 48_000);
        let reference = tone(48_000, 1.0, 1_000.0);
        let error = out[2_000..46_000]
            .iter()
            .zip(&reference[2_000..46_000])
            .map(|(a, b)| (a - b).abs())
            .fold(0f32, f32::max);
        assert!(error < 0.02, "max error {error}");
    }

    #[test]
    fn removes_content_above_the_new_nyquist() {
        // Speech up to 3 kHz passes; 10 kHz would alias at 16 kHz.
        let pass = run(
            &mut Resampler::new(48_000, 16_000),
            &tone(48_000, 0.5, 3_000.0),
            480,
        );
        let stop = run(
            &mut Resampler::new(48_000, 16_000),
            &tone(48_000, 0.5, 10_000.0),
            480,
        );
        assert!(rms(&pass[500..7_500]) > 0.3);
        assert!(rms(&stop[500..7_500]) < 0.01, "{}", rms(&stop[500..7_500]));
    }

    #[test]
    fn pieces_of_any_size_give_the_same_output() {
        let input = tone(48_000, 0.3, 300.0);
        let whole = run(&mut Resampler::new(48_000, 16_000), &input, input.len());
        for piece in [1, 7, 480, 1_000] {
            let pieces = run(&mut Resampler::new(48_000, 16_000), &input, piece);
            assert_eq!(pieces, whole, "piece size {piece}");
        }
    }

    #[test]
    fn equal_rates_pass_through() {
        let input = tone(16_000, 0.1, 300.0);
        assert_eq!(run(&mut Resampler::new(16_000, 16_000), &input, 33), input);
    }

    #[test]
    fn remix_and_downmix() {
        let stereo = [1.0, 0.0, 0.5, 0.5];
        let mut out = Vec::new();
        downmix(&stereo, 2, &mut out);
        assert_eq!(out, [0.5, 0.5]);
        out.clear();
        remix(&[1.0, 2.0], 1, 2, &mut out);
        assert_eq!(out, [1.0, 1.0, 2.0, 2.0]);
        out.clear();
        remix(&[1.0, 2.0, 3.0, 4.0, 5.0, 6.0], 3, 2, &mut out);
        assert_eq!(out, [1.0, 2.0, 4.0, 5.0]);
        out.clear();
        remix(&[1.0, 2.0, 3.0, 4.0], 2, 4, &mut out);
        assert_eq!(out, [1.0, 2.0, 0.0, 0.0, 3.0, 4.0, 0.0, 0.0]);
    }
}
