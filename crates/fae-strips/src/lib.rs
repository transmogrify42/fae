//! Packs the original pixels of a strip of the desktop, so that they are exact and still quick to
//! send. Neighbors usually have the same color, and red, green and blue often change together. So for
//! each pixel, this keeps only how it differs from the one on its left: a plane with blue, one with
//! how much more green changed than blue, and one with how much more green changed than red.
//! Zstandard packs what is left of that.

#[cfg(target_arch = "wasm32")]
mod page;

use zstd_safe::{CCtx, DCtx};

/// The quickest one that Zstandard has names for. Others take much longer and save little.
const LEVEL: i32 = 1;

/// Blocks have this many pixels on each side.
pub const SIDE: usize = 16;

/// How many pixels are next to each other in a strip of these blocks. The last block of a desktop that
/// is `width` pixels wide can be narrower.
pub fn width_of(wanted: impl Iterator<Item = bool>, width: usize) -> usize {
    let blocks = wanted.take(width.div_ceil(SIDE)).enumerate();
    let sizes = blocks.map(|(block, wanted)| {
        if wanted {
            SIDE.min(width - block * SIDE)
        } else {
            0
        }
    });
    sizes.sum()
}

/// Keeps what Zstandard needs, because getting that takes longer than packing a small strip.
pub struct Packer {
    zstandard: CCtx<'static>,
    planes: Vec<u8>,
}

impl Default for Packer {
    fn default() -> Self {
        Self {
            zstandard: CCtx::create(),
            planes: Vec::new(),
        }
    }
}

impl Packer {
    /// Each pixel is blue, green, red and an unused byte. `wanted` says which blocks to pack, from the
    /// left. They end up side by side.
    pub fn pack(
        &mut self,
        pixels: &[u8],
        width: usize,
        wanted: &[bool],
    ) -> Result<Vec<u8>, String> {
        let across = width_of(wanted.iter().copied(), width);
        self.planes
            .resize(across * (pixels.len() / 4 / width) * 3, 0);
        let count = self.planes.len() / 3;
        let (blues, rest) = self.planes.split_at_mut(count);
        let (greens, reds) = rest.split_at_mut(count);
        // One line, with what is left of its first pixel. Loops over a single color are fast, because
        // the processor can do many pixels at once.
        let mut colors = [0; 3].map(|zero| vec![zero; across + 1]);
        let planes = blues
            .chunks_exact_mut(across.max(1))
            .zip(greens.chunks_exact_mut(across.max(1)))
            .zip(reds.chunks_exact_mut(across.max(1)));
        for (line, ((blues, greens), reds)) in pixels.chunks_exact(width * 4).zip(planes) {
            let mut to = 1;
            let blocks = line.chunks(SIDE * 4).zip(wanted);
            for (block, _) in blocks.filter(|(_, wanted)| **wanted) {
                let block = block.as_chunks::<4>().0;
                for (color, line) in colors.iter_mut().enumerate() {
                    for (to, pixel) in line[to..].iter_mut().zip(block) {
                        *to = pixel[color];
                    }
                }
                to += block.len();
            }
            let [blue, green, red] = &colors;
            for (plane, line) in [
                (&mut *blues, blue),
                (&mut *greens, green),
                (&mut *reds, red),
            ] {
                for ((to, now), left) in plane.iter_mut().zip(&line[1..]).zip(line) {
                    *to = now.wrapping_sub(*left);
                }
            }
            for ((blue, green), red) in blues.iter().zip(greens).zip(reds) {
                *red = green.wrapping_sub(*red);
                *green = green.wrapping_sub(*blue);
            }
        }
        let mut packed = Vec::with_capacity(zstd_safe::compress_bound(self.planes.len()));
        self.zstandard
            .compress(&mut packed, &self.planes, LEVEL)
            .map_err(|code| zstd_safe::get_error_name(code).to_owned())?;
        Ok(packed)
    }
}

pub struct Unpacker {
    zstandard: DCtx<'static>,
    planes: Vec<u8>,
}

impl Default for Unpacker {
    fn default() -> Self {
        Self {
            zstandard: DCtx::create(),
            planes: Vec::new(),
        }
    }
}

impl Unpacker {
    /// Fills `pixels` with red, green, blue and 255 for each, or blue first. Returns whether that
    /// worked. It doesn't if this is damaged or has another size.
    pub fn unpack<const BLUE_FIRST: bool>(
        &mut self,
        packed: &[u8],
        width: usize,
        pixels: &mut [u8],
    ) -> bool {
        let count = pixels.len() / 4;
        self.planes.resize(count * 3, 0);
        let length = self.zstandard.decompress(&mut self.planes[..], packed);
        if width == 0 || length != Ok(count * 3) {
            return false;
        }
        let (blues, rest) = self.planes.split_at(count);
        let (greens, reds) = rest.split_at(count);
        let planes = blues
            .chunks_exact(width)
            .zip(greens.chunks_exact(width))
            .zip(reds.chunks_exact(width));
        for (line, ((blues, greens), reds)) in pixels.chunks_exact_mut(width * 4).zip(planes) {
            let mut last = [0u8; 3];
            let pixels = line.as_chunks_mut::<4>().0.iter_mut();
            for (pixel, ((&blue, &green), &red)) in pixels.zip(blues.iter().zip(greens).zip(reds)) {
                let green = green.wrapping_add(blue);
                let more = [green.wrapping_sub(red), green, blue];
                last = [0, 1, 2].map(|color| last[color].wrapping_add(more[color]));
                *pixel = if BLUE_FIRST {
                    [last[2], last[1], last[0], 255]
                } else {
                    [last[0], last[1], last[2], 255]
                };
            }
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pixels_come_back_exactly() {
        let (width, height) = (40, 13);
        let bytes =
            (0..width * height * 4_u32).map(|i| (i.wrapping_mul(2_654_435_761) >> 21) as u8);
        let pixels: Vec<u8> = bytes.collect();
        let mut packer = Packer::default();
        let mut unpacker = Unpacker::default();
        let mut back = vec![0; pixels.len()];
        // Both are used again.
        for (wanted, across) in [([true; 3], 40), ([true, false, true], 24), ([true; 3], 40)] {
            assert_eq!(width_of(wanted.into_iter(), 40), across);
            let packed = packer.pack(&pixels, 40, &wanted).unwrap();
            let back = &mut back[..across * height as usize * 4];
            assert!(unpacker.unpack::<false>(&packed, across, back));
            let all = pixels.as_chunks::<4>().0.iter().enumerate();
            let expected = all.filter(|(index, _)| wanted[index % 40 / SIDE]);
            let expected = expected.map(|(_, &[blue, green, red, _])| [red, green, blue, 255]);
            assert!(expected.eq(back.as_chunks::<4>().0.iter().copied()));
        }
    }

    #[test]
    fn damaged_strips_are_refused() {
        let packed = Packer::default().pack(&[7; 40 * 16 * 4], 40, &[true; 3]);
        let packed = packed.unwrap();
        let mut unpacker = Unpacker::default();
        let mut unpack = |packed: &[u8], count: usize| {
            unpacker.unpack::<false>(packed, 40, &mut vec![0; count * 4])
        };
        assert!(!unpack(&packed[..packed.len() - 1], 40 * 16));
        assert!(!unpack(&packed, 40 * 15) && !unpack(&packed, 40 * 17));
        assert!(unpack(&packed, 40 * 16));
    }
}
