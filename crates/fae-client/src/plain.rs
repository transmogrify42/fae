//! Makes the desktop's picture without a GPU. Drivers that only imitate one take far longer.

use crate::exact::{Block, SIDE};
use crate::session::Frame;
use bytemuck::cast;
use std::array::from_fn;
use wide::{i16x8, u8x16};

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
        let (planes, strides) = if is_simple {
            joiner.average_rows(rows)
        } else {
            joiner.rows(rows)
        };
        if let Some(there) = there.get_mut(index) {
            *there = 0;
        }
        show(top * stride, bytes, &mut |pixels| {
            // Usually nothing of the video shows where nothing moves.
            if has_video {
                for (y, line) in pixels.chunks_mut(stride).enumerate() {
                    let row = |i: usize| planes[i].get(y * strides[i]..)?.get(..width);
                    let row = [row(0)?, row(1)?, row(2)?];
                    convert(row, line.get_mut(..width * 4)?, is_blue_first);
                }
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

/// Colors have this many bits after the point while they are worked out.
const BITS: u32 = 5;

/// What the upper half of a product needs for this factor, if the other number is `shift` bits to the
/// left.
const fn fixed(factor: f64, shift: u32) -> i16x8 {
    let value = factor * 255.0 * (1_u32 << (BITS + 16 - shift)) as f64;
    i16x8::from_array(
        [(if value < 0.0 {
            value - 0.5
        } else {
            value + 0.5
        }) as i16; 8],
    )
}

/// From BT.709 with limited range to what a byte can have.
const LIGHT: i16x8 = fixed(1.0 / 219.0, 7);
const RED_FROM_V: i16x8 = fixed(1.5748 / 224.0, 8);
const GREEN_FROM_U: i16x8 = fixed(-0.1873 / 224.0, 8);
const GREEN_FROM_V: i16x8 = fixed(-0.4681 / 224.0, 8);
const BLUE_FROM_U: i16x8 = fixed(1.8556 / 224.0, 8);

/// Makes a row of pixels out of Y, U and V. The crates for this round so roughly that a film loses 0.6 dB,
/// or the compiler makes slow code of them.
fn convert([y, u, v]: [&[u8]; 3], pixels: &mut [u8], is_blue_first: bool) {
    let parts = [y, u, v].map(|row| row.as_chunks::<SIDE>());
    let [(y, last_y), (u, last_u), (v, last_v)] = parts;
    let (pixels, last) = pixels.as_chunks_mut::<{ SIDE * 4 }>();
    for (((y, u), v), pixels) in y.iter().zip(u).zip(v).zip(pixels) {
        *pixels = convert_some([y, u, v], is_blue_first);
    }
    if !last.is_empty() {
        let row = [last_y, last_u, last_v].map(|last| {
            let mut row = [0; SIDE];
            row[..last.len()].copy_from_slice(last);
            row
        });
        let made = convert_some(row.each_ref(), is_blue_first);
        last.copy_from_slice(&made[..last.len()]);
    }
}

fn convert_some(planes: [&[u8; SIDE]; 3], is_blue_first: bool) -> [u8; SIDE * 4] {
    let halves = |plane: &[u8; SIDE], middle| {
        let values = u8x16::from_array(*plane);
        [
            i16x8::from_u8x16_low(values),
            i16x8::from_u8x16_high(values),
        ]
        .map(|half| half - i16x8::splat(middle))
    };
    let [y, u, v] = [
        halves(planes[0], 16),
        halves(planes[1], 128),
        halves(planes[2], 128),
    ];
    let halves: [[i16x8; 3]; 2] = from_fn(|half| {
        // The rest makes it round to the nearest number.
        let light: i16x8 = y[half] << 7;
        let light = light.mul_keep_high(LIGHT) + i16x8::splat(1 << (BITS - 1));
        let (u, v): (i16x8, i16x8) = (u[half] << 8, v[half] << 8);
        let red = light + v.mul_keep_high(RED_FROM_V);
        let green = light + u.mul_keep_high(GREEN_FROM_U) + v.mul_keep_high(GREEN_FROM_V);
        let blue = light + u.mul_keep_high(BLUE_FROM_U);
        // Each product is cut off, and green has one more of them.
        [red, green + i16x8::splat(1), blue].map(|color| color >> BITS)
    });
    let [red, green, blue] = from_fn(|i| u8x16::narrow_i16x8(halves[0][i], halves[1][i]));
    let (first, third) = if is_blue_first {
        (blue, red)
    } else {
        (red, blue)
    };
    let mix = |one: u8x16, other: u8x16| -> [i16x8; 2] {
        [
            cast(one.interleave_low(other)),
            cast(one.interleave_high(other)),
        ]
    };
    let (left, right) = (mix(first, green), mix(third, u8x16::splat(255)));
    cast([
        left[0].interleave_low(right[0]),
        left[0].interleave_high(right[0]),
        left[1].interleave_low(right[1]),
        left[1].interleave_high(right[1]),
    ])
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colors_are_as_exact_as_bytes_can_be() {
        // Every Y with many U and V, and a width that leaves a rest.
        const WIDTH: usize = 256 + 6;
        let y: Vec<u8> = (0..WIDTH).map(|x| x as u8).collect();
        for (u, v) in (0..=255)
            .step_by(15)
            .flat_map(|u| (0..=255).step_by(15).map(move |v| (u, v)))
        {
            let (blues, reds) = ([u as u8; WIDTH], [v as u8; WIDTH]);
            for is_blue_first in [true, false] {
                let mut pixels = vec![0; WIDTH * 4];
                convert([&y, &blues, &reds], &mut pixels, is_blue_first);
                for (x, pixel) in pixels.as_chunks::<4>().0.iter().enumerate() {
                    let light = (f64::from(y[x]) - 16.0) / 219.0;
                    let [u, v] = [u, v].map(|color| (f64::from(color) - 128.0) / 224.0);
                    let mut wanted = [
                        light + 1.5748 * v,
                        light - 0.1873 * u - 0.4681 * v,
                        light + 1.8556 * u,
                    ];
                    if is_blue_first {
                        wanted.swap(0, 2);
                    }
                    for (made, wanted) in pixel.iter().zip(wanted) {
                        let off = f64::from(*made) - (wanted * 255.0).clamp(0.0, 255.0);
                        assert!(off.abs() <= 0.56, "{x} {u} {v}: {off}");
                    }
                    assert_eq!(pixel[3], 255);
                }
            }
        }
    }
}
