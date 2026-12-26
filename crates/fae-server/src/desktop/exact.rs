//! Sends the original pixels of what is still, because video is never quite like them.

use super::Size;
use super::converting::SIDE;
use fae_protocol::Strip;
use fae_protocol::color::count;
use std::time::{Duration, Instant};

/// A new picture has to wait while strips are made, so make no more after this.
const LONG: Duration = Duration::from_millis(8);

/// Knows which blocks of the picture the viewers have exactly.
pub struct Exact {
    width: usize,
    /// How many blocks are in a row.
    across: usize,
    is_exact: Vec<bool>,
    /// How long `strips` may take.
    longest: Duration,
    /// The same, as the message has it.
    pub counts: Vec<u8>,
}

impl Exact {
    pub fn new(size: Size) -> Self {
        let (width, height) = (usize::from(size.width), usize::from(size.height));
        let across = width.div_ceil(SIDE);
        Self {
            width,
            across,
            is_exact: vec![false; across * height.div_ceil(SIDE)],
            longest: LONG,
            counts: Vec::new(),
        }
    }

    /// The viewers don't have those blocks anymore that differ in a new picture.
    pub fn load(&mut self, changed: &[bool]) {
        for (is_exact, changed) in self.is_exact.iter_mut().zip(changed) {
            *is_exact &= !changed;
        }
        self.count();
    }

    /// The viewers have nothing anymore.
    pub fn forget(&mut self) {
        self.is_exact.fill(false);
        self.count();
    }

    fn count(&mut self) {
        self.counts = count(self.is_exact.iter().copied());
    }

    /// Makes strips of the next blocks that the viewers don't have, with about this many
    /// bytes. Empty if they have all. Each pixel is blue, green, red and an unused byte.
    pub fn strips(&mut self, pixels: &[u8], largest: usize) -> Result<Vec<Strip<'static>>, String> {
        let start = Instant::now();
        let mut strips = Vec::new();
        let mut bytes = 0;
        let rows = pixels.chunks(self.width * 4 * SIDE);
        let rows = rows.zip(self.is_exact.chunks_exact_mut(self.across));
        for (row, (pixels, is_exact)) in (0..).zip(rows) {
            if is_exact.iter().all(|&is_exact| is_exact) {
                continue;
            }
            // Nothing at all would mean that there are no more.
            let has_some = !strips.is_empty();
            if has_some && (bytes >= largest || start.elapsed() > self.longest) {
                break;
            }
            let picture = png(pixels, self.width, is_exact).map_err(|reason| reason.to_string())?;
            bytes += picture.len();
            strips.push(Strip {
                row,
                blocks: count(is_exact.iter().map(|is_exact| !is_exact)).into(),
                pixels: picture.into(),
            });
            is_exact.fill(true);
        }
        self.count();
        Ok(strips)
    }
}

/// A picture of a row of blocks. Those to `leave_out` are black, which takes hardly any space.
fn png(pixels: &[u8], width: usize, leave_out: &[bool]) -> Result<Vec<u8>, png::EncodingError> {
    let height = pixels.len() / 4 / width;
    let mut colors = Vec::with_capacity(width * height * 3);
    for line in pixels.chunks_exact(width * 4) {
        for (block, leave_out) in line.chunks(SIDE * 4).zip(leave_out) {
            let pixels = block.as_chunks::<4>().0.iter();
            if *leave_out {
                colors.extend(pixels.flat_map(|_| [0; 3]));
            } else {
                colors.extend(pixels.flat_map(|&[blue, green, red, _]| [red, green, blue]));
            }
        }
    }
    let mut picture = Vec::new();
    let mut encoder = png::Encoder::new(&mut picture, width as u32, height as u32);
    encoder.set_color(png::ColorType::Rgb);
    let mut writer = encoder.write_header()?;
    writer.write_image_data(&colors)?;
    writer.finish()?;
    Ok(picture)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIZE: Size = Size {
        width: 330,
        height: 214,
    };

    fn blocks(strips: &[Strip]) -> Vec<(u16, Vec<u8>)> {
        let blocks = strips
            .iter()
            .map(|strip| (strip.row, strip.blocks.to_vec()));
        blocks.collect()
    }

    #[test]
    fn only_blocks_that_changed_are_sent_again() {
        let mut exact = Exact::new(SIZE);
        // However busy this computer is.
        exact.longest = Duration::ZERO;
        let picture = vec![7; 330 * 214 * 4];
        let mut rows = 0;
        while let strips = exact.strips(&picture, 1)
            && !strips.as_ref().unwrap().is_empty()
        {
            assert_eq!(blocks(&strips.unwrap()), [(rows, vec![0, 21])]);
            rows += 1;
        }
        assert_eq!(rows, 14);
        // 294 blocks.
        assert_eq!(exact.counts, [0, 255, 0, 39]);
        assert!(exact.strips(&picture, usize::MAX).unwrap().is_empty());

        let mut changed = [false; 294];
        (changed[23], changed[293]) = (true, true);
        exact.load(&changed);
        assert_eq!(exact.counts, [0, 23, 1, 255, 0, 14]);
        exact.longest = Duration::MAX;
        let strips = exact.strips(&picture, usize::MAX).unwrap();
        assert_eq!(blocks(&strips), [(1, vec![2, 1]), (13, vec![20, 1])]);

        exact.forget();
        assert!(!exact.strips(&picture, 1).unwrap().is_empty());
    }
}
