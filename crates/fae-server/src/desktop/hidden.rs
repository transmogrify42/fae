//! The watermark that nobody sees: it makes about half of the pixels darker by one step of 255, in small
//! blots. Which ones comes from a random number that each connection gets, and the audit log says
//! whose it was. Here the pattern is made, and found again in a picture that someone has passed on.

use super::Size;
use super::audit::lines;
use serde_json::Value;
use std::collections::HashMap;
use std::path::Path;

/// The pattern repeats after this many pixels, in both directions. A power of two, for the Fourier
/// transform.
pub const SIDE: usize = 512;

/// What the audit log says when someone gets one.
pub const EVENT: &str = "got a hidden watermark";

/// Compared with patterns that nobody has. Below this, a picture says nothing.
const SURE: f32 = 7.0;
const NOBODYS: usize = 32;

/// How far from its place the pattern can be in a photo, in pixels, and the size of the parts
/// that can each be a little elsewhere.
const NEAR: usize = 10;
const PART: usize = 256;

/// Pixels that differ more than this from those around them belong to what is on the screen.
const DETAIL: f32 = 7.0;

/// The pattern of a number, in lines. About one half of it is above zero, and those pixels are darker.
pub fn pattern(number: u64) -> Vec<i32> {
    let mut state = number;
    let noise = std::iter::repeat_with(|| (random(&mut state) >> 54) as i32 - 512);
    let noise: Vec<i32> = noise.take(SIDE * SIDE).collect();
    let small = blur(&blur(&noise, 5), 5);
    let large = blur(&blur(&noise, 13), 13);
    // Without anything larger than the blots. That would show, and get lost in the picture.
    let scale = 13_i64.pow(4);
    let both = small.iter().zip(&large);
    both.map(|(&small, &large)| {
        ((i64::from(large) * 5_i64.pow(4) - i64::from(small) * scale) / scale) as i32
    })
    .collect()
}

/// SplitMix64. The same numbers have to come out in every version of Fae.
fn random(state: &mut u64) -> u64 {
    *state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let mut mixed = *state;
    mixed = (mixed ^ (mixed >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    mixed ^ (mixed >> 31)
}

/// The sum of the square around each pixel, as if the pattern went on at its edges.
fn blur(from: &[i32], width: usize) -> Vec<i32> {
    let half = width / 2;
    let along = |from: &[i32], step: usize, start: usize| -> Vec<i32> {
        let at = |place: usize| from[start + place % SIDE * step];
        let mut sum: i32 = (SIDE - half..=SIDE + half).map(at).sum();
        let next = |place: usize| {
            let now = sum;
            sum += at(place + half + 1) - at(place + SIDE - half);
            now
        };
        (0..SIDE).map(next).collect()
    };
    let lines: Vec<i32> = (0..SIDE).flat_map(|y| along(from, 1, y * SIDE)).collect();
    let columns: Vec<Vec<i32>> = (0..SIDE).map(|x| along(&lines, SIDE, x)).collect();
    let place = |i: usize| columns[i % SIDE][i / SIDE];
    (0..SIDE * SIDE).map(place).collect()
}

/// Someone's watermark, from the audit log.
#[derive(Debug, Clone, PartialEq)]
pub struct Given {
    pub number: u64,
    pub person: String,
    pub owner: String,
    pub desktop: Option<u64>,
    pub time: String,
}

impl Given {
    pub fn all(log: &Path) -> Result<Vec<Self>, String> {
        let read = |line: Value| {
            let text = |name: &str| line[name].as_str().unwrap_or_default().to_owned();
            (line["event"] == EVENT).then(|| Self {
                number: u64::from_str_radix(&text("watermark"), 16).unwrap_or_default(),
                person: text("person"),
                owner: text("owner"),
                desktop: line["desktop"].as_u64(),
                time: text("time"),
            })
        };
        Ok(lines(log)?.filter_map(read).collect())
    }
}

/// Where the screen is in a photo.
pub struct Photo {
    /// The size that the desktop had.
    pub screen: Size,
    /// Of the screen in the photo: the upper left, upper right, lower right and lower left corner.
    pub corners: [(f32, f32); 4],
}

/// How light each pixel is, from 0 to 255.
pub struct Picture {
    pub width: usize,
    pub light: Vec<f32>,
}

impl Picture {
    pub fn load(file: &Path) -> Result<Self, String> {
        let picture = image::open(file).map_err(|reason| reason.to_string())?;
        let picture = picture.into_luma16();
        Ok(Self {
            width: picture.width() as usize,
            light: picture
                .pixels()
                .map(|one| f32::from(one.0[0]) / 257.0)
                .collect(),
        })
    }
}

/// Whose watermark is in the picture. A screenshot can be a part of the screen, but its pixels need
/// to have their size. For anything else, it needs to know where the screen is.
pub fn find<'a>(picture: &Picture, photo: Option<&Photo>, given: &'a [Given]) -> Option<&'a Given> {
    let Some(photo) = photo else {
        return surest(given, &Whole::new(&smooth_out(picture)));
    };
    let straight = smooth_out(&photo.straighten(picture));
    // Much better, but only if everything is in its place.
    surest(given, &Whole::new(&straight)).or_else(|| surest(given, &Parts::new(&straight)))
}

/// Something that says how well the pattern of a number fits.
trait Fits {
    fn score(&self, number: u64) -> f32;
}

fn surest<'a>(given: &'a [Given], picture: &impl Fits) -> Option<&'a Given> {
    // The scores of patterns that nobody has say how much chance alone gives.
    let mut state = 1;
    let chance: Vec<f32> = (0..NOBODYS)
        .map(|_| picture.score(random(&mut state)))
        .collect();
    let average = chance.iter().sum::<f32>() / NOBODYS as f32;
    let spread = chance
        .iter()
        .map(|one| (one - average).powi(2))
        .sum::<f32>();
    let spread = (spread / NOBODYS as f32).sqrt().max(f32::EPSILON);
    let all = given
        .iter()
        .map(|given| (picture.score(given.number), given));
    let best = all.max_by(|(one, _), (other, _)| one.total_cmp(other));
    best.filter(|(score, _)| (score - average) / spread > SURE)
        .map(|(_, given)| given)
}

/// What is left of a picture without what it shows: small differences on even areas.
fn smooth_out(picture: &Picture) -> Picture {
    const AROUND: usize = 4;
    let width = picture.width;
    let height = picture.light.len() / width;
    let one = |i: usize| {
        let (x, y) = (i % width, i / width);
        let here = picture.light[i];
        let (mut sum, mut count, mut all) = (0.0, 0, 0);
        for y in y.saturating_sub(AROUND)..(y + AROUND + 1).min(height) {
            let line = &picture.light[y * width..][..width];
            for light in &line[x.saturating_sub(AROUND)..(x + AROUND + 1).min(width)] {
                let is_like = (light - here).abs() < DETAIL;
                sum += if is_like { *light } else { 0.0 };
                count += usize::from(is_like);
                all += 1;
            }
        }
        // Letters and edges are only like themselves.
        if count * 2 > all {
            here - sum / count as f32
        } else {
            0.0
        }
    };
    Picture {
        width,
        light: (0..picture.light.len()).map(one).collect(),
    }
}

impl Photo {
    /// The screen as it was, without the brightness of the photo.
    fn straighten(&self, photo: &Picture) -> Picture {
        let (width, height) = (
            usize::from(self.screen.width),
            usize::from(self.screen.height),
        );
        let to_photo = self.places(width as f32, height as f32);
        let photo_height = photo.light.len() / photo.width;
        let light = |x: f32, y: f32| {
            let (left, top) = (x.floor(), y.floor());
            if left < 0.0 || top < 0.0 {
                return 0.0;
            }
            let (column, line) = (left as usize, top as usize);
            if column + 1 >= photo.width || line + 1 >= photo_height {
                return 0.0;
            }
            let first = line * photo.width + column;
            let mix =
                |i: usize| photo.light[i] + (photo.light[i + 1] - photo.light[i]) * (x - left);
            mix(first) + (mix(first + photo.width) - mix(first)) * (y - top)
        };
        // Photos have more pixels than the screen, so each one is the average of a few.
        const INSIDE: [f32; 3] = [-1.0 / 3.0, 0.0, 1.0 / 3.0];
        let one = |i: usize| {
            let (x, y) = ((i % width) as f32 + 0.5, (i / width) as f32 + 0.5);
            let spots = INSIDE
                .iter()
                .flat_map(|&down| INSIDE.map(|across| (x + across, y + down)));
            let sum: f32 = spots
                .map(|(x, y)| {
                    let (x, y) = to_photo(x, y);
                    light(x - 0.5, y - 0.5)
                })
                .sum();
            sum / 9.0
        };
        let light: Vec<f32> = (0..width * height).map(one).collect();
        // Noise is smaller than the blots.
        let light = average(&light, width, 1);
        let around = average(&light, width, 24);
        let even = light.iter().zip(&around);
        let light = even.map(|(light, around)| light / (around + 8.0) * 160.0);
        Picture {
            width,
            light: light.collect(),
        }
    }

    /// Turns places on the screen into those in the photo: the projection that puts the corners
    /// of a square where they are in the photo.
    fn places(&self, width: f32, height: f32) -> impl Fn(f32, f32) -> (f32, f32) + use<> {
        let [a, b, c, d] = self.corners;
        let sum = (a.0 - b.0 + c.0 - d.0, a.1 - b.1 + c.1 - d.1);
        let (right, left) = ((b.0 - c.0, b.1 - c.1), (d.0 - c.0, d.1 - c.1));
        let area = right.0 * left.1 - left.0 * right.1;
        let across = (sum.0 * left.1 - left.0 * sum.1) / area;
        let down = (right.0 * sum.1 - sum.0 * right.1) / area;
        let first = (b.0 - a.0 + across * b.0, b.1 - a.1 + across * b.1);
        let second = (d.0 - a.0 + down * d.0, d.1 - a.1 + down * d.1);
        move |x, y| {
            let (x, y) = (x / width, y / height);
            let far = across * x + down * y + 1.0;
            (
                (first.0 * x + second.0 * y + a.0) / far,
                (first.1 * x + second.1 * y + a.1) / far,
            )
        }
    }
}

/// The average of the square around each pixel.
fn average(light: &[f32], width: usize, around: usize) -> Vec<f32> {
    let height = light.len() / width;
    // Of everything above and left of a place.
    let mut sums = vec![0.0_f64; (width + 1) * (height + 1)];
    for y in 0..height {
        let mut line = 0.0;
        for x in 0..width {
            line += f64::from(light[y * width + x]);
            sums[(y + 1) * (width + 1) + x + 1] = sums[y * (width + 1) + x + 1] + line;
        }
    }
    let one = |i: usize| {
        let (x, y) = (i % width, i / width);
        let (left, right) = (x.saturating_sub(around), (x + around + 1).min(width));
        let (top, bottom) = (y.saturating_sub(around), (y + around + 1).min(height));
        let sum = |x: usize, y: usize| sums[y * (width + 1) + x];
        let sum = sum(right, bottom) - sum(left, bottom) - sum(right, top) + sum(left, top);
        (sum / ((right - left) * (bottom - top)) as f64) as f32
    };
    (0..light.len()).map(one).collect()
}

/// A picture that can start anywhere in the pattern. All its repetitions lie on top of each other.
struct Whole(Vec<Complex>);

impl Whole {
    fn new(picture: &Picture) -> Self {
        let mut all = vec![(0.0, 0.0); SIDE * SIDE];
        for (i, light) in picture.light.iter().enumerate() {
            let (x, y) = (i % picture.width, i / picture.width);
            all[y % SIDE * SIDE + x % SIDE].0 += light;
        }
        transform(&mut all, SIDE);
        Self(all)
    }
}

impl Fits for Whole {
    fn score(&self, number: u64) -> f32 {
        let mut pattern: Vec<Complex> = signs(number).map(|sign| (sign, 0.0)).collect();
        transform(&mut pattern, SIDE);
        let fits = compare(&self.0, &pattern, SIDE);
        let best = fits.iter().copied().fold(f32::MIN, f32::max);
        let spread = fits.iter().map(|fit| fit * fit).sum::<f32>() / fits.len() as f32;
        best / spread.sqrt().max(f32::EPSILON)
    }
}

/// Parts of a straightened photo, each with where it begins.
struct Parts(Vec<(usize, usize, Vec<Complex>)>);

impl Parts {
    fn new(picture: &Picture) -> Self {
        let height = picture.light.len() / picture.width;
        let firsts = |length: usize| (0..(length + 1).saturating_sub(PART)).step_by(PART / 2);
        let parts =
            firsts(height).flat_map(|top| firsts(picture.width).map(move |left| (left, top)));
        let part = |(left, top): (usize, usize)| {
            let lines =
                (top..top + PART).map(|y| &picture.light[y * picture.width + left..][..PART]);
            let mut part: Vec<_> = lines.flatten().map(|light| (*light, 0.0)).collect();
            transform(&mut part, PART);
            (left, top, part)
        };
        Self(parts.map(part).collect())
    }
}

impl Fits for Parts {
    /// The average of how well each part fits where it fits best.
    fn score(&self, number: u64) -> f32 {
        let signs: Vec<f32> = signs(number).collect();
        // The pattern repeats after two parts, and they begin after half of one.
        let mut known: HashMap<(usize, usize), Vec<Complex>> = HashMap::new();
        let one = |(left, top, part): &(usize, usize, Vec<Complex>)| {
            let first = (left % SIDE, top % SIDE);
            let pattern = known.entry(first).or_insert_with(|| {
                let at = |i: usize| {
                    let (x, y) = ((first.0 + i % PART) % SIDE, (first.1 + i / PART) % SIDE);
                    (signs[y * SIDE + x], 0.0)
                };
                let mut pattern: Vec<_> = (0..PART * PART).map(at).collect();
                transform(&mut pattern, PART);
                pattern
            });
            let fits = compare(part, pattern, PART);
            let near = (0..NEAR + 1).chain(PART - NEAR..PART);
            let near = near
                .clone()
                .flat_map(|y| near.clone().map(move |x| y * PART + x));
            let best = near.map(|i| fits[i]).fold(f32::MIN, f32::max);
            let spread = fits.iter().map(|fit| fit * fit).sum::<f32>() / fits.len() as f32;
            best / spread.sqrt().max(f32::EPSILON)
        };
        self.0.iter().map(one).sum::<f32>() / self.0.len().max(1) as f32
    }
}

fn signs(number: u64) -> impl Iterator<Item = f32> {
    let pattern = pattern(number).into_iter();
    pattern.map(|value| if value > 0 { -1.0 } else { 1.0 })
}

type Complex = (f32, f32);

/// How well the pattern fits at each place, from the transforms of both.
fn compare(picture: &[Complex], pattern: &[Complex], side: usize) -> Vec<f32> {
    let pairs = picture.iter().zip(pattern);
    // Turned around, so that the same transform goes back.
    let mut both: Vec<Complex> = pairs
        .map(|(a, b)| (a.0 * b.0 + a.1 * b.1, a.0 * b.1 - a.1 * b.0))
        .collect();
    transform(&mut both, side);
    both.into_iter().map(|(real, _)| real).collect()
}

/// The Fourier transform of a square.
fn transform(square: &mut [Complex], side: usize) {
    let turn = |i: usize| (-std::f32::consts::TAU * i as f32 / side as f32).sin_cos();
    let turns: Vec<Complex> = (0..side / 2)
        .map(turn)
        .map(|(sin, cos)| (cos, sin))
        .collect();
    for _ in 0..2 {
        for line in square.chunks_exact_mut(side) {
            transform_line(line, &turns);
        }
        for y in 0..side {
            for x in 0..y {
                square.swap(y * side + x, x * side + y);
            }
        }
    }
}

fn transform_line(line: &mut [Complex], turns: &[Complex]) {
    let bits = line.len().trailing_zeros();
    for i in 0..line.len() {
        let other = i.reverse_bits() >> (usize::BITS - bits);
        if i < other {
            line.swap(i, other);
        }
    }
    let mut half = 1;
    while half < line.len() {
        let step = turns.len() / half;
        for part in line.chunks_exact_mut(half * 2) {
            let (first, second) = part.split_at_mut(half);
            for (i, (a, b)) in first.iter_mut().zip(second).enumerate() {
                let turn = turns[i * step];
                let turned = (b.0 * turn.0 - b.1 * turn.1, b.0 * turn.1 + b.1 * turn.0);
                *b = (a.0 - turned.0, a.1 - turned.1);
                *a = (a.0 + turned.0, a.1 + turned.1);
            }
        }
        half *= 2;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn given(number: u64) -> Given {
        Given {
            number,
            person: format!("Person {number}"),
            owner: "Zoë".into(),
            desktop: Some(1),
            time: String::new(),
        }
    }

    /// An even screen with some noise and the watermark of someone.
    fn screen(number: Option<u64>, (width, height): (usize, usize), shade: f32) -> Picture {
        let pattern = number.map(pattern);
        let mut state = 5;
        let one = |i: usize| {
            let (x, y) = (i % width, i / width);
            let place = y % SIDE * SIDE + x % SIDE;
            let is_dark = pattern.as_ref().is_some_and(|pattern| pattern[place] > 0);
            shade - f32::from(u8::from(is_dark)) + (random(&mut state) % 3) as f32
        };
        Picture {
            width,
            light: (0..width * height).map(one).collect(),
        }
    }

    #[test]
    fn a_part_of_the_screen_says_whose_it_is() {
        let all: Vec<Given> = (105..110).map(given).collect();
        let picture = screen(Some(107), (900, 600), 250.0);
        // From somewhere in the middle.
        let lines = picture.light.as_chunks::<900>().0.iter().skip(77).take(300);
        let part = Picture {
            width: 400,
            light: lines.flat_map(|line| &line[333..733]).copied().collect(),
        };
        assert_eq!(find(&part, None, &all), Some(&all[2]));
        assert_eq!(find(&part, None, &all[3..]), None);
        let without = screen(None, (900, 600), 250.0);
        assert_eq!(find(&without, None, &all), None);
    }

    #[test]
    fn a_photo_from_the_side_says_whose_it_is() {
        let all: Vec<Given> = (102..106).map(given).collect();
        let picture = screen(Some(103), (900, 600), 200.0);
        let corners = [(20.0, 35.0), (880.0, 5.0), (895.0, 590.0), (4.0, 560.0)];
        let photo = Photo {
            screen: Size {
                width: 900,
                height: 600,
            },
            corners,
        };
        // Straightening the other way makes a photo.
        let seen = |x: f32, y: f32| {
            let places = photo.places(900.0, 600.0);
            // Newton, as there is no need for this anywhere else.
            let (mut u, mut v) = (x, y);
            for _ in 0..6 {
                let (at_x, at_y) = places(u, v);
                (u, v) = (u + x - at_x, v + y - at_y);
            }
            (u, v)
        };
        let one = |i: usize| {
            let (x, y) = seen((i % 900) as f32 + 0.5, (i / 900) as f32 + 0.5);
            let is_inside = (0.0..900.0).contains(&x) && (0.0..600.0).contains(&y);
            let light = || picture.light[y as usize * 900 + x as usize];
            if is_inside { light() * 0.7 } else { 10.0 }
        };
        let taken = Picture {
            width: 900,
            light: (0..900 * 600).map(one).collect(),
        };
        assert_eq!(find(&taken, Some(&photo), &all), Some(&all[1]));
    }

    #[test]
    fn patterns_never_change() {
        let sum = |number| {
            let pattern = pattern(number).into_iter();
            pattern.fold(0_u32, |all, value| {
                all.wrapping_mul(31).wrapping_add(value as u32)
            })
        };
        assert_eq!((sum(0), sum(7)), (795_695_614, 2_178_754_028));
        let dark = pattern(3).iter().filter(|value| **value > 0).count();
        assert!((SIDE * SIDE * 2 / 5..SIDE * SIDE * 3 / 5).contains(&dark));
    }
}
