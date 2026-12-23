//! Measures how long each step of a frame takes. The log shows it when the desktop ends.

use std::fmt::{self, Display, Formatter};
use std::time::{Duration, Instant};

#[derive(Default)]
pub struct Timing {
    /// In microseconds. Only the latest are kept.
    times: Vec<u32>,
    count: usize,
}

const KEPT: usize = 10_000;

impl Timing {
    pub fn measure<T>(&mut self, step: impl FnOnce() -> T) -> T {
        let started = Instant::now();
        let result = step();
        self.add(started.elapsed());
        result
    }

    pub fn add(&mut self, time: Duration) {
        let time = time.as_micros().try_into().unwrap_or(u32::MAX);
        if self.times.len() < KEPT {
            self.times.push(time);
        } else {
            self.times[self.count % KEPT] = time;
        }
        self.count += 1;
    }
}

impl Display for Timing {
    fn fmt(&self, text: &mut Formatter) -> fmt::Result {
        let mut times = self.times.clone();
        times.sort_unstable();
        let at = |percent: usize| {
            let place = (times.len() * percent / 100).min(times.len().saturating_sub(1));
            f64::from(times.get(place).copied().unwrap_or(0)) / 1000.0
        };
        let (middle, slow) = (at(50), at(95));
        write!(
            text,
            "{middle:.1} ms, 95% under {slow:.1} ms, {} times",
            self.count
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shows_the_middle_and_the_slowest() {
        let mut timing = Timing::default();
        assert_eq!(timing.to_string(), "0.0 ms, 95% under 0.0 ms, 0 times");
        for time in 1..=100 {
            timing.add(Duration::from_millis(time));
        }
        let text = "51.0 ms, 95% under 96.0 ms, 100 times";
        assert_eq!(timing.to_string(), text);
    }
}
