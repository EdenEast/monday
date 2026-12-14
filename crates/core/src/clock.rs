//! The meeting clock (ARCHITECTURE "Timeline"), which stops while a
//! recording is paused (#15).
//!
//! Meeting time is recorded time: it runs from the meeting start and stands
//! still during a pause. So the audio files, segment times and playback all
//! agree without knowing about pauses; the store records where each pause
//! happened instead.
//!
//! While running, meeting time is `origin.elapsed()`. Resuming moves the
//! origin forward by the pause, so the clock carries on from where it
//! stopped, and that move is the pause's length: the stored pauses and the
//! meeting clock always add up to wall-clock time. Capture stamps buffers
//! against the origin it was started with, which is why capture restarts
//! on every resume.

use std::sync::Mutex;
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum State {
    Running {
        origin: Instant,
    },
    /// Keeps the origin it ran from, to measure the pause.
    Paused {
        origin: Instant,
        at: Duration,
    },
}

/// Shared by the engine, which pauses and resumes it, and the track
/// workers, which read it.
#[derive(Debug)]
pub struct MeetingClock {
    state: Mutex<State>,
}

impl MeetingClock {
    /// A running clock whose zero is `origin`.
    pub fn new(origin: Instant) -> Self {
        Self {
            state: Mutex::new(State::Running { origin }),
        }
    }

    fn state(&self) -> State {
        *self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn set(&self, state: State) {
        *self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = state;
    }

    /// The current meeting time. Stands still while paused.
    pub fn now(&self) -> Duration {
        self.now_at(Instant::now())
    }

    fn now_at(&self, now: Instant) -> Duration {
        match self.state() {
            State::Running { origin } => now.saturating_duration_since(origin),
            State::Paused { at, .. } => at,
        }
    }

    /// The clock's zero, if it is running. Capture started with it now
    /// stamps buffers on this clock.
    pub fn origin(&self) -> Option<Instant> {
        match self.state() {
            State::Running { origin } => Some(origin),
            State::Paused { .. } => None,
        }
    }

    /// Where the clock stopped, if it is paused.
    pub fn paused_at(&self) -> Option<Duration> {
        match self.state() {
            State::Running { .. } => None,
            State::Paused { at, .. } => Some(at),
        }
    }

    /// How long the clock has stood still, if it is paused: what
    /// [`MeetingClock::resume`] would return now.
    pub fn paused_for(&self) -> Option<Duration> {
        self.paused_for_at(Instant::now())
    }

    fn paused_for_at(&self, now: Instant) -> Option<Duration> {
        match self.state() {
            State::Running { .. } => None,
            State::Paused { origin, at } => {
                Some(now.saturating_duration_since(origin).saturating_sub(at))
            }
        }
    }

    /// Stops the clock and returns the meeting time it stopped at. Pausing
    /// a paused clock changes nothing.
    pub fn pause(&self) -> Duration {
        self.pause_at(Instant::now())
    }

    fn pause_at(&self, now: Instant) -> Duration {
        match self.state() {
            State::Running { origin } => {
                let at = now.saturating_duration_since(origin);
                self.set(State::Paused { origin, at });
                at
            }
            State::Paused { at, .. } => at,
        }
    }

    /// Where a resumed recording starts: the origin that makes the clock
    /// read its pause point now, and that pause point. Start capture with
    /// them, then [`MeetingClock::resume`] with the origin. `None` if the
    /// clock is running.
    pub fn resume_point(&self) -> Option<(Instant, Duration)> {
        self.resume_point_at(Instant::now())
    }

    fn resume_point_at(&self, now: Instant) -> Option<(Instant, Duration)> {
        let at = self.paused_at()?;
        // A pause point is never further from the start than the process
        // has run, so this only fails on a broken monotonic clock.
        Some((now.checked_sub(at).unwrap_or(now), at))
    }

    /// Runs the clock again from `origin` (see
    /// [`MeetingClock::resume_point`]) and returns how long the pause
    /// lasted: how far the origin moved. Zero if the clock was running.
    pub fn resume(&self, origin: Instant) -> Duration {
        let length = match self.state() {
            State::Running { .. } => return Duration::ZERO,
            State::Paused { origin: old, .. } => origin.saturating_duration_since(old),
        };
        self.set(State::Running { origin });
        length
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ms(ms: u64) -> Duration {
        Duration::from_millis(ms)
    }

    #[test]
    fn a_pause_takes_no_meeting_time() {
        let start = Instant::now();
        let clock = MeetingClock::new(start);
        assert_eq!(clock.now_at(start + ms(1_000)), ms(1_000));

        assert_eq!(clock.pause_at(start + ms(1_000)), ms(1_000));
        assert_eq!(clock.paused_at(), Some(ms(1_000)));
        // Ten seconds pass while paused; the clock stands still.
        assert_eq!(clock.now_at(start + ms(11_000)), ms(1_000));
        assert_eq!(clock.paused_for_at(start + ms(11_000)), Some(ms(10_000)));

        let (origin, from) = clock.resume_point_at(start + ms(11_000)).unwrap();
        assert_eq!(from, ms(1_000));
        // The pause's length is exactly the time the clock lost.
        assert_eq!(clock.resume(origin), ms(10_000));
        assert_eq!(clock.paused_for(), None);
        assert_eq!(clock.paused_at(), None);
        assert_eq!(clock.now_at(start + ms(11_000)), ms(1_000));
        assert_eq!(clock.now_at(start + ms(12_500)), ms(2_500));
    }

    #[test]
    fn pausing_twice_and_resuming_while_running_are_noops() {
        let start = Instant::now();
        let clock = MeetingClock::new(start);
        assert_eq!(clock.resume_point(), None);
        assert_eq!(clock.resume(start + ms(100)), Duration::ZERO);
        assert_eq!(clock.now_at(start + ms(300)), ms(300));

        clock.pause_at(start + ms(500));
        assert_eq!(clock.pause_at(start + ms(9_000)), ms(500));
        assert_eq!(
            clock.resume_point_at(start + ms(9_000)),
            Some((start + ms(8_500), ms(500)))
        );
    }
}
