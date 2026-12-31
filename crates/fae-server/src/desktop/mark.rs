//! The watermark: whose picture this is, all over it. It is drawn into the video here, because
//! people could remove one that their client draws.

use super::letters::{Letters, Side};
use super::system::computer;
use super::{Size, hidden};
use std::ops::Range;
use std::sync::Arc;
use time::{Date, OffsetDateTime};

/// Compared to the desktop's height, and never outside these limits.
const TEXT: f32 = 1.0 / 36.0;
const SMALLEST: f32 = 18.0;
const LARGEST: f32 = 60.0;

/// How much the text rises, in radians. Text in the desktop doesn't, so both stay readable.
const SLOPE: f32 = 0.35;

/// How much of the picture the text covers, from 0 to 255. One line of it is black and the next one
/// white, so that one of them shows on everything.
const COVER: f32 = 28.0;

/// What someone has in their picture.
#[derive(Debug, Clone, PartialEq)]
pub enum Watermark {
    /// Their name.
    Shown(Arc<str>),
    /// The pattern of this number.
    Hidden(u64),
}

pub struct Mark {
    kind: Watermark,
    date: Date,
    size: Size,
    /// Of the part that repeats in both directions.
    pub width: usize,
    pub height: usize,
    /// How light it is, already multiplied by how much it covers, and that. Both have a number for
    /// each byte of a picture, because the CPU is much faster then.
    light: Vec<[u8; 4]>,
    cover: Vec<[u8; 4]>,
    /// Which of its pixels cover anything, in each line.
    covered: Vec<Range<usize>>,
}

impl Mark {
    /// The last one, unless it isn't right anymore.
    pub fn renew(last: Option<Arc<Self>>, kind: &Watermark, size: Size) -> Arc<Self> {
        let date = OffsetDateTime::now_utc().date();
        let is_right =
            |last: &Arc<Self>| last.kind == *kind && last.date == date && last.size == size;
        let last = last.filter(is_right);
        last.unwrap_or_else(|| Arc::new(Self::new(kind, date, size)))
    }

    fn new(kind: &Watermark, date: Date, size: Size) -> Self {
        let (width, light, cover) = match kind {
            Watermark::Shown(name) => show(name, date, size),
            Watermark::Hidden(number) => {
                // All pixels lose one step, and those that aren't dark get it back.
                let light = hidden::pattern(*number).into_iter();
                let light = light.map(|value| [u8::from(value <= 0); 4]).collect();
                (hidden::SIDE, light, vec![[1; 4]; hidden::SIDE.pow(2)])
            }
        };
        let covered = cover.chunks_exact(width).map(|line| {
            let first = line.iter().position(|pixel| pixel[0] > 0);
            let last = line.iter().rposition(|pixel| pixel[0] > 0);
            first
                .zip(last)
                .map_or(0..0, |(first, last)| first..last + 1)
        });
        Self {
            kind: kind.clone(),
            date,
            size,
            width,
            height: cover.len() / width,
            covered: covered.collect(),
            light,
            cover,
        }
    }

    /// Draws it over a picture. Each pixel is blue, green, red and an unused byte.
    pub fn draw(&self, picture: &mut [u8], size: Size) {
        for (y, pixels) in picture
            .chunks_exact_mut(usize::from(size.width) * 4)
            .enumerate()
        {
            let y = y % self.height;
            let covered = self.covered[y].clone();
            let line = y * self.width;
            let light = self.light[line..][covered.clone()].as_flattened();
            let cover = self.cover[line..][covered.clone()].as_flattened();
            for part in pixels.chunks_mut(self.width * 4) {
                let part = part.get_mut(covered.start * 4..).unwrap_or_default();
                for ((value, light), cover) in part.iter_mut().zip(light).zip(cover) {
                    // Rounded up, so that the rest and the light together fit.
                    let hidden = (u16::from(*value) * u16::from(*cover)).div_ceil(256);
                    *value = *value - hidden as u8 + light;
                }
            }
        }
    }

    /// For a GPU. Each pixel is blue, green, red and alpha, already multiplied by that.
    pub fn pixels(&self) -> Vec<u8> {
        let both = self.light.iter().zip(&self.cover);
        both.flat_map(|([blue, green, red, _], [.., alpha])| [*blue, *green, *red, *alpha])
            .collect()
    }
}

/// The name with the computer and the date: how wide the part is that repeats, its light and its
/// cover.
fn show(name: &str, date: Date, size: Size) -> (usize, Vec<[u8; 4]>, Vec<[u8; 4]>) {
    let height = (f32::from(size.height) * TEXT).clamp(SMALLEST, LARGEST);
    let text = format!("{name}\n{}, {date}", computer());
    let text = Letters::write(&text, height, 1.25, Side::Middle);
    let (sin, cos) = SLOPE.sin_cos();
    let (across, down) = (text.width as f32, text.height as f32);
    let width = across * cos + down * sin + height * 2.0;
    // Twice, because every other line begins in the middle.
    let height = (across * sin + down * cos + height) * 2.0;
    let (width, height) = (width as usize, height as usize);
    let mut cover = vec![[0; 4]; width * height];
    for (y, line) in cover.chunks_exact_mut(width).enumerate() {
        // The upper half has one whole black text, and the lower one the ends of two white ones.
        let is_lower = y >= height / 2;
        let y = (y % (height / 2)) as f32 - height as f32 / 4.0;
        for (x, pixel) in line.iter_mut().enumerate() {
            let x = if is_lower { (x + width / 2) % width } else { x };
            let x = x as f32 - width as f32 / 2.0;
            let place = (x * cos - y * sin, x * sin + y * cos);
            let much = text.at(place.0 + across / 2.0, place.1 + down / 2.0);
            *pixel = [(much * COVER).round() as u8; 4];
        }
    }
    let mut light = cover.clone();
    light[..width * (height / 2)].fill([0; 4]);
    (width, light, cover)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIZE: Size = Size {
        width: 1280,
        height: 800,
    };

    fn on(shade: u8, mark: &Mark) -> Vec<u8> {
        let mut picture = vec![shade; 1280 * 800 * 4];
        mark.draw(&mut picture, SIZE);
        picture
    }

    #[test]
    fn it_shows_on_everything_without_hiding_it() {
        let mark = Mark::renew(None, &Watermark::Shown("Zoë".into()), SIZE);
        for shade in [0, 128, 255] {
            let picture = on(shade, &mark);
            let differs = |by: u8| {
                picture
                    .iter()
                    .filter(|old| old.abs_diff(shade) >= by)
                    .count()
            };
            let share = differs(10) as f32 / picture.len() as f32;
            assert!((0.01..0.1).contains(&share), "{shade}: {share}");
            assert_eq!(differs(30), 0, "{shade}");
        }
    }

    #[test]
    fn it_only_changes_when_it_has_to() {
        let mark = Mark::renew(None, &Watermark::Shown("Zoë".into()), SIZE);
        let same = Mark::renew(
            Some(Arc::clone(&mark)),
            &Watermark::Shown("Zoë".into()),
            SIZE,
        );
        assert!(Arc::ptr_eq(&mark, &same));
        let other = Mark::renew(Some(same), &Watermark::Shown("Ana".into()), SIZE);
        assert!(on(255, &mark) != on(255, &other));
    }

    #[test]
    fn a_hidden_one_changes_nothing_by_more_than_a_step() {
        let mark = Mark::renew(None, &Watermark::Hidden(7), SIZE);
        for shade in [1, 40, 128, 255] {
            let picture = on(shade, &mark);
            let darker = picture.iter().filter(|value| **value == shade - 1).count();
            let same = picture.iter().filter(|value| **value == shade).count();
            assert_eq!(darker + same, picture.len());
            assert!(darker > picture.len() / 3 && same > picture.len() / 3);
        }
    }
}
