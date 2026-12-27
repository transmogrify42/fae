//! This computer's clipboard, for text and images to and from a desktop.

mod secret;

use arboard::ImageData;
use fae_protocol::Kind;
use image::{ExtendedColorType, ImageEncoder, ImageFormat, codecs::png};
use std::hash::{DefaultHasher, Hash, Hasher};

/// Something that was copied, in each of its forms. Images are PNG.
pub type Things = Vec<(Kind, Vec<u8>)>;

pub struct Clipboard {
    system: arboard::Clipboard,
    /// Tells apart what is new from what was there the last time.
    known: Option<u64>,
}

impl Clipboard {
    /// None if there is no clipboard here.
    pub fn open() -> Option<Self> {
        Some(Self {
            system: arboard::Clipboard::new().ok()?,
            known: None,
        })
    }

    /// What is on this computer's clipboard. None if that isn't new.
    pub fn look(&mut self) -> Option<Things> {
        let text = self.system.get_text().unwrap_or_default();
        if !text.is_empty() {
            if !self.is_new(&text) {
                return None;
            }
            let html = self.system.get().html().unwrap_or_default();
            let things = [(Kind::Text, text), (Kind::RichText, html)];
            let there = things.into_iter().filter(|(_, text)| !text.is_empty());
            return Some(
                there
                    .map(|(kind, text)| (kind, text.into_bytes()))
                    .collect(),
            );
        }
        let image = self.system.get_image().ok()?;
        self.is_new(&(image.width, image.height, &image.bytes))
            .then(|| write(&image))?
            .map(|image| vec![(Kind::Image, image)])
    }

    /// Whether a password manager has put it there.
    pub fn has_secret(&self) -> bool {
        secret::is_there()
    }

    fn is_new(&mut self, what: &impl Hash) -> bool {
        let mut hasher = DefaultHasher::new();
        what.hash(&mut hasher);
        let known = Some(hasher.finish());
        std::mem::replace(&mut self.known, known) != known
    }

    /// Puts this on the clipboard. Returns whether that worked.
    pub fn keep(&mut self, mut things: Things) -> bool {
        let mut take = |kind| {
            let place = things.iter().position(|(one, _)| *one == kind)?;
            Some(things.swap_remove(place).1)
        };
        let mut text = |kind| take(kind).and_then(|text| String::from_utf8(text).ok());
        let (plain, rich) = (text(Kind::Text), text(Kind::RichText));
        let kept = if let Some(plain) = plain {
            self.is_new(&plain);
            match rich {
                Some(rich) => self.system.set_html(rich, Some(plain)),
                None => self.system.set_text(plain),
            }
        } else if let Some(rich) = rich {
            self.system.set_html(rich, None)
        } else if let Some(image) = take(Kind::Image).and_then(|image| read(&image)) {
            self.is_new(&(image.width, image.height, &image.bytes));
            self.system.set_image(image)
        } else {
            return false;
        };
        kept.is_ok()
    }
}

/// As PNG. It is quick, because someone may be about to paste it.
fn write(image: &ImageData) -> Option<Vec<u8>> {
    let mut png = Vec::new();
    let (quick, filter) = (png::CompressionType::Fast, png::FilterType::Adaptive);
    png::PngEncoder::new_with_quality(&mut png, quick, filter)
        .write_image(
            &image.bytes,
            image.width as u32,
            image.height as u32,
            ExtendedColorType::Rgba8,
        )
        .ok()?;
    Some(png)
}

fn read(png: &[u8]) -> Option<ImageData<'static>> {
    let image = image::load_from_memory_with_format(png, ImageFormat::Png).ok()?;
    let image = image.into_rgba8();
    Some(ImageData {
        width: image.width() as usize,
        height: image.height() as usize,
        bytes: image.into_raw().into(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn images_stay_the_same() {
        let bytes: Vec<u8> = (0..40 * 30 * 4_u32).map(|n| (n * 7 / 3) as u8).collect();
        let image = ImageData {
            width: 40,
            height: 30,
            bytes: bytes.into(),
        };
        let back = read(&write(&image).unwrap()).unwrap();
        assert_eq!((back.width, back.height, back.bytes), (40, 30, image.bytes));
        assert!(read(b"\x89PNG\r\n\x1a\nbroken").is_none());
    }
}
