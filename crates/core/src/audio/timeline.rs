//! Places captured buffers on the meeting clock, filling gaps with silence
//! (D15, rules from spike S2).
//!
//! - Within a run of audio, the sample count is trusted. Timestamps jitter
//!   by about ±1 ms, so they are only used at a discontinuity: the first
//!   buffer, or one that starts more than [`DISCONTINUITY`] after the
//!   previous buffer's end. There the track is padded with silence up to
//!   the buffer's position. This also keeps clock drift from ever inserting
//!   silence in the middle of speech.
//! - Loopback sends nothing while nothing plays. So that live transcription
//!   is not held up, [`Timeline::tick`] fills silence up to "now" minus a
//!   margin once no buffer has arrived for [`IDLE`].
//! - Samples are never dropped. When playback stops, WASAPI holds back the
//!   last ~30 ms and sends it when the next sound starts. By then the timer
//!   has filled past it, so that tail lands just before the next sound
//!   rather than at its true place. That costs a few tens of milliseconds
//!   of placement, never audio.

use std::time::Duration;

/// A buffer starting this much after the previous one's end is a gap.
/// Measured jitter is under 1 ms, so this never fires on jitter.
pub const DISCONTINUITY: Duration = Duration::from_millis(5);
/// No buffer for this long means the stream is idle (loopback silence).
pub const IDLE: Duration = Duration::from_millis(100);
/// The timer fills up to this long before now. Loopback timestamps are
/// presentation times, 18–40 ms after the callback runs, so a new sound
/// always lands after the filled part.
pub const FILL_MARGIN: Duration = Duration::from_millis(50);

/// One track's position on the meeting clock, in frames at `rate`.
#[derive(Debug, Clone)]
pub struct Timeline {
    rate: u32,
    /// Frames placed so far, silence included.
    written: u64,
    /// Meeting time just after the previous buffer's last frame.
    prev_end: Option<Duration>,
    /// Meeting time when the previous buffer arrived.
    last_arrival: Duration,
}

impl Timeline {
    pub fn new(rate: u32) -> Self {
        Self {
            rate,
            written: 0,
            prev_end: None,
            last_arrival: Duration::ZERO,
        }
    }

    pub fn written(&self) -> u64 {
        self.written
    }

    /// The meeting time of the next frame.
    pub fn position(&self) -> Duration {
        frames_to_duration(self.written, self.rate)
    }

    /// Places a buffer of `frames` frames captured at `at`, arriving at
    /// `now`. Returns how many frames of silence to write before it.
    pub fn place(&mut self, at: Duration, frames: u64, now: Duration) -> u64 {
        let gap = self.prev_end.is_none_or(|end| at > end + DISCONTINUITY);
        let silence = if gap {
            self.frame_at(at).saturating_sub(self.written)
        } else {
            0
        };
        self.written += silence + frames;
        self.prev_end = Some(at + frames_to_duration(frames, self.rate));
        self.last_arrival = now;
        silence
    }

    /// Called regularly. If the stream has been idle, returns the frames of
    /// silence that bring the track up to `now` minus [`FILL_MARGIN`].
    pub fn tick(&mut self, now: Duration) -> u64 {
        if now.saturating_sub(self.last_arrival) < IDLE {
            return 0;
        }
        self.fill_to(now.saturating_sub(FILL_MARGIN))
    }

    /// At the end of a recording, or when it pauses: the silence that makes
    /// the track reach `end`, so both tracks are as long as the meeting.
    pub fn finish(&mut self, end: Duration) -> u64 {
        self.fill_to(end)
    }

    fn fill_to(&mut self, until: Duration) -> u64 {
        let silence = self.frame_at(until).saturating_sub(self.written);
        self.written += silence;
        silence
    }

    fn frame_at(&self, at: Duration) -> u64 {
        let frames = at.as_nanos() * u128::from(self.rate) / 1_000_000_000;
        u64::try_from(frames).unwrap_or(u64::MAX)
    }
}

pub fn frames_to_duration(frames: u64, rate: u32) -> Duration {
    let nanos = u128::from(frames) * 1_000_000_000 / u128::from(rate);
    Duration::from_nanos(u64::try_from(nanos).unwrap_or(u64::MAX))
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

    const RATE: u32 = 48_000;

    fn ms(ms: u64) -> Duration {
        Duration::from_millis(ms)
    }

    /// 10 ms buffers, like WASAPI.
    const BUFFER: u64 = 480;

    #[test]
    fn first_buffer_is_placed_at_its_timestamp() {
        let mut timeline = Timeline::new(RATE);
        assert_eq!(timeline.place(ms(250), BUFFER, ms(260)), 12_000);
        assert_eq!(timeline.position(), ms(260));
    }

    #[test]
    fn contiguous_buffers_trust_the_sample_count_despite_jitter() {
        let mut timeline = Timeline::new(RATE);
        timeline.place(ms(0), BUFFER, ms(0));
        // Timestamps wobble by up to a millisecond either way.
        for (i, wobble) in [1i64, -1, 0, 1, -1].into_iter().enumerate() {
            let nominal = (i as i64 + 1) * 10;
            let at = ms(u64::try_from(nominal + wobble).unwrap());
            assert_eq!(timeline.place(at, BUFFER, at), 0);
        }
        assert_eq!(timeline.written(), 6 * BUFFER);
    }

    #[test]
    fn a_gap_is_filled_up_to_the_next_buffer() {
        let mut timeline = Timeline::new(RATE);
        timeline.place(ms(0), BUFFER, ms(0));
        // Nothing for 3 s (nothing played), then sound again.
        let silence = timeline.place(ms(3_010), BUFFER, ms(3_000));
        assert_eq!(silence, 3_000 * 48);
        assert_eq!(timeline.position(), ms(3_020));
    }

    #[test]
    fn drift_never_inserts_silence_mid_stream() {
        let mut timeline = Timeline::new(RATE);
        // A device running 1% slow: each 10 ms buffer is stamped 10.1 ms
        // after the last, so the sample count falls behind the clock.
        let mut total_silence = 0;
        for i in 0..1_000u64 {
            let at = Duration::from_micros(i * 10_100);
            total_silence += timeline.place(at, BUFFER, at);
            total_silence += timeline.tick(at + ms(20));
        }
        assert_eq!(total_silence, 0);
    }

    #[test]
    fn the_timer_fills_an_idle_stream_without_waiting_for_a_buffer() {
        let mut timeline = Timeline::new(RATE);
        timeline.place(ms(0), BUFFER, ms(5));
        // Not idle yet.
        assert_eq!(timeline.tick(ms(60)), 0);
        // Idle: fill up to now minus the margin.
        assert_eq!(timeline.tick(ms(1_000)), (950 - 10) * 48);
        assert_eq!(timeline.position(), ms(950));
        // A stream that never sent anything is filled too.
        let mut silent = Timeline::new(RATE);
        assert_eq!(silent.tick(ms(500)), 450 * 48);
    }

    #[test]
    fn a_new_sound_after_timer_fill_lands_at_its_timestamp() {
        let mut timeline = Timeline::new(RATE);
        timeline.tick(ms(2_000));
        // Loopback stamps the buffer when it reaches the speaker, about
        // 20 ms after the callback.
        let silence = timeline.place(ms(2_020), BUFFER, ms(2_000));
        assert_eq!(silence, 70 * 48);
        assert_eq!(timeline.position(), ms(2_030));
    }

    #[test]
    fn a_late_tail_is_kept_not_dropped() {
        let mut timeline = Timeline::new(RATE);
        timeline.place(ms(0), BUFFER, ms(0));
        timeline.tick(ms(3_000));
        let before = timeline.written();
        // The held-back tail from 10 ms, sent seconds later.
        assert_eq!(timeline.place(ms(10), BUFFER, ms(3_005)), 0);
        assert_eq!(timeline.written(), before + BUFFER);
    }

    #[test]
    fn finish_pads_to_the_meeting_end() {
        let mut timeline = Timeline::new(RATE);
        timeline.place(ms(0), BUFFER, ms(0));
        assert_eq!(timeline.finish(ms(1_000)), (1_000 - 10) * 48);
        // Already past the end: nothing to add.
        assert_eq!(timeline.finish(ms(500)), 0);
    }
}
