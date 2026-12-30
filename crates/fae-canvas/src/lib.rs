//! Draws the desktop without a GPU, for the page for browsers. It only works out the blocks that look
//! different from before.

#[cfg(target_arch = "wasm32")]
mod page;

use bytemuck::cast;
use fae_strips::SIDE;
use std::ops::Range;
use wide::{i16x8, u8x16, u64x2};

/// Where a plane begins, and how many bytes there are from one row to the next.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Plane {
    pub offset: usize,
    pub stride: usize,
}

/// How a decoded picture is kept: Y, U and V.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Shape {
    pub width: usize,
    pub height: usize,
    /// There is a color for each pixel, and not only for every four.
    pub is_full: bool,
    pub planes: [Plane; 3],
    /// Bytes from one color to the next: 2 if U and V take turns.
    pub step: usize,
}

impl Shape {
    /// Whether all of it is in so many bytes, and drawing never reads beyond them.
    fn fits(&self, bytes: usize) -> bool {
        let half = if self.is_full { 1 } else { 2 };
        self.width > 0
            && self.height > 0
            && (self.is_full || (self.width.is_multiple_of(2) && self.height.is_multiple_of(2)))
            && (self.step == 1 || self.step == 2)
            && self.planes.iter().enumerate().all(|(i, plane)| {
                let (columns, rows) = match i {
                    0 => (self.width, self.height),
                    _ => (
                        self.width / half * self.step - (self.step - 1),
                        self.height / half,
                    ),
                };
                plane.stride >= columns
                    && plane.offset + plane.stride * (rows - 1) + columns <= bytes
            })
    }
}

/// A video's newest picture, and the one before.
#[derive(Default)]
struct Video {
    data: Vec<u8>,
    shape: Shape,
    before: Vec<u8>,
    shape_before: Shape,
}

impl Video {
    fn room(&mut self, bytes: usize) -> &mut [u8] {
        std::mem::swap(&mut self.data, &mut self.before);
        self.shape_before = std::mem::take(&mut self.shape);
        self.data.resize(bytes, 0);
        &mut self.data
    }

    fn is_comparable(&self) -> bool {
        self.shape == self.shape_before && self.data.len() == self.before.len()
    }

    /// Marks the blocks where this part of a plane differs from before. A block has `WIDE` bytes and `high`
    /// rows in it.
    fn mark<const WIDE: usize>(
        &self,
        Plane { offset, stride }: Plane,
        (bytes, rows): (usize, usize),
        high: usize,
        old: &mut [bool],
        across: usize,
    ) {
        for y in 0..rows {
            let from = offset + y * stride;
            let [now, before] = [&self.data, &self.before].map(|data| &data[from..][..bytes]);
            let (now, rest) = now.as_chunks::<WIDE>();
            let (before, rest_before) = before.as_chunks::<WIDE>();
            let old = &mut old[y / high * across..][..across];
            for (old, (now, before)) in old.iter_mut().zip(now.iter().zip(before)) {
                *old |= now != before;
            }
            if rest != rest_before {
                old[now.len()] = true;
            }
        }
    }
}

/// What the state of a block has if it only has a color for every four pixels.
const COARSE: u8 = 1;
/// What it has if its original pixels are shown.
const EXACT: u8 = 2;

#[derive(Default)]
pub struct Canvas {
    video: Video,
    details: Video,
    has_details: bool,
    state: Vec<u8>,
    /// Which blocks have to be drawn.
    old: Vec<bool>,
    /// Red, green, blue and 255, of the rows that were drawn last.
    pixels: Vec<u8>,
    /// Which of their blocks have changed, with 1 for each.
    drawn: Vec<u8>,
}

impl Canvas {
    /// Where the next picture of a video goes. Say with `set_video` or `set_details` what is there then.
    pub fn room(&mut self, is_details: bool, bytes: usize) -> &mut [u8] {
        let video = if is_details {
            &mut self.details
        } else {
            &mut self.video
        };
        video.room(bytes)
    }

    /// Returns false if that can't be right.
    pub fn set_video(&mut self, shape: Shape) -> bool {
        if !shape.fits(self.video.data.len()) {
            return false;
        }
        self.video.shape = shape;
        let Shape { width, height, .. } = shape;
        let across = width.div_ceil(SIDE);
        let blocks = across * height.div_ceil(SIDE);
        if !self.video.is_comparable() || self.old.len() != blocks {
            self.old.clear();
            self.old.resize(blocks, true);
            return true;
        }
        let [light, colors @ ..] = shape.planes;
        let old = &mut self.old;
        self.video
            .mark::<SIDE>(light, (width, height), SIDE, old, across);
        if shape.is_full {
            for plane in colors {
                self.video
                    .mark::<SIDE>(plane, (width, height), SIDE, old, across);
            }
        } else if shape.step == 2 {
            let size = (width, height / 2);
            self.video
                .mark::<SIDE>(colors[0], size, SIDE / 2, old, across);
        } else {
            for plane in colors {
                let size = (width / 2, height / 2);
                self.video
                    .mark::<{ SIDE / 2 }>(plane, size, SIDE / 2, old, across);
            }
        }
        true
    }

    /// None if there is only one video. Returns false if that can't be right.
    pub fn set_details(&mut self, shape: Option<Shape>) -> bool {
        let had_details = std::mem::replace(&mut self.has_details, shape.is_some());
        let Some(shape) = shape else {
            if had_details {
                self.old.fill(true);
            }
            return true;
        };
        if shape.is_full || !shape.fits(self.details.data.len()) {
            self.has_details = false;
            return false;
        }
        self.details.shape = shape;
        let Shape { width, height, .. } = shape;
        let across = width.div_ceil(SIDE);
        let is_known = self.old.len() == across * height.div_ceil(SIDE);
        if !had_details || !is_known || !self.details.is_comparable() {
            self.old.fill(true);
            return true;
        }
        let [places, diagonals @ ..] = shape.planes;
        let quarter = (width / 2, height / 2);
        let old = &mut self.old;
        for (right, down) in [
            (0, 0),
            (width / 2, 0),
            (0, height / 2),
            (width / 2, height / 2),
        ] {
            let part = Plane {
                offset: places.offset + down * places.stride + right,
                ..places
            };
            self.details
                .mark::<{ SIDE / 2 }>(part, quarter, SIDE / 2, old, across);
        }
        if shape.step == 2 {
            let size = (width, height / 2);
            self.details
                .mark::<SIDE>(diagonals[0], size, SIDE / 2, old, across);
        } else {
            for plane in diagonals {
                self.details
                    .mark::<{ SIDE / 2 }>(plane, quarter, SIDE / 2, old, across);
            }
        }
        true
    }

    /// Says what each block shows.
    pub fn set_blocks(&mut self, state: &[u8]) {
        if self.state.len() != state.len() {
            self.state = state.to_vec();
            self.old.fill(true);
            return;
        }
        for ((old, before), now) in self.old.iter_mut().zip(&mut self.state).zip(state) {
            *old |= std::mem::replace(before, *now) != *now;
        }
    }

    /// Works out what has to be drawn again in some rows of blocks, and returns which blocks of them that
    /// are, with 1 for each. A few rows at a time stay in the CPU's cache until they are shown.
    pub fn draw(&mut self, rows: Range<usize>) -> &[u8] {
        let shape = self.video.shape;
        let across = shape.width.div_ceil(SIDE);
        self.drawn.clear();
        self.drawn.resize(across * rows.len(), 0);
        self.pixels.resize(shape.width * SIDE * rows.len() * 4, 255);
        let details = &self.details.shape;
        let is_right = !self.has_details
            || shape.is_full
            || (details.width, details.height) == (shape.width, shape.height);
        if shape.width == 0 || self.state.len() != self.old.len() || !is_right {
            return &self.drawn;
        }
        let mut lines = self.pixels.chunks_mut(shape.width * SIDE * 4);
        for (row, pixels) in rows.clone().zip(&mut lines) {
            for column in 0..across {
                let block = row * across + column;
                let Some(old) = self.old.get_mut(block) else {
                    break;
                };
                let state = self.state[block];
                if !std::mem::take(old) || state & EXACT != 0 {
                    continue;
                }
                self.drawn[block - rows.start * across] = 1;
                let place = (column * SIDE, row * SIDE);
                if shape.is_full {
                    draw_full(&self.video, place, pixels);
                } else {
                    let details =
                        (self.has_details && state & COARSE == 0).then_some(&self.details);
                    draw_block(&self.video, details, place, pixels);
                }
            }
        }
        &self.drawn
    }

    /// Those of the rows that were drawn last. Where nothing has changed, they are wrong.
    pub fn pixels(&self) -> &[u8] {
        &self.pixels
    }
}

/// Colors have this many bits after the point while they are worked out.
const BITS: u32 = 6;

/// What `mul_scale_round`, which divides by 2^15, needs for this factor if the other number is
/// `shift` bits to the left. That keeps as much as 16 bits can.
const fn fixed(factor: f64, shift: u32) -> i16x8 {
    let value = factor * 255.0 * (1_u32 << (BITS + 15 - shift)) as f64;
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

/// What the color adds to red, green and blue.
type Tint = [i16x8; 3];

/// U and V are 0 where there is no color.
fn tint([u, v]: [i16x8; 2]) -> Tint {
    let [u, v]: [i16x8; 2] = [u << 8, v << 8];
    [
        v.mul_scale_round(RED_FROM_V),
        u.mul_scale_round(GREEN_FROM_U) + v.mul_scale_round(GREEN_FROM_V),
        u.mul_scale_round(BLUE_FROM_U),
    ]
}

fn centered(values: [u8; 8]) -> i16x8 {
    // As one number, because the compiler moves them one by one otherwise.
    let values = u64x2::splat(u64::from_ne_bytes(values));
    i16x8::from_u8x16_low(cast(values)) - i16x8::splat(128)
}

fn show(light: [u8; SIDE], [left, right]: &[Tint; 2], pixels: &mut [u8]) {
    let light = u8x16::from_array(light);
    let [first, second] =
        [i16x8::from_u8x16_low(light), i16x8::from_u8x16_high(light)].map(|light| {
            let light: i16x8 = (light - i16x8::splat(16)) << 7;
            // The rest makes it round to the nearest number.
            light.mul_scale_round(LIGHT) + i16x8::splat(1 << (BITS - 1))
        });
    let [red, green, blue] = std::array::from_fn(|i| {
        let first: i16x8 = first.saturating_add(left[i]) >> BITS;
        let second: i16x8 = second.saturating_add(right[i]) >> BITS;
        u8x16::narrow_i16x8(first, second)
    });
    let full = u8x16::splat(255);
    let halves = |low, high| [cast::<u8x16, i16x8>(low), cast(high)];
    let red_green = halves(red.interleave_low(green), red.interleave_high(green));
    let blue_full = halves(blue.interleave_low(full), blue.interleave_high(full));
    let all = [
        red_green[0].interleave_low(blue_full[0]),
        red_green[0].interleave_high(blue_full[0]),
        red_green[1].interleave_low(blue_full[1]),
        red_green[1].interleave_high(blue_full[1]),
    ];
    let (parts, _) = pixels.as_chunks_mut::<16>();
    if let [first, second, third, fourth] = parts {
        // One by one, because WebAssembly calls a function to copy them together.
        *first = cast(all[0]);
        *second = cast(all[1]);
        *third = cast(all[2]);
        *fourth = cast(all[3]);
    } else {
        // At the right edge.
        let all: [u8; SIDE * 4] = cast(all);
        pixels.copy_from_slice(&all[..pixels.len()]);
    }
}

/// Takes `count` values, `step` bytes from each other.
fn take<const COUNT: usize>(data: &[u8], from: usize, count: usize, step: usize) -> [u8; COUNT] {
    if step == 1 && count == COUNT {
        return *data[from..].first_chunk().expect("it was checked");
    }
    let mut values = [0; COUNT];
    let there = data[from..].iter().step_by(step);
    for (value, there) in values.iter_mut().zip(there).take(count) {
        *value = *there;
    }
    values
}

/// `pixels` has the row of blocks where this one is.
fn draw_full(Video { data, shape, .. }: &Video, (left, top): (usize, usize), pixels: &mut [u8]) {
    let count = SIDE.min(shape.width - left);
    for y in top..(top + SIDE).min(shape.height) {
        let [light, colors @ ..] = shape
            .planes
            .map(|plane| take::<SIDE>(data, plane.offset + y * plane.stride + left, count, 1));
        let [u, v] = colors.map(|values| {
            let (halves, _) = values.as_chunks::<8>();
            [centered(halves[0]), centered(halves[1])]
        });
        let to = ((y - top) * shape.width + left) * 4;
        let tints = [tint([u[0], v[0]]), tint([u[1], v[1]])];
        show(light, &tints, &mut pixels[to..][..count * 4]);
    }
}

fn draw_block(
    Video { data, shape, .. }: &Video,
    details: Option<&Video>,
    (left, top): (usize, usize),
    pixels: &mut [u8],
) {
    let (width, height) = (shape.width, shape.height);
    let count = SIDE.min(width - left);
    let [light, colors @ ..] = shape.planes;
    for y in (top..(top + SIDE).min(height)).step_by(2) {
        let average = |plane: Plane, y: usize| {
            let from = plane.offset + y * plane.stride + left / 2 * shape.step;
            centered(take(data, from, count / 2, shape.step))
        };
        let averages = colors.map(|plane| average(plane, y / 2));
        let tints = match details {
            None => {
                let last = (top + SIDE).min(height) / 2 - 1;
                let others = [(y / 2).max(top / 2 + 1) - 1, (y / 2 + 1).min(last)];
                others.map(|other| {
                    let [u, v]: [_; 2] = std::array::from_fn(|i| {
                        blend(averages[i], average(colors[i], other), count / 2)
                    });
                    [tint([u[0], v[0]]), tint([u[1], v[1]])]
                })
            }
            Some(Video { data, shape, .. }) => {
                let [places, diagonals @ ..] = shape.planes;
                let part = |from, step| centered(take(data, from, count / 2, step));
                let across = places.offset + y / 2 * places.stride + left / 2;
                let down = across + height / 2 * places.stride;
                // For U and V, the two rows, and in each the left and the right half.
                let [u, v]: [_; 2] = std::array::from_fn(|i| {
                    let place = diagonals[i];
                    let diagonal = place.offset + y / 2 * place.stride + left / 2 * shape.step;
                    merge(
                        averages[i],
                        part(across + i * width / 2, 1),
                        part(down + i * width / 2, 1),
                        part(diagonal, shape.step),
                    )
                });
                std::array::from_fn(|row| {
                    std::array::from_fn(|half| tint([u[row][half], v[row][half]]))
                })
            }
        };
        for (y, tint) in (y..).zip(&tints) {
            let light = take(data, light.offset + y * light.stride + left, count, 1);
            let to = ((y - top) * width + left) * 4;
            show(light, tint, &mut pixels[to..][..count * 4]);
        }
    }
}

/// The left and the right half of a row of colors, where four pixels share one, blended with those next
/// to them in the same block. `far` is the row above or below, and `count` is how many there are.
/// The page does the same on the GPU.
fn blend(near: i16x8, far: i16x8, count: usize) -> [i16x8; 2] {
    let mixed = near * i16x8::splat(3) + far;
    let values = mixed.to_array();
    let last = count - 1;
    let [left, right]: [i16x8; 2] = [
        std::array::from_fn(|i: usize| values[i.saturating_sub(1)]).into(),
        std::array::from_fn(|i: usize| values[(i + 1).min(last)]).into(),
    ];
    let own = mixed * i16x8::splat(3) + i16x8::splat(8);
    let (even, odd): (i16x8, i16x8) = ((own + left) >> 4, (own + right) >> 4);
    [even.interleave_low(odd), even.interleave_high(odd)]
}

/// The opposite of how the server splits colors, in the two rows that share these.
fn merge(average: i16x8, across: i16x8, down: i16x8, diagonal: i16x8) -> [[i16x8; 2]; 2] {
    let row = |average: i16x8, across: i16x8| {
        let limited = |color: i16x8| color.max(i16x8::splat(-128)).min(i16x8::splat(127));
        let (even, odd) = (limited(average + across), limited(average - across));
        [even.interleave_low(odd), even.interleave_high(odd)]
    };
    [
        row(average + down, across + diagonal),
        row(average - down, across - diagonal),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    const WIDTH: usize = 38;
    const HEIGHT: usize = 20;

    /// With gaps between rows, and with U and V apart or in turns.
    fn shape(is_full: bool, step: usize) -> Shape {
        let stride = if is_full { 40 } else { 20 * step };
        let rows = if is_full { HEIGHT } else { HEIGHT / 2 };
        let u = 40 * HEIGHT;
        let v = if step == 2 { u + 1 } else { u + stride * rows };
        Shape {
            width: WIDTH,
            height: HEIGHT,
            is_full,
            planes: [(0, 40), (u, stride), (v, stride)]
                .map(|(offset, stride)| Plane { offset, stride }),
            step,
        }
    }

    fn noise(seed: &mut u32, bytes: usize) -> Vec<u8> {
        let mut next = || {
            *seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (*seed >> 24) as u8
        };
        (0..bytes).map(|_| next()).collect()
    }

    fn put(canvas: &mut Canvas, is_details: bool, data: &[u8], shape: Shape) {
        canvas.room(is_details, data.len()).copy_from_slice(data);
        assert!(if is_details {
            canvas.set_details(Some(shape))
        } else {
            canvas.set_video(shape)
        });
    }

    #[test]
    fn colors_are_right() {
        let mut seed = 1;
        for (is_full, step, has_details) in [
            (true, 1, false),
            (false, 1, false),
            (false, 2, false),
            (false, 1, true),
            (false, 2, true),
        ] {
            let shape = shape(is_full, step);
            let [video, details] = [(); 2].map(|()| noise(&mut seed, 40 * HEIGHT * 3));
            let mut canvas = Canvas::default();
            put(&mut canvas, false, &video, shape);
            if has_details {
                put(&mut canvas, true, &details, shape);
            }
            // The second block has only average colors, and the last one its original pixels.
            canvas.set_blocks(&[0, COARSE, 0, 0, 0, EXACT]);
            let mut pixels = Vec::new();
            for (row, drawn) in [[1, 1, 1], [1, 1, 0]].into_iter().enumerate() {
                assert_eq!(canvas.draw(row..row + 1), drawn);
                pixels.extend_from_slice(canvas.pixels());
            }
            let value = |data: &[u8], plane: usize, x: usize, y: usize| {
                let step = if plane == 0 { 1 } else { step };
                let Plane { offset, stride } = shape.planes[plane];
                f64::from(data[offset + y * stride + x * step])
            };
            for (i, pixel) in pixels.as_chunks::<4>().0.iter().enumerate() {
                let (x, y) = (i % WIDTH, i / WIDTH);
                if x >= 32 && y >= 16 || y >= HEIGHT {
                    continue;
                }
                let half = if is_full { 1 } else { 2 };
                let [u, v] = [0, 1].map(|which| {
                    let average = value(&video, 1 + which, x / half, y / half);
                    if is_full {
                        return average - 128.0;
                    }
                    if !has_details || (x / 16 == 1 && y < 16) {
                        let near_and_far = |at: usize, size: usize| {
                            let near = at / 2;
                            let first = near / 8 * 8;
                            let far = if at.is_multiple_of(2) {
                                near.max(first + 1) - 1
                            } else {
                                (near + 1).min((first + 8).min(size / 2) - 1)
                            };
                            [(near, 3.0), (far, 1.0)]
                        };
                        let mut sum = 8.0;
                        for (y, part) in near_and_far(y, HEIGHT) {
                            for (x, other) in near_and_far(x, WIDTH) {
                                sum += part * other * value(&video, 1 + which, x, y);
                            }
                        }
                        return (sum / 16.0).floor() - 128.0;
                    }
                    let [across, down] = [x, y].map(|at| if at % 2 == 0 { 1.0 } else { -1.0 });
                    let place = x / 2 + which * WIDTH / 2;
                    let detail = |plane, x, y| value(&details, plane, x, y) - 128.0;
                    let color = average
                        + across * detail(0, place, y / 2)
                        + down * detail(0, place, y / 2 + HEIGHT / 2)
                        + across * down * detail(1 + which, x / 2, y / 2);
                    color.clamp(0.0, 255.0) - 128.0
                });
                let light = (value(&video, 0, x, y) - 16.0) / 219.0;
                let wanted = [
                    light + 1.5748 * v / 224.0,
                    light - 0.1873 * u / 224.0 - 0.4681 * v / 224.0,
                    light + 1.8556 * u / 224.0,
                ];
                for (shown, wanted) in pixel.iter().zip(wanted) {
                    let off = f64::from(*shown) - (wanted * 255.0).clamp(0.0, 255.0);
                    assert!(off.abs() <= 0.54, "{x} {y}: {off}");
                }
                assert_eq!(pixel[3], 255);
            }
        }
    }

    #[test]
    fn only_what_changed_is_drawn_again() {
        for step in [1, 2] {
            let shape = shape(false, step);
            let mut canvas = Canvas::default();
            let mut both = [(); 2].map(|()| vec![9; 40 * HEIGHT * 3 / 2]);
            let mut drawn = |change: &dyn Fn(&mut [Vec<u8>; 2]), state: [u8; 6]| {
                change(&mut both);
                put(&mut canvas, false, &both[0], shape);
                put(&mut canvas, true, &both[1], shape);
                canvas.set_blocks(&state);
                canvas.draw(0..2).to_vec()
            };
            assert_eq!(drawn(&|_| {}, [0; 6]), [1; 6]);
            assert_eq!(drawn(&|_| {}, [0; 6]), [0; 6]);
            // The light of the first and the last block.
            let light = |both: &mut [Vec<u8>; 2]| {
                both[0][15] = 1;
                both[0][40 * 19 + 37] = 1;
            };
            assert_eq!(drawn(&light, [0; 6]), [1, 0, 0, 0, 0, 1]);
            // The last V, and what is beyond the edge.
            let last = |both: &mut [Vec<u8>; 2]| {
                let v = shape.planes[2];
                both[0][v.offset + 9 * v.stride + 18 * step] = 1;
                both[0][38] = 1;
            };
            assert_eq!(drawn(&last, [0; 6]), [0, 0, 0, 0, 0, 1]);
            // How U differs down in the second block, and V across in the one below.
            let details = |both: &mut [Vec<u8>; 2]| {
                both[1][40 * 10 + 8] = 1;
                both[1][40 * 8 + 19 + 8] = 1;
            };
            assert_eq!(drawn(&details, [0; 6]), [0, 1, 0, 0, 1, 0]);
            assert_eq!(drawn(&|_| {}, [0, 0, 1, 2, 0, 0]), [0, 0, 1, 0, 0, 0]);
            assert_eq!(drawn(&|_| {}, [0; 6]), [0, 0, 1, 1, 0, 0]);
        }
    }

    #[test]
    fn impossible_shapes_are_refused() {
        let mut canvas = Canvas::default();
        let good = shape(false, 1);
        canvas.room(false, 40 * HEIGHT * 3 / 2);
        assert!(!canvas.set_video(Shape {
            height: HEIGHT + 2,
            ..good
        }));
        assert!(!canvas.set_video(Shape { width: 0, ..good }));
        assert!(!canvas.set_video(Shape {
            width: WIDTH - 1,
            ..good
        }));
        assert!(canvas.draw(0..2).is_empty());
        assert!(canvas.set_video(good));
        assert!(!canvas.set_details(Some(good)));
    }
}
