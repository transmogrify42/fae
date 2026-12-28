//! Keeps the original pixels of what is still, which cover the video.

use fae_protocol::color::chosen;
use fae_protocol::{Picture, Strip};
use fae_strips::{Unpacker, width_of};
use std::sync::Arc;

/// Blocks have this many pixels on each side.
pub const SIDE: usize = 16;

/// The original pixels of a block as blue, green, red and 255, line by line.
pub type Block = Arc<[u8]>;

/// A row of blocks. None where one shows the video.
pub type Row = Arc<[Option<Block>]>;

/// How many threads unpack strips.
const THREADS: usize = 4;

#[derive(Default)]
pub struct Exact {
    size: (usize, usize),
    is_exact: Vec<bool>,
    /// None where all blocks show the video.
    rows: Vec<Option<Row>>,
    /// One for each thread.
    unpackers: [Unpacker; THREADS],
    /// Which rows have changed with the last picture.
    changed: Vec<bool>,
}

impl Exact {
    /// Returns None if the message is damaged.
    pub fn update(&mut self, picture: &Picture) -> Option<Vec<Option<Row>>> {
        let size: (usize, usize) = (picture.width.into(), picture.height.into());
        let (across, down) = (size.0.div_ceil(SIDE), size.1.div_ceil(SIDE));
        if picture.whole || self.size != size {
            self.size = size;
            self.is_exact = vec![false; across * down];
            self.rows = vec![None; down];
        }
        self.changed = vec![picture.whole; down];
        let for_each = picture.strips.len().div_ceil(THREADS).max(1);
        let unpacked = std::thread::scope(|scope| {
            let parts = picture.strips.chunks(for_each).zip(&mut self.unpackers);
            let threads: Vec<_> = parts
                .map(|(strips, unpacker)| {
                    let unpack = move |strip| unpack(unpacker, strip, size);
                    scope.spawn(move || strips.iter().map(unpack).collect::<Option<Vec<_>>>())
                })
                .collect();
            let parts = threads
                .into_iter()
                .map(|thread| thread.join().expect("unpacking doesn't panic"));
            parts.collect::<Option<Vec<_>>>()
        })?;
        for (strip, blocks) in picture.strips.iter().zip(unpacked.into_iter().flatten()) {
            self.cover(strip.row.into(), blocks);
        }
        let wanted: Vec<_> = chosen(picture.exact, self.is_exact.len()).collect();
        for (index, row) in self.rows.iter_mut().enumerate() {
            let blocks = index * across..(index + 1) * across;
            let is_exact = &mut self.is_exact[blocks.clone()];
            let wanted = &wanted[blocks];
            self.changed[index] |= is_exact
                .iter()
                .zip(wanted)
                .any(|(has, wanted)| has != wanted);
            if !wanted.contains(&true) {
                *row = None;
            } else if let Some(row) = row
                && is_exact
                    .iter()
                    .zip(wanted)
                    .any(|(has, wanted)| *has && !wanted)
            {
                let blocks = Arc::make_mut(row).iter_mut().zip(wanted);
                for (block, _) in blocks.filter(|(_, wanted)| !**wanted) {
                    *block = None;
                }
            }
            for (has, wanted) in is_exact.iter_mut().zip(wanted) {
                *has &= wanted;
            }
        }
        Some(self.rows.clone())
    }

    /// Which rows of blocks look different now. The video may have changed or not.
    pub fn changed(&self, video_changed: bool) -> impl Iterator<Item = bool> {
        let across = self.size.0.div_ceil(SIDE).max(1);
        let rows = self.changed.iter().zip(self.is_exact.chunks(across));
        rows.map(move |(changed, is_exact)| *changed || video_changed && is_exact.contains(&false))
    }

    /// Puts new blocks where they belong. `unpack` has made them for a row that exists.
    fn cover(&mut self, index: usize, blocks: Vec<Option<Block>>) {
        let is_exact = &mut self.is_exact[index * blocks.len()..];
        for (has, new) in is_exact.iter_mut().zip(&blocks) {
            *has |= new.is_some();
        }
        self.changed[index] = true;
        if let Some(row) = &mut self.rows[index] {
            let row = Arc::make_mut(row).iter_mut();
            for (old, new) in row.zip(blocks).filter(|(_, new)| new.is_some()) {
                *old = new;
            }
        } else {
            self.rows[index] = Some(blocks.into());
        }
    }
}

/// Returns the blocks of a strip, and None for others in its row. None altogether if it is damaged.
fn unpack(
    unpacker: &mut Unpacker,
    strip: &Strip,
    (width, height): (usize, usize),
) -> Option<Vec<Option<Block>>> {
    let left = height.checked_sub(usize::from(strip.row) * SIDE)?;
    let blocks: Vec<_> = chosen(&strip.blocks, width.div_ceil(SIDE)).collect();
    let packed = width_of(blocks.iter().copied(), width);
    let mut colors = vec![0; packed * left.min(SIDE) * 4];
    if colors.is_empty() || !unpacker.unpack::<true>(&strip.pixels, packed, &mut colors) {
        return None;
    }
    let mut from = 0;
    let blocks = blocks.into_iter().enumerate().map(|(column, wanted)| {
        wanted.then(|| {
            let bytes = (width - column * SIDE).min(SIDE) * 4;
            let mut block = Vec::with_capacity(bytes * SIDE);
            for line in colors.chunks(packed * 4) {
                block.extend_from_slice(&line[from..from + bytes]);
            }
            from += bytes;
            block.into()
        })
    });
    Some(blocks.collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use fae_protocol::Format;
    use fae_strips::Packer;

    fn strip(row: u16, blocks: &[u8], size: (usize, usize), color: u8) -> Strip<'static> {
        let colors = vec![color; size.0 * size.1 * 4];
        let wanted: Vec<_> = chosen(blocks, size.0.div_ceil(SIDE)).collect();
        let pixels = Packer::default().pack(&colors, size.0, &wanted);
        let pixels = pixels.unwrap();
        Strip {
            row,
            blocks: blocks.to_vec().into(),
            pixels: pixels.into(),
        }
    }

    fn picture<'a>(whole: bool, strips: Vec<Strip<'a>>, exact: &'a [u8]) -> Picture<'a> {
        Picture {
            number: 0,
            whole,
            width: 40,
            height: 24,
            format: Format::H264,
            data: &[],
            color: &[],
            coarse: &[],
            strips,
            exact,
        }
    }

    /// The blue and alpha at the start of the three blocks, and 0 for the video.
    fn first_line(row: &Option<Row>) -> [(u8, u8); 3] {
        let row = row.as_ref().unwrap();
        [0, 1, 2].map(|column| {
            row[column]
                .as_ref()
                .map_or((0, 0), |block| (block[0], block[3]))
        })
    }

    #[test]
    fn blocks_are_covered_until_they_change() {
        let mut exact = Exact::default();
        let whole = picture(true, vec![], &[]);
        assert!(exact.update(&whole).unwrap().iter().all(Option::is_none));

        let strips = vec![
            strip(0, &[1, 2], (40, 16), 5),
            strip(1, &[0, 1], (40, 8), 6),
        ];
        let rows = exact.update(&picture(false, strips, &[1, 3])).unwrap();
        assert_eq!(first_line(&rows[0]), [(0, 0), (5, 255), (5, 255)]);
        assert_eq!(first_line(&rows[1]), [(6, 255), (0, 0), (0, 0)]);

        // Block 1 changes. The other row stays the same, so nobody has to look at it.
        let next = exact.update(&picture(false, vec![], &[2, 2])).unwrap();
        assert_eq!(first_line(&next[0]), [(0, 0), (0, 0), (5, 255)]);
        assert!(Arc::ptr_eq(
            next[1].as_ref().unwrap(),
            rows[1].as_ref().unwrap()
        ));

        let next = exact.update(&picture(false, vec![], &[2, 1])).unwrap();
        assert!(next[0].is_some() && next[1].is_none());
        assert!(exact.update(&whole).unwrap().iter().all(Option::is_none));
    }

    #[test]
    fn damaged_strips_are_refused() {
        let mut exact = Exact::default();
        let good = strip(0, &[0, 3], (40, 16), 5);
        let cut = Strip {
            pixels: good.pixels[..good.pixels.len() - 1].to_vec().into(),
            ..good
        };
        let bad = [
            strip(2, &[0, 3], (40, 16), 5),
            strip(0, &[0, 3], (41, 16), 5),
            cut,
        ];
        for bad in bad {
            assert!(exact.update(&picture(false, vec![bad], &[0, 3])).is_none());
        }
        // Counting more blocks than there are does nothing.
        let strips = vec![strip(1, &[2, 200], (40, 8), 5)];
        exact.update(&picture(false, strips, &[5, 200])).unwrap();
    }
}
