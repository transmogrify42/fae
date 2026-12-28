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
/// are `stride` bytes from one row to the next. None if the videos are on a GPU, or damaged.
pub fn draw(
    frame: &Frame,
    is_blue_first: bool,
    stride: usize,
    show: &mut dyn FnMut(usize, &[u8]),
) -> Option<()> {
    let convert: Convert = match (frame.has_full_color(), is_blue_first) {
        (true, true) => yuv444_to_bgra,
        (true, false) => yuv444_to_rgba,
        (false, true) => yuv420_to_bgra,
        (false, false) => yuv420_to_rgba,
    };
    let (range, matrix) = (YuvRange::Limited, YuvStandardMatrix::Bt709);
    let mut joiner = frame.join()?;
    let height = frame.height as usize;
    let mut pixels = vec![0; stride * SIDE.min(height)];
    for (index, top) in (0..height).step_by(SIDE).enumerate() {
        let rows = top..(top + SIDE).min(height);
        let pixels = &mut pixels[..rows.len() * stride];
        let height = rows.len() as u32;
        let (planes, strides) = joiner.rows(rows);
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
        if let Some(Some(exact)) = frame.exact.get(index) {
            let lines = exact.chunks(frame.width as usize * 4);
            for (pixels, exact) in pixels.chunks_mut(stride).zip(lines) {
                cover(pixels, exact, is_blue_first);
            }
        }
        show(top * stride, pixels);
    }
    Some(())
}

/// Shows the original pixels where there are any.
fn cover(pixels: &mut [u8], exact: &[u8], is_blue_first: bool) {
    let exact = exact.as_chunks::<4>().0;
    for (pixel, exact) in pixels.as_chunks_mut::<4>().0.iter_mut().zip(exact) {
        if exact[3] == 255 {
            *pixel = *exact;
            if is_blue_first {
                pixel.swap(0, 2);
            }
        }
    }
}
