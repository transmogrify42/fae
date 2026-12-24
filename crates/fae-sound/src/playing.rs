//! What has arrived and waits to be heard. It waits for as short as the connection allows.

use crate::{FRAME, RATE, Resampler, Sample};

/// How much waits at first, and after the sound stopped because nothing came in time. All of
/// these are in samples.
const START: usize = 3 * FRAME;
const MOST_START: usize = 15 * FRAME;

/// At its lowest, about this much should be left if packets come evenly while it is silent and
/// while it isn't.
const LEFT: usize = FRAME;

/// Much more than that is thrown away, because catching up would take too long.
const MUCH: usize = 12 * FRAME;

/// How long it looks for the lowest.
const LOOK: usize = 2 * RATE as usize;

/// Nobody hears it if some of this is missing.
const QUIET: f32 = 0.001;

/// How much faster or slower it plays to get there. Nobody hears that.
const CHANGE: f64 = 0.004;

pub struct Playing {
    resampler: Resampler,
    /// How many samples come in for each one that is played, at the usual speed.
    ratio: f64,
    waiting: Vec<Sample>,
    /// The number of the next packet.
    next: Option<u64>,
    is_playing: bool,
    /// It stopped because nothing came. That is nothing special if the other side was silent.
    has_stopped: bool,
    start: usize,
    /// About this much should be left at the lowest.
    reserve: usize,
    /// The least that was left since the last packet. It only counts once the next one is there,
    /// because before silence everything gets played.
    left: usize,
    /// The least of that lately, and for how long this looks already.
    lowest: usize,
    looked: usize,
    /// How much more was left than necessary.
    extra: usize,
}

impl Playing {
    /// For something that plays this many samples in a second.
    pub fn new(rate: u32) -> Self {
        let ratio = f64::from(RATE) / f64::from(rate);
        Self {
            resampler: Resampler::new(ratio),
            ratio,
            waiting: Vec::new(),
            next: None,
            is_playing: false,
            has_stopped: false,
            start: START,
            reserve: LEFT,
            left: usize::MAX,
            lowest: usize::MAX,
            looked: 0,
            extra: 0,
        }
    }

    /// For sound that comes less evenly once there is something to hear. This many samples should
    /// be left at the lowest.
    pub fn with_reserve(self, reserve: usize) -> Self {
        Self {
            reserve,
            start: START + reserve - LEFT,
            ..self
        }
    }

    /// Packets count on while there is silence, which isn't sent.
    pub fn put(&mut self, number: u64, sound: &[Sample; FRAME]) {
        let follows = self.next == Some(number);
        self.next = Some(number.wrapping_add(1));
        let left = std::mem::replace(&mut self.left, usize::MAX);
        if follows && self.has_stopped {
            self.start = (self.start * 3 / 2).min(MOST_START);
            self.look_again();
        } else if follows {
            self.lowest = self.lowest.min(left);
        }
        self.has_stopped = false;
        let is_quiet = || sound.as_flattened().iter().all(|one| one.abs() < QUIET);
        if self.is_playing && self.extra >= FRAME && is_quiet() {
            self.extra -= FRAME;
            return;
        }
        self.waiting.extend(sound);
        // Nobody listened for a while, or a lot has come at once.
        if self.waiting.len() > self.start + MUCH + FRAME {
            let extra = self.waiting.len() - self.start;
            self.waiting.drain(..extra);
            self.look_again();
        }
    }

    /// The next sound to play. It is silent as long as there is nothing.
    pub fn take(&mut self, sound: &mut [Sample]) {
        if !self.is_playing {
            let Some(extra) = self.waiting.len().checked_sub(self.start) else {
                sound.fill([0.0; 2]);
                return;
            };
            // It came while nothing was played, and would only make everything after it late.
            self.waiting.drain(..extra);
            self.is_playing = true;
        }
        let needs = self.resampler.needs(sound.len());
        let has = needs.min(self.waiting.len());
        self.resampler.put(self.waiting.drain(..has));
        self.resampler.take(sound);
        if has < needs {
            self.is_playing = false;
            self.has_stopped = true;
            return;
        }
        self.left = self.left.min(self.waiting.len());
        self.looked += needs;
        if self.looked >= LOOK && self.lowest < usize::MAX {
            self.keep_up();
            self.look_again();
        }
    }

    /// Sound cards aren't exact, and connections get better and worse.
    fn keep_up(&mut self) {
        let reserve = self.reserve;
        if self.lowest > reserve + MUCH {
            self.waiting.drain(..self.lowest - reserve);
        }
        self.extra = self.lowest.saturating_sub(reserve);
        // It would have been enough to begin with less.
        self.start = self
            .start
            .saturating_sub(self.extra)
            .max(START + reserve - LEFT);
        let change = if self.lowest > reserve + FRAME / 2 {
            CHANGE
        } else if self.lowest < reserve - LEFT / 2 {
            -CHANGE
        } else {
            0.0
        };
        self.resampler.set_ratio(self.ratio * (1.0 + change));
    }

    fn look_again(&mut self) {
        self.lowest = usize::MAX;
        self.looked = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ONE: [Sample; FRAME] = [[0.5; 2]; FRAME];

    /// Plays 10 ms, and returns whether all of that was sound.
    fn hear(playing: &mut Playing) -> bool {
        let mut sound = ONE;
        playing.take(&mut sound);
        sound.iter().all(|sample| sample[0] > 0.4)
    }

    #[test]
    fn it_waits_as_long_as_the_connection_needs() {
        let mut playing = Playing::new(RATE);
        assert!(!hear(&mut playing));
        playing.put(0, &ONE);
        assert!(!hear(&mut playing));
        // Five packets come at once, every 50 ms.
        let mut gaps = Vec::new();
        for round in 0..1000 {
            for number in 0..5 {
                playing.put(1 + round * 5 + number, &ONE);
            }
            for _ in 0..5 {
                if !hear(&mut playing) {
                    gaps.push(round);
                }
            }
        }
        assert!(gaps.iter().all(|round| *round < 100), "{gaps:?}");
        // The connection is steady now, so less has to wait.
        for number in 5001..15_000 {
            playing.put(number, &ONE);
            hear(&mut playing);
        }
        let waits = playing.waiting.len();
        assert!(waits <= 2 * FRAME, "{waits}");
    }

    #[test]
    fn clocks_differ_and_silence_is_no_problem() {
        let mut playing = Playing::new(RATE);
        let (mut number, mut gaps) = (0, 0);
        for round in 0..20_000 {
            playing.put(number, &ONE);
            number += 1;
            // This side is 0.1% slower, and then faster.
            let count = if round < 10_000 { 479 } else { 480 } + round % 2;
            let mut sound = vec![[0.0; 2]; count];
            playing.take(&mut sound);
            gaps += usize::from(sound.iter().any(|sample| sample[0] < 0.4));
            assert!(playing.waiting.len() <= START);
        }
        // Until enough was there at the start.
        assert_eq!(gaps, 2);
        let start = playing.start;
        for _ in 0..10 {
            hear(&mut playing);
        }
        playing.put(number + 1000, &ONE);
        assert_eq!(playing.start, start);
    }
}
