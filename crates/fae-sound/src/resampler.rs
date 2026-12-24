//! Changes how many samples a second of sound has.

use crate::Sample;
use std::f64::consts::PI;

/// How far the filter reaches to each side at the lower of the two rates, in samples.
const REACH: f64 = 16.0;

/// Between how many positions of the filter it interpolates.
const STEPS: usize = 256;

/// Tiny changes, which only catch up with a clock, don't need a filter of their own.
const TINY: f64 = 0.01;

/// Takes sound at one rate and gives it at another, which can change at any time.
pub struct Resampler {
    waiting: Vec<Sample>,
    /// Where the next sample that it gives is in `waiting`.
    at: f64,
    /// How many samples come in for each one that goes out.
    ratio: f64,
    reach: usize,
    /// The filter from its middle to its end.
    filter: Vec<f32>,
}

impl Resampler {
    pub fn new(ratio: f64) -> Self {
        let (reach, filter) = design(ratio);
        Self {
            // The filter also looks back, at what was before the start.
            waiting: vec![[0.0; 2]; reach],
            at: reach as f64,
            ratio,
            reach,
            filter,
        }
    }

    pub fn set_ratio(&mut self, ratio: f64) {
        if (ratio - self.ratio).abs() > TINY {
            let before = self.reach;
            (self.reach, self.filter) = design(ratio);
            if self.reach > before {
                let more = self.reach - before;
                self.waiting
                    .splice(..0, std::iter::repeat_n([0.0; 2], more));
                self.at += more as f64;
            }
        }
        self.ratio = ratio;
    }

    /// How many more samples it needs before it can give this many.
    pub fn needs(&self, count: usize) -> usize {
        let Some(last) = count.checked_sub(1) else {
            return 0;
        };
        let last = (self.at + self.ratio * last as f64) as usize;
        (last + self.reach + 1).saturating_sub(self.waiting.len())
    }

    pub fn put(&mut self, sound: impl IntoIterator<Item = Sample>) {
        self.waiting.extend(sound);
    }

    /// Whatever is missing for this becomes silence.
    pub fn take(&mut self, sound: &mut [Sample]) {
        let missing = self.needs(sound.len());
        self.put(std::iter::repeat_n([0.0; 2], missing));
        for sample in sound {
            *sample = self.sample();
            self.at += self.ratio;
        }
        let used = (self.at as usize).saturating_sub(self.reach);
        self.waiting.drain(..used.min(self.waiting.len()));
        self.at -= used as f64;
    }

    fn sample(&self) -> Sample {
        let middle = self.at as usize;
        let past = self.at - middle as f64;
        if past == 0.0 && self.ratio == 1.0 {
            return self.waiting[middle];
        }
        let mut sum = [0.0; 2];
        let around = &self.waiting[middle + 1 - self.reach..=middle + self.reach];
        for (index, sample) in around.iter().enumerate() {
            let distance = (index as f64 + 1.0 - self.reach as f64 - past).abs();
            let place = distance * STEPS as f64;
            let (before, part) = (place as usize, place.fract() as f32);
            let weight =
                self.filter[before] + part * (self.filter[before + 1] - self.filter[before]);
            sum[0] += weight * sample[0];
            sum[1] += weight * sample[1];
        }
        sum
    }
}

/// A sine wave that fades out over its reach. It keeps every pitch that both rates can have.
fn design(ratio: f64) -> (usize, Vec<f32>) {
    let is_tiny = (ratio - 1.0).abs() <= TINY;
    // It isn't perfectly sharp, so some room is left at the top.
    let keeps = if is_tiny { 1.0 } else { 0.95 / ratio.max(1.0) };
    let reach = (REACH * ratio.max(1.0)).ceil() as usize;
    let weight = |step: usize| {
        let distance = step as f64 / STEPS as f64;
        if distance >= reach as f64 {
            return 0.0;
        }
        let wave = |angle: f64| {
            if angle == 0.0 {
                1.0
            } else {
                angle.sin() / angle
            }
        };
        let around = PI * distance / reach as f64;
        let fades = 0.42 + 0.5 * around.cos() + 0.08 * (2.0 * around).cos();
        (keeps * wave(PI * keeps * distance) * fades) as f32
    };
    (reach, (0..=reach * STEPS + 1).map(weight).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::{loudness, tones};

    #[test]
    fn tones_keep_their_pitch_and_loudness() {
        for rate in [8_000.0, 44_100.0, 47_900.0, 48_000.0, 96_000.0] {
            let mut resampler = Resampler::new(rate / 48e3);
            let mut from = tones(rate as usize, rate).into_iter();
            let mut heard = Vec::new();
            while heard.len() < 40_000 {
                let mut sound = [[0.0; 2]; 480];
                let needs = resampler.needs(480);
                resampler.put(from.by_ref().take(needs));
                assert_eq!(resampler.needs(480), 0);
                resampler.take(&mut sound);
                heard.extend(sound);
            }
            let heard = &heard[4800..38_400];
            for (ear, pitch) in [(0, 440.0), (1, 1000.0)] {
                let loudness = loudness(heard, ear, pitch, 48e3);
                assert!((loudness - 0.5).abs() < 0.005, "{rate}: {loudness}");
            }
            // All that is left without the two tones.
            let power: f64 = heard
                .iter()
                .map(|sample| f64::from(sample[0]).powi(2))
                .sum();
            let rest = power / heard.len() as f64 - 0.125;
            assert!(rest.abs() < 0.001, "{rate}: {rest}");
        }
    }

    #[test]
    fn pitches_that_do_not_fit_disappear() {
        let rate = 96e3;
        let sample = |index| {
            let angle = std::f64::consts::TAU * 30e3 * index as f64 / rate;
            [angle.sin() as f32; 2]
        };
        let mut resampler = Resampler::new(2.0);
        resampler.put((0..96_000).map(sample));
        let mut heard = vec![[0.0; 2]; 40_000];
        resampler.take(&mut heard);
        assert!(heard[1000..].iter().all(|sample| sample[0].abs() < 0.001));
    }
}
