//! Makes the desktop's picture without a GPU. Drivers that only imitate one take far longer.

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

/// Fills `pixels` with red, green, blue and alpha, or with blue first. None if the videos are on a
/// GPU, or damaged.
pub fn draw(frame: &Frame, is_blue_first: bool, pixels: &mut Vec<u8>) -> Option<()> {
    let line = frame.width * 4;
    pixels.resize((line * frame.height) as usize, 0);
    let (planes, strides) = frame.join()?;
    let [y_plane, u_plane, v_plane] = planes.each_ref().map(|plane| &plane[..]);
    let [y_stride, u_stride, v_stride] = strides.map(|stride| stride as u32);
    let video = YuvPlanarImage {
        y_plane,
        y_stride,
        u_plane,
        u_stride,
        v_plane,
        v_stride,
        width: frame.width,
        height: frame.height,
    };
    let convert: Convert = match (frame.has_full_color(), is_blue_first) {
        (true, true) => yuv444_to_bgra,
        (true, false) => yuv444_to_rgba,
        (false, true) => yuv420_to_bgra,
        (false, false) => yuv420_to_rgba,
    };
    let (range, matrix) = (YuvRange::Limited, YuvStandardMatrix::Bt709);
    convert(&video, pixels, line, range, matrix).ok()?;
    let rows = pixels.chunks_mut(line as usize * crate::exact::SIDE);
    for (pixels, exact) in rows.zip(&frame.exact) {
        let Some(exact) = exact else { continue };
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
    Some(())
}
