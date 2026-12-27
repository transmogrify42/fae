//! What a card shows. It is small, so that a client can have all of them at once, and search them.

use crate::rich::Rich;
use base64::Engine as _;
use base64::prelude::BASE64_STANDARD;
use fae_protocol::{Kind, Source};
use image::codecs::jpeg::JpegEncoder;
use image::imageops::FilterType;
use image::{DynamicImage, ImageFormat, ImageReader, Limits, Rgb, RgbImage};
use serde::{Deserialize, Serialize};
use std::io::Cursor;

/// Something that was copied, in each of its forms. Images are PNG.
pub type Thing = (Kind, Vec<u8>);
pub type Things = Vec<Thing>;

/// How much of a text a card has, in letters. Searching finds no more than that.
const TEXT: usize = 20_000;

/// The same with its look, which only shows.
const RICH: usize = 2000;

/// The longest address of a link that has a card of its own kind.
const LONGEST_LINK: usize = 2000;

/// The size of the picture on a card, for sharp screens.
const PICTURE: (u32, u32) = (552, 432);

/// The same for the icon of an app.
const ICON: u32 = 132;

/// A picture that is larger in memory isn't shown.
const LARGEST_PICTURE: u64 = 512 << 20;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Face {
    pub text: String,
    /// Only if it has more to show than the text.
    pub rich: Option<Rich>,
    pub link: Option<Link>,
    pub picture: Option<Preview>,
    /// The body has these, one after the other.
    pub parts: Vec<(Kind, usize)>,
    pub source: Source,
    /// The ids of those that it is in.
    pub groups: Vec<String>,
    /// Its owner has changed it, so its id doesn't come from what is in it any more.
    pub is_edited: bool,
}

/// A text that is only an address.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Link {
    /// What the address says about the page. Nobody asks the page itself, because its owner would
    /// see that.
    pub title: String,
    pub host: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Preview {
    /// In Base64.
    pub jpeg: String,
    /// Of the whole picture.
    pub width: u32,
    pub height: u32,
}

impl Preview {
    pub fn jpeg(&self) -> Option<Vec<u8>> {
        BASE64_STANDARD.decode(&self.jpeg).ok()
    }
}

impl Face {
    pub fn new(things: &[Thing], source: Source) -> Self {
        let find = |kind| {
            let mut found = things.iter().filter(move |(one, _)| *one == kind);
            found.next().map(|(_, data)| &data[..])
        };
        let html = find(Kind::RichText).map(String::from_utf8_lossy);
        let rich = html.as_ref().map(|html| Rich::read(html, RICH));
        let text = match find(Kind::Text) {
            Some(text) => String::from_utf8_lossy(text).into_owned(),
            None => rich.as_ref().map_or_else(String::new, Rich::text),
        };
        Self {
            link: link(text.trim(), rich.as_ref()),
            text: text.chars().take(TEXT).collect(),
            rich: rich.filter(|rich| !rich.is_plain() || rich.is_code),
            picture: find(Kind::Image).and_then(picture),
            parts: things
                .iter()
                .map(|(kind, data)| (*kind, data.len()))
                .collect(),
            source,
            groups: Vec::new(),
            is_edited: false,
        }
    }
}

/// All of it in one piece, as [`Face::parts`] describes it.
pub fn body(things: &[Thing]) -> Vec<u8> {
    things.iter().flat_map(|(_, data)| data).copied().collect()
}

/// The other way around. None if they don't belong together.
pub fn parts_of(body: &[u8], parts: &[(Kind, usize)]) -> Option<Things> {
    let mut rest = body;
    let mut things = Vec::new();
    for (kind, size) in parts {
        let (data, after) = rest.split_at_checked(*size)?;
        things.push((*kind, data.to_vec()));
        rest = after;
    }
    rest.is_empty().then_some(things)
}

/// None if there is more than an address in the text.
fn link(text: &str, rich: Option<&Rich>) -> Option<Link> {
    let rest = text
        .strip_prefix("https://")
        .or_else(|| text.strip_prefix("http://"))?;
    if text.len() > LONGEST_LINK || text.contains(char::is_whitespace) {
        return None;
    }
    let (host, path) = rest.split_once(['/', '?', '#']).unwrap_or((rest, ""));
    // Without a name and a password, which can be there.
    let host = host.rsplit('@').next().unwrap_or_default();
    if host.is_empty() {
        return None;
    }
    let host = host.strip_prefix("www.").unwrap_or(host);
    // Some apps bring the title along.
    let named = rich.map(Rich::text);
    let named = named.filter(|named| !named.trim().is_empty() && named.trim() != text);
    let path = path.split(['?', '#']).next().unwrap_or_default();
    let last = path.trim_end_matches('/').rsplit('/').next();
    let last = readable(last.unwrap_or_default());
    let title = named.unwrap_or(if last.is_empty() { host.into() } else { last });
    Some(Link {
        title: title.trim().chars().take(200).collect(),
        host: host.into(),
    })
}

/// The last part of an address, as its author could have written it.
fn readable(part: &str) -> String {
    let mut bytes = Vec::new();
    let mut rest = part.as_bytes();
    while let [first, after @ ..] = rest {
        let hex = after.get(..2).and_then(|hex| str::from_utf8(hex).ok());
        let byte = hex.and_then(|hex| u8::from_str_radix(hex, 16).ok());
        rest = match byte.filter(|_| *first == b'%') {
            Some(byte) => {
                bytes.push(byte);
                &after[2..]
            }
            None => {
                bytes.push(*first);
                after
            }
        };
    }
    let text = String::from_utf8_lossy(&bytes).replace(['_', '-', '+'], " ");
    let text = text.strip_suffix(".html").unwrap_or(&text).trim();
    let mut letters = text.chars();
    let first = letters.next().map(|first| first.to_uppercase().to_string());
    let text = first.unwrap_or_default() + letters.as_str();
    // Many have only a number there.
    if text.contains(char::is_alphabetic) {
        text
    } else {
        String::new()
    }
}

fn open(file: &[u8]) -> Option<DynamicImage> {
    let mut reader = ImageReader::with_format(Cursor::new(file), ImageFormat::Png);
    let mut limits = Limits::default();
    limits.max_alloc = Some(LARGEST_PICTURE);
    reader.limits(limits);
    reader.decode().ok()
}

fn picture(png: &[u8]) -> Option<Preview> {
    let picture = open(png)?;
    let (width, height) = (picture.width(), picture.height());
    // It fills the card, and loses something at two of its sides.
    let (most_width, most_height) = PICTURE;
    let scale = f64::from(most_width) / f64::from(width);
    let scale = scale.max(f64::from(most_height) / f64::from(height));
    let small = if scale < 1.0 {
        let side = |side: u32| ((f64::from(side) * scale).ceil() as u32).max(1);
        // Very long ones only show their beginning.
        let most = |side: u32, most: u32| side.min(most * 4);
        let cut = picture.crop_imm(
            0,
            0,
            most(width, (f64::from(most_width) / scale) as u32 + 1),
            most(height, (f64::from(most_height) / scale) as u32 + 1),
        );
        cut.resize_exact(side(cut.width()), side(cut.height()), FilterType::Triangle)
    } else {
        picture
    };
    // What isn't there is white, like paper.
    let small = small.into_rgba8();
    let mut flat = RgbImage::new(small.width(), small.height());
    for (to, from) in flat.pixels_mut().zip(small.pixels()) {
        let [red, green, blue, alpha] = from.0.map(u32::from);
        *to =
            Rgb([red, green, blue].map(|part| ((part * alpha + 255 * (255 - alpha)) / 255) as u8));
    }
    let mut jpeg = Vec::new();
    JpegEncoder::new_with_quality(&mut jpeg, 82)
        .encode_image(&flat)
        .ok()?;
    Some(Preview {
        jpeg: BASE64_STANDARD.encode(jpeg),
        width,
        height,
    })
}

/// The icon of an app as cards have it.
pub fn small_icon(png: &[u8]) -> Option<Vec<u8>> {
    let icon = open(png)?;
    let icon = if icon.width().max(icon.height()) > ICON {
        icon.resize(ICON, ICON, FilterType::Triangle)
    } else {
        icon
    };
    let mut file = Cursor::new(Vec::new());
    icon.write_to(&mut file, ImageFormat::Png).ok()?;
    Some(file.into_inner())
}

/// For apps without a color of their own.
const GRAY: &str = "#3d4048";

/// The color that an icon has most of, dark enough for white text on it.
pub fn color_of(icon: &[u8]) -> String {
    const HUES: usize = 24;
    let Some(icon) = open(icon) else {
        return String::new();
    };
    // For each hue, its weight and the sums of its colors.
    let mut hues = [[0.0; 4]; HUES];
    let mut all = 0.0;
    for pixel in icon.into_rgba8().pixels() {
        let [red, green, blue, alpha] = pixel.0.map(|part| f64::from(part) / 255.0);
        let (most, least) = (red.max(green).max(blue), red.min(green).min(blue));
        let range = most - least;
        all += alpha;
        if range < 0.12 {
            continue;
        }
        let sixth = if most == red {
            ((green - blue) / range).rem_euclid(6.0)
        } else if most == green {
            (blue - red) / range + 2.0
        } else {
            (red - green) / range + 4.0
        };
        let weight = range * alpha;
        let hue = &mut hues[(sixth / 6.0 * HUES as f64) as usize % HUES];
        for (sum, part) in hue.iter_mut().zip([1.0, red, green, blue]) {
            *sum += part * weight;
        }
    }
    // The ones beside it look almost the same.
    let near = |at: usize| {
        let mut sum = [0.0; 4];
        for hue in [at + HUES - 1, at, at + 1] {
            for (sum, part) in sum.iter_mut().zip(hues[hue % HUES]) {
                *sum += part;
            }
        }
        sum
    };
    let best = (0..HUES)
        .map(near)
        .max_by(|one, other| one[0].total_cmp(&other[0]));
    let [weight, red, green, blue] = best.unwrap_or_default();
    if weight < all * 0.03 {
        return GRAY.into();
    }
    // The mean of many shades is pale, so it gets more of its color.
    let brightest = red.max(green).max(blue);
    let saturation = 1.0 - red.min(green).min(blue) / brightest;
    let more = (saturation * 1.15 + 0.18).min(0.88) / saturation;
    let mut color = [red, green, blue].map(|part| 1.0 - (1.0 - part / brightest) * more);
    // White text on it has a contrast of 5.4 to 1.
    while contrast_with_white(color) < 5.4 {
        color = color.map(|part| part * 0.98);
    }
    let [red, green, blue] = color.map(|part| (part * 255.0).round() as u8);
    format!("#{red:02x}{green:02x}{blue:02x}")
}

/// As the WCAG define it.
fn contrast_with_white(color: [f64; 3]) -> f64 {
    let linear = color.map(|part| {
        if part <= 0.040_45 {
            part / 12.92
        } else {
            ((part + 0.055) / 1.055).powf(2.4)
        }
    });
    1.05 / (0.2126 * linear[0] + 0.7152 * linear[1] + 0.0722 * linear[2] + 0.05)
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{Rgba, RgbaImage};

    fn png(width: u32, height: u32, color: impl Fn(u32, u32) -> [u8; 4]) -> Vec<u8> {
        let image = RgbaImage::from_fn(width, height, |x, y| Rgba(color(x, y)));
        let mut file = Cursor::new(Vec::new());
        image.write_to(&mut file, ImageFormat::Png).unwrap();
        file.into_inner()
    }

    #[test]
    fn links_get_a_title_from_their_address() {
        for (address, title, host) in [
            (
                "https://en.wikipedia.org/wiki/Lift_(force)",
                "Lift (force)",
                "en.wikipedia.org",
            ),
            ("https://www.example.org/", "example.org", "example.org"),
            (
                "http://me:pw@example.org/a/42?x=y",
                "example.org",
                "example.org",
            ),
            (
                "https://example.org/caf%C3%A9-menu.html#top",
                "Café menu",
                "example.org",
            ),
        ] {
            let found = link(address, None).unwrap();
            assert_eq!((&*found.title, &*found.host), (title, host));
        }
        let named = Rich::read("<a href='https://example.org/1'>The <b>first</b></a>", 100);
        assert_eq!(
            link("https://example.org/1", Some(&named)).unwrap().title,
            "The first"
        );
        for text in [
            "see https://example.org",
            "https://a.org b",
            "https://",
            "file:///etc",
        ] {
            assert_eq!(link(text, None), None, "{text}");
        }
    }

    #[test]
    fn pictures_get_small() {
        let large = png(3000, 1500, |x, y| [x as u8, y as u8, 0, 255]);
        let small = picture(&large).unwrap();
        assert_eq!((small.width, small.height), (3000, 1500));
        let small = image::load_from_memory(&small.jpeg().unwrap()).unwrap();
        assert_eq!((small.width(), small.height()), (864, 432));
        // A very long one doesn't stay long.
        let long = picture(&png(1000, 20_000, |_, _| [0, 0, 0, 0])).unwrap();
        let long = image::load_from_memory(&long.jpeg().unwrap())
            .unwrap()
            .into_rgb8();
        assert!(long.width() == 552 && long.height() < 2000);
        assert!(long.get_pixel(5, 5).0.iter().all(|part| *part > 250));
        assert_eq!(picture(b"\x89PNG broken"), None);
    }

    #[test]
    fn the_color_of_an_icon_is_dark_enough_for_white_text() {
        let icon = |color| {
            png(
                16,
                16,
                move |x, _| if x < 8 { color } else { [240, 240, 240, 255] },
            )
        };
        for color in [[90, 170, 250, 255], [255, 230, 60, 255], [200, 20, 20, 255]] {
            let found = color_of(&icon(color));
            let part = |at| f64::from(u8::from_str_radix(&found[at..at + 2], 16).unwrap()) / 255.0;
            let found = [part(1), part(3), part(5)];
            assert!(contrast_with_white(found) >= 4.5, "{found:?}");
            let largest = |color: [f64; 3]| (0..3).max_by(|a, b| color[*a].total_cmp(&color[*b]));
            assert_eq!(
                largest(found),
                largest([0, 1, 2].map(|at| f64::from(color[at])))
            );
        }
        assert_eq!(color_of(&icon([20, 20, 20, 255])), GRAY);
        assert_eq!(color_of(b"no"), "");
    }

    #[test]
    fn a_body_comes_apart_again() {
        let things = vec![
            (Kind::Text, b"abc".to_vec()),
            (Kind::RichText, b"<b>abc".to_vec()),
        ];
        let face = Face::new(&things, Source::default());
        assert_eq!(parts_of(&body(&things), &face.parts), Some(things));
        assert_eq!(parts_of(b"abc", &face.parts), None);
        assert!(face.rich.unwrap().blocks[0].cells[0][0].bold);
    }
}
