//! Lets the screen show one picture before the next. Those that come at the same speed as the
//! screen shows them come a little early or late, and two at once would look like a stutter.

use std::time::{Duration, Instant};

/// A little less than the screen takes, so that pictures don't fall behind.
const PART: f64 = 0.9;

pub struct Turns<T> {
    apart: Duration,
    /// When the last one was shown.
    last: Option<Instant>,
    waiting: Option<T>,
}

impl<T> Turns<T> {
    /// For a screen that shows so many pictures per second.
    pub fn new(rate: u16) -> Self {
        Self {
            apart: Duration::from_secs_f64(PART / f64::from(rate.max(1))),
            last: None,
            waiting: None,
        }
    }

    pub fn set_rate(&mut self, rate: u16) {
        self.apart = Self::new(rate).apart;
    }

    /// Takes a new picture. Returns one to show now, which is late if another one still waits.
    pub fn take(&mut self, picture: T, now: Instant) -> Option<T> {
        let is_early = self.next_turn().is_some_and(|turn| now < turn);
        let shown = if is_early || self.waiting.is_some() {
            self.waiting.replace(picture)
        } else {
            Some(picture)
        };
        if shown.is_some() {
            self.last = Some(now);
        }
        shown
    }

    /// Returns the picture that waits, if it is time to show it.
    pub fn due(&mut self, now: Instant) -> Option<T> {
        if self.next().is_none_or(|turn| now < turn) {
            return None;
        }
        self.last = Some(now);
        self.waiting.take()
    }

    /// When to ask again.
    pub fn next(&self) -> Option<Instant> {
        self.waiting.as_ref().and(self.next_turn())
    }

    fn next_turn(&self) -> Option<Instant> {
        self.last.map(|last| last + self.apart)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pictures_that_come_too_close_wait_for_their_turn() {
        let start = Instant::now();
        let at = |milliseconds| start + Duration::from_millis(milliseconds);
        // One every 9 ms.
        let mut turns = Turns::new(100);
        assert_eq!(turns.take(1, at(0)), Some(1));
        assert_eq!(turns.next(), None);
        assert_eq!(turns.take(2, at(4)), None);
        assert_eq!(turns.next(), Some(at(9)));
        assert_eq!(turns.due(at(8)), None);
        assert_eq!(turns.due(at(9)), Some(2));
        assert_eq!(turns.due(at(30)), None);
        assert_eq!(turns.take(3, at(30)), Some(3));
        // Two at once are too many.
        assert_eq!(turns.take(4, at(31)), None);
        assert_eq!(turns.take(5, at(32)), Some(4));
        assert_eq!(turns.due(at(41)), Some(5));
    }
}
