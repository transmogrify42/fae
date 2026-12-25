//! Keeps the original pixels of what is still, which cover the video.

use fae_protocol::color::chosen;
use fae_protocol::{Picture, Strip};
use std::io::Cursor;
use std::sync::Arc;

/// Blocks have this many pixels on each side.
pub const SIDE: usize = 16;

/// The pixels of a row of blocks as red, green, blue and alpha. All four are 0 in blocks that
/// show the video.
pub type Row = Arc<Vec<u8>>;

#[derive(Default)]
pub struct Exact {
    size: (usize, usize),
    is_exact: Vec<bool>,
    /// None where all blocks show the video.
    rows: Vec<Option<Row>>,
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
        for strip in &picture.strips {
            self.cover(strip)?;
        }
        let wanted: Vec<_> = chosen(picture.exact, self.is_exact.len()).collect();
        for (index, row) in self.rows.iter_mut().enumerate() {
            let blocks = index * across..(index + 1) * across;
            let is_exact = &mut self.is_exact[blocks.clone()];
            let wanted = &wanted[blocks];
            if !wanted.contains(&true) {
                *row = None;
            } else if let Some(row) = row
                && is_exact
                    .iter()
                    .zip(wanted)
                    .any(|(has, wanted)| *has && !wanted)
            {
                for line in Arc::make_mut(row).chunks_mut(size.0 * 4) {
                    for (pixels, wanted) in line.chunks_mut(SIDE * 4).zip(wanted) {
                        if !wanted {
                            pixels.fill(0);
                        }
                    }
                }
            }
            for (has, wanted) in is_exact.iter_mut().zip(wanted) {
                *has &= wanted;
            }
        }
        Some(self.rows.clone())
    }

    fn cover(&mut self, strip: &Strip) -> Option<()> {
        let index = usize::from(strip.row);
        let row = self.rows.get_mut(index)?;
        let (width, height) = (self.size.0, (self.size.1 - index * SIDE).min(SIDE));
        let mut picture = png::Decoder::new(Cursor::new(&strip.pixels))
            .read_info()
            .ok()?;
        let info = picture.info();
        let is_right = (info.width as usize, info.height as usize) == (width, height)
            && picture.output_color_type() == (png::ColorType::Rgb, png::BitDepth::Eight);
        if !is_right {
            return None;
        }
        let mut colors = vec![0; width * height * 3];
        picture.next_frame(&mut colors).ok()?;
        let across = width.div_ceil(SIDE);
        let blocks: Vec<_> = chosen(&strip.blocks, across).collect();
        let row = row.get_or_insert_with(|| Arc::new(vec![0; width * height * 4]));
        let lines = Arc::make_mut(row).chunks_mut(width * 4);
        for (line, colors) in lines.zip(colors.chunks(width * 3)) {
            let parts = line.chunks_mut(SIDE * 4).zip(colors.chunks(SIDE * 3));
            for ((pixels, colors), _) in parts.zip(&blocks).filter(|(_, wanted)| **wanted) {
                let pixels = pixels.as_chunks_mut::<4>().0.iter_mut();
                for (pixel, &[red, green, blue]) in pixels.zip(colors.as_chunks::<3>().0) {
                    *pixel = [red, green, blue, 255];
                }
            }
        }
        for (has, new) in self.is_exact[index * across..].iter_mut().zip(blocks) {
            *has |= new;
        }
        Some(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use fae_protocol::Format;

    fn strip(row: u16, blocks: &[u8], size: (u32, u32), color: u8) -> Strip<'static> {
        let mut pixels = Vec::new();
        let mut encoder = png::Encoder::new(&mut pixels, size.0, size.1);
        encoder.set_color(png::ColorType::Rgb);
        let colors = vec![color; (size.0 * size.1 * 3) as usize];
        let mut writer = encoder.write_header().unwrap();
        writer.write_image_data(&colors).unwrap();
        writer.finish().unwrap();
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

    /// The red and alpha of these pixels, which are in blocks 0, 1 and 2.
    fn first_line(row: &Option<Row>) -> [(u8, u8); 3] {
        let row = row.as_ref().unwrap();
        [0, 16, 39].map(|x| (row[x * 4], row[x * 4 + 3]))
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
            pixels: good.pixels[..50].to_vec().into(),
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
