//! Finds how far the picture has moved up or down, such as when someone scrolls. x264 only looks for
//! what has moved a few pixels, unless it knows better.

/// Each row of pixels is cut into pieces this wide, so that something beside the text may stay.
const WIDE: usize = 64;

/// So many pieces are looked for in the last picture.
const PIECES: usize = 64;

/// At least so many of them have to agree.
const AGREE: usize = 6;

/// A piece where all pixels are the same. It could come from anywhere.
const FLAT: u64 = 0;

#[derive(Default)]
pub struct Moved {
    /// What the last picture had, from top to bottom for each column of pieces.
    last: Vec<u64>,
}

impl Moved {
    /// Returns by how many pixels the content was further down in the last picture. 0 if it hasn't
    /// moved or isn't known. `same` has 0 for each block of 16 by 16 pixels that has changed, or is empty.
    pub fn look(
        &mut self,
        luma: &[u8],
        stride: usize,
        [width, height]: [usize; 2],
        same: &[u8],
    ) -> i32 {
        let (columns, across) = (width.div_ceil(WIDE), width.div_ceil(16));
        let mut now = std::mem::take(&mut self.last);
        let is_known = now.len() == columns * height;
        now.resize(columns * height, FLAT);
        let before = if is_known { now.clone() } else { Vec::new() };
        let mut changed = Vec::new();
        for (y, row) in luma.chunks(stride).take(height).enumerate() {
            for (column, piece) in row[..width].chunks(WIDE).enumerate() {
                let first = y / 16 * across + column * (WIDE / 16);
                let blocks = same.get(first..first + piece.len().div_ceil(16));
                if is_known && blocks.is_some_and(|blocks| !blocks.contains(&0)) {
                    continue;
                }
                let place = column * height + y;
                now[place] = sum(piece);
                if is_known && now[place] != FLAT {
                    changed.push(place);
                }
            }
        }
        self.last = now;

        let mut votes: Vec<(i32, usize)> = Vec::new();
        for place in changed.iter().step_by(changed.len() / PIECES + 1) {
            let (column, y) = (place / height, place % height);
            let mut there = (before[column * height..][..height].iter().enumerate())
                .filter(|(_, piece)| **piece == self.last[*place]);
            // Only if there is no doubt.
            if let (Some((from, _)), None) = (there.next(), there.next())
                && from != y
            {
                let by = from as i32 - y as i32;
                match votes.iter_mut().find(|(other, _)| *other == by) {
                    Some((_, count)) => *count += 1,
                    None => votes.push((by, 1)),
                }
            }
        }
        let most = votes.iter().max_by_key(|(_, count)| *count);
        most.map_or(0, |&(by, count)| if count >= AGREE { by } else { 0 })
    }
}

/// Another number for other pixels, almost always.
fn sum(piece: &[u8]) -> u64 {
    let (parts, _) = piece.as_chunks::<8>();
    let parts = parts.iter().map(|part| u64::from_ne_bytes(*part));
    let flat = u64::from_ne_bytes([piece[0]; 8]);
    if parts.clone().all(|part| part == flat) {
        return FLAT;
    }
    parts.fold(1, |sum, part| {
        (sum ^ part)
            .wrapping_mul(0x9e37_79b9_7f4a_7c15)
            .rotate_left(29)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const WIDTH: usize = 320;
    const HEIGHT: usize = 176;

    /// Text that is scrolled by `top`, below a bar and beside a margin that stay.
    fn page(top: usize) -> Vec<u8> {
        let pixel = |x: usize, y: usize| match (x, y) {
            (_, ..32) => (x * 7 + y * 3) as u8,
            (..64, _) => 200,
            _ => {
                let mixed = ((y + top) * 331 + x).wrapping_mul(0x9e37_79b9_7f4a_7c15);
                (mixed >> 56) as u8
            }
        };
        (0..WIDTH * HEIGHT)
            .map(|i| pixel(i % WIDTH, i / WIDTH))
            .collect()
    }

    #[test]
    fn scrolling_is_found() {
        let mut moved = Moved::default();
        let mut look = |page: &[u8]| moved.look(page, WIDTH, [WIDTH, HEIGHT], &[]);
        assert_eq!(look(&page(100)), 0);
        assert_eq!(look(&page(148)), 48);
        assert_eq!(look(&page(148)), 0);
        assert_eq!(look(&page(41)), -107);
        // Nothing of it was there before.
        assert_eq!(look(&page(5000)), 0);
        assert_eq!(look(&[7; WIDTH * HEIGHT]), 0);
    }

    #[test]
    fn only_what_has_changed_is_looked_at() {
        let mut moved = Moved::default();
        let mut same = vec![1; WIDTH / 16 * HEIGHT / 16];
        moved.look(&page(100), WIDTH, [WIDTH, HEIGHT], &same);
        assert_eq!(moved.look(&page(120), WIDTH, [WIDTH, HEIGHT], &same), 0);
        same[WIDTH / 16 * 2..].fill(0);
        assert_eq!(moved.look(&page(130), WIDTH, [WIDTH, HEIGHT], &same), 30);
    }
}
