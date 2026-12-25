//! Turns pictures of the desktop into what the encoders need, but only where they changed.

use super::Size;
use fae_protocol::color::{Channel, split};
use std::ops::Range;
use std::thread::ScopedJoinHandle;
use yuv::{
    BufferStoreMut, YuvConversionMode, YuvPlanarImageMut, YuvRange, YuvStandardMatrix,
    bgra_to_yuv444,
};

/// Blocks have this many pixels on each side.
pub const SIDE: usize = 16;

/// How many threads to use. More hardly helped.
const THREADS: usize = 4;

/// The newest picture. No plane has gaps between its rows. Blocks are counted from the top
/// left to the bottom right.
pub struct Converted {
    width: usize,
    /// Each pixel is blue, green, red and an unused byte.
    pub pixels: Vec<u8>,
    /// Y, U and V of the first video. U and V have a quarter of the pixels, or all of them.
    pub planes: [Vec<u8>; 3],
    /// The same for the second one, which `fae_protocol::Picture::color` describes. Empty if
    /// `planes` has everything.
    pub details: [Vec<u8>; 3],
    /// Which blocks differ from the picture before in `pixels`, and which in `details`.
    pub changed: Vec<bool>,
    pub changed_details: Vec<bool>,
}

/// The same for pictures from the GPU, but brought up to date only when that is needed.
pub struct Later {
    width: usize,
    /// Which blocks differ from the picture before.
    pub changed: Vec<bool>,
    /// The lines that may be out of date in `converted`.
    behind: Range<usize>,
    /// Only what has been copied from the GPU, which is right in `behind` while converting.
    pixels: Vec<u8>,
    converted: Converted,
}

impl Later {
    /// Starts with a black picture.
    pub fn new(size: Size) -> Self {
        let converted = Converted::new(size);
        Self {
            width: size.width.into(),
            changed: converted.changed.clone(),
            behind: 0..0,
            pixels: converted.pixels.clone(),
            converted,
        }
    }

    /// Notes which blocks have changed in a new picture. For those, it isn't zero.
    pub fn load(&mut self, changed: &[u8]) {
        let blocks = self.changed.chunks_mut(self.width.div_ceil(SIDE));
        let lines = self.pixels.len() / 4 / self.width;
        for (row, blocks) in blocks.enumerate() {
            let first = row * blocks.len();
            for (block, changed) in blocks.iter_mut().zip(&changed[first..]) {
                *block = *changed != 0;
            }
            if blocks.contains(&true) {
                let end = (row * SIDE + SIDE).min(lines);
                if self.behind.is_empty() {
                    self.behind = row * SIDE..end;
                }
                self.behind.start = self.behind.start.min(row * SIDE);
                self.behind.end = self.behind.end.max(end);
            }
        }
    }

    /// The last picture. `copy` gets these lines of it from the GPU.
    pub fn converted(
        &mut self,
        copy: impl FnOnce(Range<usize>, &mut [u8]) -> Result<(), String>,
    ) -> Result<&Converted, String> {
        if !self.behind.is_empty() {
            let line = self.width * 4;
            let lines = self.behind.start * line..self.behind.end * line;
            copy(self.behind.clone(), &mut self.pixels[lines])?;
            self.converted.load(&self.pixels)?;
            self.behind = 0..0;
        }
        Ok(&self.converted)
    }
}

/// A row of blocks in all of that.
struct Row<'a> {
    new: &'a [u8],
    pixels: &'a mut [u8],
    y: &'a mut [u8],
    colors: [&'a mut [u8]; 2],
    /// Across and down, each with the details of U on the left and V on the right.
    places: [&'a mut [u8]; 2],
    diagonals: [&'a mut [u8]; 2],
    changed: &'a mut [bool],
    changed_details: &'a mut [bool],
}

/// Where a thread puts what isn't needed later.
struct Scratch {
    /// U and V with a color for each pixel.
    full: [Vec<u8>; 2],
    /// As in `Row`.
    places: [Vec<u8>; 2],
    diagonals: [Vec<u8>; 2],
}

impl Converted {
    /// Starts with a black picture. Its color is in both videos.
    pub fn new(size: Size) -> Self {
        Self::with(size, false)
    }

    /// The same for an encoder that needs only one video, with a color for each pixel.
    pub fn in_one(size: Size) -> Self {
        Self::with(size, true)
    }

    fn with(size: Size, in_one: bool) -> Self {
        let width = usize::from(size.width);
        let pixels = width * usize::from(size.height);
        let planes = |first, y, color| {
            [(y, first), (color, 128), (color, 128)].map(|(size, value)| vec![value; size])
        };
        let (planes, details) = if in_one {
            (planes(16, pixels, pixels), planes(128, 0, 0))
        } else {
            let half = |first| planes(first, pixels, pixels / 4);
            (half(16), half(128))
        };
        let blocks = width.div_ceil(SIDE) * usize::from(size.height).div_ceil(SIDE);
        Self {
            width,
            pixels: vec![0; pixels * 4],
            planes,
            details,
            changed: vec![false; blocks],
            changed_details: vec![false; blocks],
        }
    }

    /// Takes the next picture, which has pixels like `pixels`.
    pub fn load(&mut self, new: &[u8]) -> Result<(), String> {
        let width = self.width;
        self.changed.fill(false);
        self.changed_details.fill(false);
        let [y, u, v] = self.planes.each_mut();
        let [places, blue, red] = self.details.each_mut();
        let half = places.len() / 2;
        let (across, down) = places.split_at_mut(half);
        let color = width * SIDE * u.len() / y.len();
        let mut pixels = self.pixels.chunks_mut(width * SIDE * 4);
        let mut y = y.chunks_mut(width * SIDE);
        let mut colors = [u, v].map(|plane| plane.chunks_mut(color));
        let mut places = [across, down].map(|plane| plane.chunks_mut(width * SIDE / 2));
        let mut diagonals = [blue, red].map(|plane| plane.chunks_mut(width * SIDE / 4));
        let blocks = width.div_ceil(SIDE);
        let mut changed = self.changed.chunks_mut(blocks);
        let mut changed_details = self.changed_details.chunks_mut(blocks);
        let mut rows = Vec::new();
        for new in new.chunks(width * SIDE * 4) {
            let next = "both pictures have the same size";
            rows.push(Row {
                new,
                pixels: pixels.next().expect(next),
                y: y.next().expect(next),
                colors: colors.each_mut().map(|plane| plane.next().expect(next)),
                places: places
                    .each_mut()
                    .map(|part| part.next().unwrap_or_default()),
                diagonals: diagonals
                    .each_mut()
                    .map(|part| part.next().unwrap_or_default()),
                changed: changed.next().expect(next),
                changed_details: changed_details.next().expect(next),
            });
        }
        let for_each = rows.len().div_ceil(THREADS);
        std::thread::scope(|scope| {
            let threads: Vec<_> = rows
                .chunks_mut(for_each)
                .map(|rows| scope.spawn(move || convert(rows, width)))
                .collect();
            let mut results = threads.into_iter().map(ScopedJoinHandle::join);
            results.try_for_each(|result| result.expect("converting doesn't panic"))
        })
    }
}

fn convert(rows: &mut [Row], width: usize) -> Result<(), String> {
    let half = width / 2;
    let mut scratch = Scratch {
        full: [0; 2].map(|zero| vec![zero; width * SIDE]),
        places: [0; 2].map(|zero| vec![zero; width * SIDE / 2]),
        diagonals: [0; 2].map(|zero| vec![zero; width * SIDE / 4]),
    };
    for row in rows {
        if !replace::<{ SIDE * 4 }>(row.pixels, row.new, width * 4, row.changed) {
            continue;
        }
        let pixels = row.y.len();
        if row.places[0].is_empty() {
            let [blue, red] = row.colors.each_mut().map(|plane| &mut **plane);
            to_yuv(row.new, width, [row.y, blue, red])?;
            continue;
        }
        let [blue, red] = scratch.full.each_mut().map(|plane| &mut plane[..pixels]);
        to_yuv(row.new, width, [row.y, blue, red])?;
        let [across, down] = scratch
            .places
            .each_mut()
            .map(|part| &mut part[..pixels / 2]);
        let channels = [Channel::Blue, Channel::Red].into_iter();
        let full = channels.zip(&scratch.full).zip(row.colors.iter_mut());
        for (((channel, full), average), diagonal) in full.zip(&mut scratch.diagonals) {
            let diagonal = &mut diagonal[..pixels / 4];
            split(
                channel,
                &full[..pixels],
                width,
                average,
                [across, down, diagonal],
            );
        }
        let old = row.places.iter_mut().chain(&mut row.diagonals);
        let new = scratch.places.iter().chain(&scratch.diagonals);
        for (old, new) in old.zip(new) {
            // Half as many details as pixels in each direction.
            let new = &new[..old.len()];
            replace::<{ SIDE / 2 }>(old, new, half, row.changed_details);
        }
    }
    Ok(())
}

/// Replaces `old` and notes which blocks differed. Each line of them has the blocks from left
/// to right, with this many bytes. Returns whether anything differed.
fn replace<const BYTES: usize>(
    old: &mut [u8],
    new: &[u8],
    line: usize,
    changed: &mut [bool],
) -> bool {
    let mut any = false;
    for (old, new) in old.chunks_exact_mut(line).zip(new.chunks_exact(line)) {
        if old == new {
            continue;
        }
        any = true;
        let (old_blocks, old_end) = old.as_chunks::<BYTES>();
        let (new_blocks, new_end) = new.as_chunks::<BYTES>();
        for ((old, new), changed) in old_blocks.iter().zip(new_blocks).zip(&mut *changed) {
            *changed |= old != new;
        }
        if old_end != new_end {
            changed[old_blocks.len()] = true;
        }
        old.copy_from_slice(new);
    }
    any
}

/// Converts pixels to Y, U and V with a color for each pixel.
fn to_yuv(pixels: &[u8], width: usize, [y, u, v]: [&mut [u8]; 3]) -> Result<(), String> {
    let height = (y.len() / width) as u32;
    let width = width as u32;
    let mut converted = YuvPlanarImageMut {
        width,
        height,
        y_plane: BufferStoreMut::Borrowed(y),
        y_stride: width,
        u_plane: BufferStoreMut::Borrowed(u),
        u_stride: width,
        v_plane: BufferStoreMut::Borrowed(v),
        v_stride: width,
    };
    bgra_to_yuv444(
        &mut converted,
        pixels,
        width * 4,
        YuvRange::Limited,
        YuvStandardMatrix::Bt709,
        YuvConversionMode::Balanced,
    )
    .map_err(|reason| reason.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIZE: Size = Size {
        width: 330,
        height: 214,
    };

    fn noise() -> Vec<u8> {
        let mixed = (0..330 * 214 * 4_u32).map(|i| {
            let mixed = i.wrapping_mul(2_654_435_761);
            ((mixed ^ (mixed >> 15)).wrapping_mul(2_246_822_519) >> 24) as u8
        });
        mixed.collect()
    }

    #[test]
    fn a_change_gives_the_same_as_a_new_picture() {
        let mut picture = noise();
        let mut changing = Converted::new(SIZE);
        changing.load(&picture).unwrap();
        assert!(changing.changed.iter().all(|&changed| changed));
        changing.load(&picture).unwrap();
        assert!(!changing.changed.contains(&true));

        // The last pixel, and one in the second row of blocks.
        for pixel in [330 * 214 - 1, 330 * 20 + 40] {
            picture[pixel * 4] ^= 255;
        }
        changing.load(&picture).unwrap();
        let mut new = Converted::new(SIZE);
        new.load(&picture).unwrap();
        assert!(changing.pixels == new.pixels);
        assert!(changing.planes == new.planes);
        assert!(changing.details == new.details);
        for changed in [&changing.changed, &changing.changed_details] {
            let changed = (0..).zip(changed).filter(|(_, changed)| **changed);
            let changed: Vec<usize> = changed.map(|(block, _)| block).collect();
            assert_eq!(changed, [21 + 2, 21 * 14 - 1]);
        }
    }

    #[test]
    fn the_first_picture_is_black() {
        for new in [Converted::new, Converted::in_one] {
            let black = new(SIZE);
            let mut converted = new(SIZE);
            // So that everything is converted.
            converted.load(&noise()).unwrap();
            converted.load(&black.pixels).unwrap();
            assert!(converted.planes == black.planes && converted.details == black.details);
        }
    }

    #[test]
    fn one_video_has_the_color_of_each_pixel() {
        // In the second row of blocks.
        let pixel = 330 * 20 + 41;
        let mut picture = vec![0; 330 * 214 * 4];
        picture[pixel * 4] = 255;
        let mut converted = Converted::in_one(SIZE);
        converted.load(&picture).unwrap();
        let [_, blue, _] = &converted.planes;
        assert!(blue[pixel] > 230 && blue[pixel - 1] == 128 && blue[pixel + 1] == 128);
        assert_eq!(
            converted.changed.iter().filter(|changed| **changed).count(),
            1
        );
    }
}
