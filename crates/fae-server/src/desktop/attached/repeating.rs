//! Repeats a key that someone holds. Keyboards do that themselves on these systems, and Fae has
//! none.

use std::time::{Duration, Instant};

/// How long it takes until it starts.
const AFTER: Duration = Duration::from_millis(500);
/// How long it takes each time after that.
const EACH: Duration = Duration::from_millis(33);

/// The keys that only change what others do: Control, Shift, Alt, the ones for commands, and those
/// that lock something.
const QUIET: [u16; 11] = [29, 97, 42, 54, 56, 100, 125, 126, 58, 69, 70];

#[derive(Default)]
pub struct Repeating {
    /// The last one that went down, and when it is due.
    key: Option<(u16, Instant)>,
}

impl Repeating {
    pub fn press(&mut self, code: u16, down: bool, now: Instant) {
        if down && !QUIET.contains(&code) {
            self.key = Some((code, now + AFTER));
        } else if self.key.is_some_and(|(key, _)| key == code) {
            self.key = None;
        }
    }

    /// The key that is due now.
    pub fn due(&mut self, now: Instant) -> Option<u16> {
        let (code, due) = self.key.as_mut()?;
        (*due <= now).then(|| {
            // Those that were missed don't come all at once.
            *due = now + EACH;
            *code
        })
    }

    /// How long until the next one.
    pub fn wait(&self, now: Instant) -> Option<Duration> {
        self.key.map(|(_, due)| due.saturating_duration_since(now))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_last_key_repeats() {
        let start = Instant::now();
        let mut keys = Repeating::default();
        keys.press(30, true, start);
        assert_eq!(keys.due(start), None);
        assert_eq!(keys.due(start + AFTER), Some(30));
        assert_eq!(keys.due(start + AFTER), None);
        assert_eq!(keys.due(start + AFTER + EACH), Some(30));
        // Shift changes nothing about it.
        keys.press(42, true, start);
        keys.press(42, false, start);
        assert!(keys.wait(start).is_some());
        keys.press(31, true, start);
        keys.press(30, false, start);
        assert_eq!(keys.due(start + AFTER), Some(31));
        keys.press(31, false, start);
        assert_eq!(keys.wait(start), None);
    }
}
