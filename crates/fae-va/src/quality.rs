//! Chooses the quality of each picture, so that it isn't larger than it may be.

/// The quality where a picture doesn't need less, from 0 (best) to 51. x264's default.
pub const BEST: u8 = 23;

/// The worst quality. Small differences to the last picture are then left out.
pub const WORST: u8 = 51;

/// How often a picture may be encoded. Each time takes a few milliseconds.
const TRIES: usize = 3;

/// H.264 needs about half the data if the quantizer is higher by this.
const HALF: f32 = 6.0;

/// How much of the limit to aim for, because sizes can only be guessed.
const AIM: f32 = 0.85;

/// Remembers how much data the pictures need.
#[derive(Default)]
pub struct Quality {
    /// The quantizer with which the last picture would have been one byte. Whole pictures are
    /// second.
    needs: [Option<f32>; 2],
}

impl Quality {
    /// Encodes a picture with a quantizer from `encode`, which returns its size. Does it again if
    /// it became larger than this.
    pub fn find(
        &mut self,
        whole: bool,
        largest: usize,
        mut encode: impl FnMut(u8) -> Result<usize, String>,
    ) -> Result<(), String> {
        let aim = (largest as f32 * AIM).max(1.0).log2() * HALF;
        let needs = &mut self.needs[usize::from(whole)];
        let guess = |needs: f32| (needs - aim).ceil().clamp(BEST.into(), WORST.into()) as u8;
        let mut quantizer = needs.map_or(BEST, guess);
        for left in (0..TRIES).rev() {
            let size = encode(quantizer)?;
            let needed = (size.max(1) as f32).log2() * HALF + f32::from(quantizer);
            *needs = Some(needed);
            if size <= largest || quantizer == WORST {
                break;
            }
            // Some pictures shrink more slowly than expected.
            let step = if left == 1 { 6 } else { 1 };
            quantizer = guess(needed).max(quantizer + step).min(WORST);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Encodes pictures that need this many bytes at the best quality, and says how often it
    /// encoded each one, with what quantizer, and how large it was in the end. The size halves
    /// after `half` steps.
    fn encode(sizes: &[usize], largest: usize, half: f32) -> Vec<(usize, u8, usize)> {
        let mut quality = Quality::default();
        let one = |size: &usize| {
            let mut last = (0, 0, 0);
            let found = quality.find(false, largest, |quantizer| {
                let steps = f32::from(quantizer - BEST) / half;
                last = (
                    last.0 + 1,
                    quantizer,
                    (*size as f32 / steps.exp2()) as usize,
                );
                Ok(last.2)
            });
            found.unwrap();
            last
        };
        sizes.iter().map(one).collect()
    }

    #[test]
    fn small_pictures_get_about_the_best_quality_at_once() {
        for (tries, quantizer, _) in encode(&[500, 9000, 20], 10_000, 6.0) {
            assert!(tries == 1 && quantizer <= BEST + 1);
        }
    }

    #[test]
    fn large_pictures_fit_and_later_ones_at_once() {
        for half in [5.0, 6.0, 8.0] {
            let pictures = encode(&[100_000, 110_000, 100_000, 90_000], 10_000, half);
            println!("{pictures:?}");
            for (number, (tries, _, size)) in pictures.into_iter().enumerate() {
                assert!((3_000..=10_000).contains(&size), "{size}");
                assert!(tries <= if number == 0 { 3 } else { 2 });
            }
        }
    }

    #[test]
    fn the_quality_comes_back() {
        let pictures = encode(&[200_000, 5000, 5000], 10_000, 6.0);
        assert_eq!(pictures[2].1, BEST);
    }

    #[test]
    fn whatever_never_fits_ends() {
        let pictures = encode(&[90_000_000], 1000, 6.0);
        assert!(pictures[0].0 <= TRIES);
        assert_eq!(pictures[0].1, WORST);
    }
}
