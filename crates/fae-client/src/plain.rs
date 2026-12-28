//! Makes the desktop's picture without a GPU. Drivers that only imitate one take far longer.

use crate::session::Frame;
use yuv::{YuvError, YuvPlanarImage, YuvRange, YuvStandardMatrix, yuv420_to_rgba, yuv444_to_rgba};

/// Fills `pixels` with red, green, blue and alpha. None if the videos are on a GPU, or damaged.
pub fn draw(frame: &Frame, pixels: &mut Vec<u8>) -> Option<()> {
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
    let convert: fn(&_, &mut [u8], _, _, _) -> Result<(), YuvError> = if frame.has_full_color() {
        yuv444_to_rgba
    } else {
        yuv420_to_rgba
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
            }
        }
    }
    Some(())
}
