//! Makes the desktop's picture without a GPU. Drivers that only imitate one take far longer.

use crate::exact::SIDE;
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

/// Makes red, green, blue and alpha for each pixel, or blue first. `show` gets a few rows at a time,
/// which stay in the fast memory of the CPU that way, and where their first byte belongs. There
/// are `stride` bytes from one row to the next. `there` has the versions of the rows of blocks that were
/// shown before, and only others are made. None if the videos are on a GPU, or damaged.
pub fn draw(
    frame: &Frame,
    is_blue_first: bool,
    stride: usize,
    there: &mut Vec<u64>,
    show: &mut dyn FnMut(usize, &[u8]),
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
    let mut pixels = vec![0; stride * SIDE.min(height)];
    for (index, top) in (0..height).step_by(SIDE).enumerate() {
        let version = frame.versions.get(index);
        if version.is_some() && version == there.get(index) {
            continue;
        }
        let rows = top..(top + SIDE).min(height);
        let pixels = &mut pixels[..rows.len() * stride];
        let height = rows.len() as u32;
        let exact = frame.exact.get(index).and_then(Option::as_ref);
        let mut from_video = (0..width.div_ceil(SIDE)).filter(|column| {
            // Blocks have either all of their original pixels or none.
            exact.is_none_or(|exact| exact[column * SIDE * 4 + 3] != 255)
        });
        // Most of what moves has no more colors than that, and it takes far less time.
        let is_simple = !frame.average.has_full_color() && { from_video }
            .all(|column| joiner.is_coarse(index, column));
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
        convert(&video, pixels, stride as u32, range, matrix).ok()?;
        if let Some(exact) = exact {
            let lines = exact.chunks(width * 4);
            for (pixels, exact) in pixels.chunks_mut(stride).zip(lines) {
                cover(pixels, exact, is_blue_first);
            }
        }
        show(top * stride, pixels);
        if let Some((there, version)) = there.get_mut(index).zip(version) {
            *there = *version;
        }
    }
    Some(())
}

/// Shows the original pixels where there are any.
fn cover(pixels: &mut [u8], exact: &[u8], is_blue_first: bool) {
    let blocks = pixels.chunks_mut(SIDE * 4).zip(exact.chunks(SIDE * 4));
    for (pixels, exact) in blocks.filter(|(_, exact)| exact[3] == 255) {
        pixels[..exact.len()].copy_from_slice(exact);
        if is_blue_first {
            let pixels = pixels.as_chunks_mut::<4>().0.iter_mut();
            pixels.for_each(|pixel| pixel.swap(0, 2));
        }
    }
}
