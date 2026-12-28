//! Makes the desktop's picture without a GPU. Drivers that only imitate one take far longer.

use crate::exact::{Block, SIDE};
use crate::session::Frame;
use yuv::{
    YuvError, YuvPlanarImage, YuvRange, YuvStandardMatrix, yuv420_to_bgra, yuv420_to_rgba,
    yuv444_to_bgra, yuv444_to_rgba,
};

type Convert = fn(
    &YuvPlanarImage<'_, u8>,
    &mut [u8],
    u32,
    YuvRange,
    YuvStandardMatrix,
) -> Result<(), YuvError>;

/// Gets where the first byte of a few rows belongs, how many bytes they have, and what fills them.
pub type Show<'a> =
    dyn FnMut(usize, usize, &mut dyn FnMut(&mut [u8]) -> Option<()>) -> Option<()> + 'a;

/// Makes red, green, blue and alpha for each pixel, or blue first. `show` gets a few rows at a time,
/// which stay in the fast memory of the CPU that way. There are `stride` bytes from one row to the
/// next. `there` has the versions of the rows of blocks that were shown before, and only others are
/// made. None if the videos are on a GPU, or damaged.
pub fn draw(
    frame: &Frame,
    is_blue_first: bool,
    stride: usize,
    there: &mut Vec<u64>,
    show: &mut Show,
) -> Option<()> {
    let [with_average, with_all]: [Convert; 2] = if is_blue_first {
        [yuv420_to_bgra, yuv444_to_bgra]
    } else {
        [yuv420_to_rgba, yuv444_to_rgba]
    };
    let (range, matrix) = (YuvRange::Limited, YuvStandardMatrix::Bt709);
    let mut joiner = frame.join()?;
    there.resize(frame.versions.len(), 0);
    let (width, height) = (frame.width as usize, frame.height as usize);
    for (index, top) in (0..height).step_by(SIDE).enumerate() {
        let version = frame.versions.get(index);
        if version.is_some() && version == there.get(index) {
            continue;
        }
        let rows = top..(top + SIDE).min(height);
        let bytes = rows.len() * stride;
        let height = rows.len() as u32;
        let exact = frame.exact.get(index).and_then(Option::as_ref);
        let mut from_video = (0..width.div_ceil(SIDE))
            .filter(|column| {
                // Blocks have either all of their original pixels or none.
                exact.is_none_or(|exact| exact[*column].is_none())
            })
            .peekable();
        let has_video = from_video.peek().is_some();
        // Most of what moves has no more colors than that, and it takes far less time.
        let is_simple = !frame.average.has_full_color()
            && from_video.all(|column| joiner.is_coarse(index, column));
        let (convert, (planes, strides)) = if is_simple {
            (with_average, joiner.average_rows(rows))
        } else {
            (
                if frame.has_full_color() {
                    with_all
                } else {
                    with_average
                },
                joiner.rows(rows),
            )
        };
        let [y_plane, u_plane, v_plane] = planes;
        let [y_stride, u_stride, v_stride] = strides.map(|stride| stride as u32);
        let video = YuvPlanarImage {
            y_plane,
            y_stride,
            u_plane,
            u_stride,
            v_plane,
            v_stride,
            width: frame.width,
            height,
        };
        if let Some(there) = there.get_mut(index) {
            *there = 0;
        }
        show(top * stride, bytes, &mut |pixels| {
            // Usually nothing of the video shows where nothing moves.
            if has_video {
                convert(&video, pixels, stride as u32, range, matrix).ok()?;
            }
            let blocks = exact.iter().flat_map(|blocks| blocks.iter()).enumerate();
            for (column, block) in blocks {
                if let Some(block) = block {
                    cover(pixels, stride, column, block, is_blue_first);
                }
            }
            Some(())
        })?;
        if let Some((there, version)) = there.get_mut(index).zip(version) {
            *there = *version;
        }
    }
    Some(())
}

/// Shows the original pixels of a block.
pub fn cover(pixels: &mut [u8], stride: usize, column: usize, block: &Block, is_blue_first: bool) {
    let lines = pixels.len() / stride;
    let bytes = block.len() / lines;
    let from = column * SIDE * 4;
    for (line, original) in pixels.chunks_mut(stride).zip(block.chunks(bytes)) {
        let pixels = &mut line[from..from + bytes];
        pixels.copy_from_slice(original);
        if !is_blue_first {
            let pixels = pixels.as_chunks_mut::<4>().0.iter_mut();
            pixels.for_each(|pixel| pixel.swap(0, 2));
        }
    }
}
