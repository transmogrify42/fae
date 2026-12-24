//! Reads the text in pictures of a screen, on the CPU and without asking anyone else. One network
//! finds the lines, and another one reads them. `models/README.md` says where they are from.

mod pages;

use image::imageops::{FilterType, crop_imm, resize};
use image::{Rgb, RgbImage};
pub use pages::Pages;
use rten::{Model, RunOptions, ThreadPool, ValueOrView};
use rten_tensor::NdTensor;
use rten_tensor::prelude::*;
use std::error::Error;
use std::ops::Range;
use std::sync::Arc;

/// What the network that finds lines gets has to be a multiple of this in both directions.
const STEP: usize = 32;

/// From where on a pixel belongs to a line, and how sure all of them have to be.
const MAY_BE_TEXT: f32 = 0.2;
const IS_TEXT: f32 = 0.4;

/// The network marks a bit less than the letters take.
const GROWTH: f32 = 1.4;

/// The least that can be a letter, in pixels.
const SMALLEST: usize = 8;

/// How high a line has to be for the network that reads.
const HEIGHT: u32 = 48;

/// Longer lines are read in parts. The network's own limit is not far away.
const LONGEST: u32 = 3000;

/// How the two networks want colors: blue, green and red.
const MIDDLE: [f32; 3] = [0.485, 0.456, 0.406];
const SPREAD: [f32; 3] = [0.229, 0.224, 0.225];

/// Rows from the top. Each pixel is blue, green, red and an unused byte.
#[derive(Clone, Copy)]
pub struct Picture<'a> {
    pub pixels: &'a [u8],
    pub width: usize,
}

/// In pixels. The first of the right and of the bottom are outside.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Place {
    pub left: usize,
    pub top: usize,
    pub right: usize,
    pub bottom: usize,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Line {
    pub place: Place,
    pub text: String,
}

pub struct Reader {
    finds: Model,
    reads: Model,
    letters: Vec<&'static str>,
    /// Reading is never urgent, so it stays in the thread that asks.
    alone: RunOptions,
}

impl Reader {
    pub fn new() -> Result<Self, Box<dyn Error>> {
        let alone = RunOptions::default();
        Ok(Self {
            finds: Model::load(include_bytes!("../models/find.onnx").to_vec())?,
            reads: Model::load(include_bytes!("../models/read.onnx").to_vec())?,
            letters: include_str!("../models/letters.txt").split('\n').collect(),
            alone: alone.with_thread_pool(Some(Arc::new(ThreadPool::with_num_threads(1)))),
        })
    }

    /// The places of all lines in these rows, from the top.
    pub fn find(&self, picture: Picture, rows: Range<usize>) -> Result<Vec<Place>, Box<dyn Error>> {
        let (width, height) = (picture.width, rows.len());
        let stride = width * 4;
        let pixels = &picture.pixels[rows.start * stride..rows.end * stride];
        let shape = [1, 3, height, width].map(|size| size.next_multiple_of(STEP));
        let mut input = NdTensor::zeros([1, 3, shape[2], shape[3]]);
        for (y, row) in pixels.chunks_exact(stride).enumerate() {
            for (x, pixel) in row.as_chunks::<4>().0.iter().enumerate() {
                for color in 0..3 {
                    let value = f32::from(pixel[color]) / 255.0;
                    input[[0, color, y, x]] = (value - MIDDLE[color]) / SPREAD[color];
                }
            }
        }
        let marks = self
            .finds
            .run_one(input.view().into(), Some(self.alone.clone()))?;
        let marks: NdTensor<f32, 4> = marks.try_into()?;
        let mark = |x, y| marks[[0, 0, y, x]];
        let mut places = Vec::new();
        for (found, sure) in shapes(width, height, mark) {
            if sure >= IS_TEXT {
                let place = grow(found, width, height);
                places.push(Place {
                    top: place.top + rows.start,
                    bottom: place.bottom + rows.start,
                    ..place
                });
            }
        }
        Ok(places)
    }

    /// What is written there. Empty if it is no text after all.
    pub fn read(&self, picture: Picture, place: Place) -> Result<String, Box<dyn Error>> {
        let (width, height) = (place.right - place.left, place.bottom - place.top);
        let line = RgbImage::from_fn(width as u32, height as u32, |x, y| {
            let at = (place.top + y as usize) * picture.width + place.left + x as usize;
            let [blue, green, red] = [0, 1, 2].map(|color| picture.pixels[at * 4 + color]);
            Rgb([blue, green, red])
        });
        let width = (line.width() * HEIGHT).div_ceil(line.height()).max(HEIGHT);
        let line = resize(&line, width, HEIGHT, FilterType::Triangle);
        let mut text = String::new();
        for left in (0..width).step_by(LONGEST as usize) {
            let part = crop_imm(&line, left, 0, LONGEST.min(width - left), HEIGHT);
            text += &self.letters(&part.to_image())?;
        }
        Ok(text.trim().to_owned())
    }

    fn letters(&self, line: &RgbImage) -> Result<String, Box<dyn Error>> {
        let shape = [1, 3, HEIGHT as usize, line.width() as usize];
        let input = NdTensor::<f32, 4>::from_fn(shape, |[_, color, y, x]| {
            f32::from(line.get_pixel(x as u32, y as u32)[color]) / 127.5 - 1.0
        });
        let input: ValueOrView = input.view().into();
        let guesses = self.reads.run_one(input, Some(self.alone.clone()))?;
        let guesses: NdTensor<f32, 3> = guesses.try_into()?;
        let [_, steps, count] = guesses.shape();
        let mut text = String::new();
        let mut last = 0;
        for step in 0..steps {
            let guess = |letter: &usize| guesses[[0, step, *letter]];
            let best = (0..count).max_by(|one, other| guess(one).total_cmp(&guess(other)));
            let best = best.unwrap_or_default();
            // Zero is for between two letters, and a letter can take several steps.
            if best != last && best > 0 {
                text += self.letters.get(best - 1).copied().unwrap_or(" ");
            }
            last = best;
        }
        Ok(text)
    }
}

/// The parts that belong together, and how sure the network is about them.
fn shapes(width: usize, height: usize, mark: impl Fn(usize, usize) -> f32) -> Vec<(Place, f32)> {
    let mut is_known = vec![false; width * height];
    let mut found = Vec::new();
    let mut next = Vec::new();
    for start in 0..width * height {
        let mut look = |x: usize, y: usize, next: &mut Vec<_>| {
            if x < width && y < height && !is_known[y * width + x] && mark(x, y) > MAY_BE_TEXT {
                is_known[y * width + x] = true;
                next.push((x, y));
            }
        };
        let (x, y) = (start % width, start / width);
        look(x, y, &mut next);
        let mut place = Place {
            left: x,
            top: y,
            right: x + 1,
            bottom: y + 1,
        };
        let (mut sum, mut count) = (0.0, 0);
        while let Some((x, y)) = next.pop() {
            place.left = place.left.min(x);
            place.top = place.top.min(y);
            place.right = place.right.max(x + 1);
            place.bottom = place.bottom.max(y + 1);
            sum += mark(x, y);
            count += 1;
            look(x.wrapping_sub(1), y, &mut next);
            look(x + 1, y, &mut next);
            look(x, y.wrapping_sub(1), &mut next);
            look(x, y + 1, &mut next);
        }
        if count >= SMALLEST {
            found.push((place, sum / count as f32));
        }
    }
    found
}

fn grow(place: Place, width: usize, height: usize) -> Place {
    let across = (place.right - place.left) as f32;
    let down = (place.bottom - place.top) as f32;
    let by = (across * down * GROWTH / (2.0 * (across + down))).round() as usize;
    Place {
        left: place.left.saturating_sub(by),
        top: place.top.saturating_sub(by),
        right: (place.right + by).min(width),
        bottom: (place.bottom + by).min(height),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ab_glyph::{Font, FontRef, PxScale, ScaleFont, point};

    const WIDTH: usize = 700;
    const FONT: &[u8] = include_bytes!("../../fae-client/fonts/atkinson.ttf");

    /// Writes lines 30 pixels apart, from dark to light or the other way around.
    fn write(lines: &[&str], size: f32, is_dark: bool) -> Vec<u8> {
        let back = if is_dark { 30 } else { 250 };
        let mut pixels = vec![back; WIDTH * 4 * 30 * lines.len()];
        let font = FontRef::try_from_slice(FONT).unwrap();
        let font = font.as_scaled(PxScale::from(size));
        for (row, line) in lines.iter().enumerate() {
            let mut x = 20.0;
            for letter in line.chars() {
                let mut glyph = font.scaled_glyph(letter);
                glyph.position = point(x, row as f32 * 30.0 + 20.0);
                x += font.h_advance(glyph.id);
                let Some(shape) = font.outline_glyph(glyph) else {
                    continue;
                };
                let edge = shape.px_bounds().min;
                shape.draw(|x, y, covers| {
                    let at = (edge.y as usize + y as usize) * WIDTH + edge.x as usize + x as usize;
                    let ink = if is_dark { 220.0 } else { 40.0 };
                    let color = f32::from(back) + (ink - f32::from(back)) * covers;
                    pixels[at * 4..at * 4 + 3].fill(color as u8);
                });
            }
        }
        pixels
    }

    #[test]
    fn text_comes_back() {
        let reader = Reader::new().unwrap();
        let lines = [
            "The quick brown fox jumps over the lazy dog, 1234567890 times.",
            "let budget = Budget::new(Instant::now());",
            "Größe, café, señor and façade",
        ];
        for (size, is_dark) in [(14.0, false), (17.0, true)] {
            let pixels = write(&lines, size, is_dark);
            let picture = Picture {
                pixels: &pixels,
                width: WIDTH,
            };
            let places = reader.find(picture, 0..90).unwrap();
            assert_eq!(places.len(), 3, "{places:?}");
            for (place, line) in places.iter().zip(lines) {
                let text = reader.read(picture, *place).unwrap();
                // It can miss a small sign, such as one of two colons.
                let letters = |text: &str| text.replace(|sign: char| !sign.is_alphanumeric(), "");
                assert_eq!(letters(&text), letters(line));
            }
            // Only the second line is there, at the same place.
            let some = reader.find(picture, 28..62).unwrap();
            assert_eq!(some.len(), 1, "{some:?}");
            assert!(some[0].top.abs_diff(places[1].top) <= 3);
        }
    }

    #[test]
    fn nothing_is_read_where_there_is_no_text() {
        let reader = Reader::new().unwrap();
        let pixels = vec![200; WIDTH * 4 * 40];
        let picture = Picture {
            pixels: &pixels,
            width: WIDTH,
        };
        assert_eq!(reader.find(picture, 0..40).unwrap(), []);
        let place = Place {
            left: 0,
            top: 0,
            right: 3,
            bottom: 40,
        };
        assert_eq!(reader.read(picture, place).unwrap(), "");
    }
}
