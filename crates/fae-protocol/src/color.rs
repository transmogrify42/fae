//! Carries a color for each pixel through video that has one for every four, by splitting
//! it across two videos. The schema describes the second one under `Picture.color`, and what
//! `count` writes under `Picture.coarse`.

/// One of the three parts of a picture: Y, U or V.
#[derive(Debug, Clone, Copy)]
pub struct Plane<'a> {
    pub data: &'a [u8],
    /// Bytes from one row to the next.
    pub stride: usize,
}

impl<'a> Plane<'a> {
    fn row(self, y: usize, from: usize, width: usize) -> &'a [u8] {
        &self.data[y * self.stride + from..][..width]
    }
}

/// U or V. It decides where its details are.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Channel {
    Blue,
    Red,
}

/// Splits some rows of the full U or V plane of a picture, where colors go from 16 to 240.
/// `details` are their `across`, `down` and `diagonal`. The first two have the same rows for U
/// and V, next to each other, and this changes only one half. The third one and `average` have
/// a quarter of the pixels. There are no gaps between rows. Both sides must be even.
pub fn split(
    channel: Channel,
    full: &[u8],
    width: usize,
    average: &mut [u8],
    [across, down, diagonal]: [&mut [u8]; 3],
) {
    let half = width / 2;
    let from = match channel {
        Channel::Blue => 0,
        Channel::Red => half,
    };
    let averages = average.chunks_exact_mut(half);
    let details = across
        .chunks_exact_mut(width)
        .zip(down.chunks_exact_mut(width));
    let rows = averages.zip(details).zip(diagonal.chunks_exact_mut(half));
    for (rows, ((average, (across, down)), diagonal)) in full.chunks_exact(2 * width).zip(rows) {
        let (upper, lower) = rows.split_at(width);
        let across = &mut across[from..][..half];
        let down = &mut down[from..][..half];
        let (upper, lower) = (upper.as_chunks::<2>().0, lower.as_chunks::<2>().0);
        // Slices of a known length, so that the compiler can work on many pixels at once.
        let (upper, lower) = (&upper[..half], &lower[..half]);
        let (average, diagonal) = (&mut average[..half], &mut diagonal[..half]);
        for x in 0..half {
            let [a, b] = upper[x].map(i16::from);
            let [c, d] = lower[x].map(i16::from);
            average[x] = ((a + b + c + d + 2) >> 2) as u8;
            across[x] = (((a - b + c - d + 2) >> 2) + 128) as u8;
            down[x] = (((a + b - c - d + 2) >> 2) + 128) as u8;
            diagonal[x] = (((a - b - c + d + 2) >> 2) + 128) as u8;
        }
    }
}

/// The opposite of `split`, for the rows from `top` that fit into `full`. No color is off by more
/// than 2 because of it. `top` and the number of rows must be even.
pub fn merge(
    full: &mut [u8],
    channel: Channel,
    average: Plane,
    details: [Plane; 3],
    top: usize,
    (width, height): (usize, usize),
) {
    let half = width / 2;
    let [places, blue, red] = details;
    let (from, diagonal) = match channel {
        Channel::Blue => (0, blue),
        Channel::Red => (half, red),
    };
    for (y, rows) in (top / 2..).zip(full.chunks_exact_mut(2 * width)) {
        let (upper, lower) = rows.split_at_mut(width);
        let average = average.row(y, 0, half);
        let across = places.row(y, from, half);
        let down = places.row(y + height / 2, from, half);
        let diagonal = diagonal.row(y, 0, half);
        merge_row(
            upper,
            average,
            [across, down, diagonal],
            |[across, down, diagonal]| [down + across + diagonal, down - across - diagonal],
        );
        merge_row(
            lower,
            average,
            [across, down, diagonal],
            |[across, down, diagonal]| [across - down - diagonal, diagonal - across - down],
        );
    }
}

/// Counts blocks in the order that they have in the picture: first how many are not chosen,
/// then how many are, and so on.
pub fn count(chosen: impl IntoIterator<Item = bool>) -> Vec<u8> {
    let mut counts = vec![0];
    let mut counting = false;
    for chosen in chosen {
        if chosen != counting {
            counts.push(0);
            counting = chosen;
        } else if counts.last() == Some(&u8::MAX) {
            counts.extend([0, 0]);
        }
        *counts.last_mut().expect("it starts with one") += 1;
    }
    if !counting {
        counts.pop();
    }
    counts
}

/// The opposite of `count`, for this many blocks.
pub fn chosen(counts: &[u8], blocks: usize) -> impl Iterator<Item = bool> {
    let counted = counts.iter().enumerate();
    let chosen = counted.flat_map(|(i, &count)| std::iter::repeat_n(i % 2 == 1, count.into()));
    chosen.chain(std::iter::repeat(false)).take(blocks)
}

/// Replaces the color of the blocks that are `coarse` with one for every four pixels, in the rows
/// from `top` that fit into `full`. `top` must be where a row of blocks starts.
pub fn soften(full: &mut [u8], average: Plane, coarse: &[bool], top: usize, width: usize) {
    let across = width.div_ceil(16);
    let rows = full.chunks_mut(width * 16);
    for (row, (full, coarse)) in rows.zip(coarse.chunks(across).skip(top / 16)).enumerate() {
        for (left, _) in (0..).step_by(16).zip(coarse).filter(|(_, coarse)| **coarse) {
            let columns = left..(left + 16).min(width);
            for (y, line) in full.chunks_exact_mut(width).enumerate() {
                let colors = average.row((top + row * 16 + y) / 2, left / 2, columns.len() / 2);
                let pairs = line[columns.clone()].as_chunks_mut::<2>().0.iter_mut();
                for (pair, color) in pairs.zip(colors) {
                    *pair = [*color; 2];
                }
            }
        }
    }
}

/// `differ` works out how much two neighbors differ from their average.
fn merge_row(
    full: &mut [u8],
    average: &[u8],
    [across, down, diagonal]: [&[u8]; 3],
    differ: impl Fn([i16; 3]) -> [i16; 2],
) {
    let pairs = full.as_chunks_mut::<2>().0.iter_mut();
    let details = across.iter().zip(down).zip(diagonal);
    for ((pair, average), ((across, down), diagonal)) in pairs.zip(average).zip(details) {
        let details = [across, down, diagonal].map(|&detail| i16::from(detail) - 128);
        let [left, right] = differ(details).map(|detail| i16::from(*average) + detail);
        *pair = [left.clamp(0, 255) as u8, right.clamp(0, 255) as u8];
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn split_all(
        channel: Channel,
        full: &[u8],
        width: usize,
        average: &mut [u8],
        [places, blue, red]: &mut [Vec<u8>; 3],
    ) {
        let (across, down) = places.split_at_mut(full.len() / 2);
        let diagonal = if channel == Channel::Blue { blue } else { red };
        split(channel, full, width, average, [across, down, diagonal]);
    }

    #[test]
    fn colors_come_back() {
        // Hard edges, which are the largest differences there can be, and everything between.
        const SIZE: (usize, usize) = (62, 34);
        let mut seed = 1_u32;
        let mut plane = || -> Vec<u8> {
            let colors = (0..SIZE.0 * SIZE.1).map(|i| {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let color = 16 + (seed >> 24) as u8 % 225;
                if i % SIZE.0 < 20 {
                    16 + color / 128 * 224
                } else {
                    color
                }
            });
            colors.collect()
        };
        let full = [(Channel::Blue, plane()), (Channel::Red, plane())];
        let pixels = SIZE.0 * SIZE.1;
        let mut details = [vec![0; pixels], vec![0; pixels / 4], vec![0; pixels / 4]];
        let averages = full.each_ref().map(|(channel, full)| {
            let mut average = vec![0; pixels / 4];
            split_all(*channel, full, SIZE.0, &mut average, &mut details);
            average
        });
        let half = SIZE.0 / 2;
        let plane = |data, stride| Plane { data, stride };
        let details = [
            plane(&details[0], SIZE.0),
            plane(&details[1], half),
            plane(&details[2], half),
        ];
        for ((channel, full), average) in full.iter().zip(&averages) {
            let mut merged = vec![0; full.len()];
            let average = plane(average, half);
            // In two parts, which must make no difference.
            let (upper, lower) = merged.split_at_mut(2 * SIZE.0);
            merge(upper, *channel, average, details, 0, SIZE);
            merge(lower, *channel, average, details, 2, SIZE);
            let off = merged.iter().zip(full).map(|(a, b)| a.abs_diff(*b));
            assert!(off.max().unwrap() <= 2, "{channel:?}");
        }
    }

    #[test]
    fn only_coarse_blocks_become_soft() {
        // 40 by 16 blocks, of which those at the right and the bottom are cut off.
        const SIZE: (usize, usize) = (630, 250);
        let is_coarse = |block: usize| block > 300 && !(310..320).contains(&block);
        let coarse = count((0..640).map(is_coarse));
        assert_eq!(coarse, [255, 0, 46, 9, 10, 255, 0, 65]);
        let mut full = vec![1; SIZE.0 * SIZE.1];
        let average = Plane {
            data: &vec![9; SIZE.0 * SIZE.1 / 4],
            stride: SIZE.0 / 2,
        };
        let coarse: Vec<_> = chosen(&coarse, 640).collect();
        let (upper, lower) = full.split_at_mut(32 * SIZE.0);
        soften(upper, average, &coarse, 0, SIZE.0);
        soften(lower, average, &coarse, 32, SIZE.0);
        for (i, color) in full.iter().enumerate() {
            let block = i / SIZE.0 / 16 * 40 + i % SIZE.0 / 16;
            assert_eq!(*color == 9, is_coarse(block), "{i}");
        }
        assert_eq!(count([false; 300]), [255, 0]);
        assert_eq!(chosen(&[255; 9], 640).count(), 640);
    }

    #[test]
    fn gray_has_no_details() {
        let mut details = [vec![0; 64], vec![0; 16], vec![0; 16]];
        for channel in [Channel::Blue, Channel::Red] {
            let mut average = [0; 16];
            split_all(channel, &[128; 64], 8, &mut average, &mut details);
            assert_eq!(average, [128; 16]);
        }
        assert!(details.iter().flatten().all(|&detail| detail == 128));
    }
}
