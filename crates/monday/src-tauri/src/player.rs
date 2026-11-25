//! Playing one thing at a time.
//!
//! A meeting takes a moment to read and its device to open. A request that is
//! stopped or replaced in that time must never start, so each has a number
//! and only the latest counts.

/// The latest request and, once it has started, its audio.
pub struct Player<S> {
    request: u64,
    stream: Option<S>,
}

impl<S> Player<S> {
    pub fn new() -> Self {
        Self {
            request: 0,
            stream: None,
        }
    }

    /// Stops what plays, and numbers a new request.
    pub fn begin(&mut self) -> u64 {
        self.stop();
        self.request
    }

    /// Drops the audio, which closes its device, and cancels a request that
    /// has not started yet.
    pub fn stop(&mut self) {
        self.request += 1;
        self.stream = None;
    }

    /// Starts the request's audio, unless it is no longer the latest.
    pub fn start<E>(&mut self, request: u64, open: impl FnOnce() -> Result<S, E>) -> Result<(), E> {
        if self.is_latest(request) {
            self.stream = Some(open()?);
        }
        Ok(())
    }

    /// Ends the request. False if it is no longer the latest, so it has
    /// already ended.
    pub fn finish(&mut self, request: u64) -> bool {
        let latest = self.is_latest(request);
        if latest {
            self.stop();
        }
        latest
    }

    pub fn is_latest(&self, request: u64) -> bool {
        self.request == request
    }

    pub fn stream(&self) -> Option<&S> {
        self.stream.as_ref()
    }
}

#[cfg(test)]
mod tests {
    use std::rc::Rc;

    use super::*;

    #[test]
    fn a_request_stopped_before_it_starts_never_plays() {
        let mut player = Player::<Rc<str>>::new();
        let request = player.begin();
        player.stop();
        let started = player.start(request, || -> Result<_, String> {
            panic!("the device was opened")
        });
        assert_eq!(started, Ok(()));
        assert!(player.stream().is_none());
        assert!(!player.finish(request));
    }

    #[test]
    fn the_latest_request_wins_whatever_order_they_are_ready_in() {
        let (first_line, second_line): (Rc<str>, Rc<str>) = (Rc::from("first"), Rc::from("second"));
        let mut player = Player::new();
        let first = player.begin();
        let second = player.begin();
        player
            .start(second, || Ok::<_, String>(second_line.clone()))
            .unwrap();
        player
            .start(first, || Ok::<_, String>(first_line.clone()))
            .unwrap();
        assert_eq!(player.stream(), Some(&second_line));
        // The first one ending late leaves the second alone.
        assert!(!player.finish(first));
        assert_eq!(player.stream(), Some(&second_line));
    }

    #[test]
    fn stopping_or_finishing_closes_the_device() {
        let line: Rc<str> = Rc::from("line");
        let mut player = Player::new();
        let request = player.begin();
        player
            .start(request, || Ok::<_, String>(line.clone()))
            .unwrap();
        assert_eq!(Rc::strong_count(&line), 2);
        assert!(player.finish(request));
        assert_eq!(Rc::strong_count(&line), 1);
        assert!(!player.is_latest(request));

        let request = player.begin();
        player
            .start(request, || Ok::<_, String>(line.clone()))
            .unwrap();
        player.stop();
        assert_eq!(Rc::strong_count(&line), 1);
    }

    #[test]
    fn a_device_that_does_not_open_is_reported() {
        let mut player = Player::<Rc<str>>::new();
        let request = player.begin();
        let started = player.start(request, || Err("no device"));
        assert_eq!(started, Err("no device"));
        assert!(player.finish(request), "still the latest, so it can end");
    }
}
