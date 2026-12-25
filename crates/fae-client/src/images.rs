//! Images in the chat, and the faces of people. Other people send them, so they can be anything.

use egui::ColorImage;
use image::codecs::jpeg::JpegEncoder;
use image::{DynamicImage, ImageFormat, ImageReader, Limits, RgbaImage};
use std::io::Cursor;

/// The desktop takes no larger files.
const LARGEST: usize = 1 << 20;

/// Larger ones than this only show smaller anyway. In pixels.
const WIDEST: u32 = 2560;

/// More than any camera makes. A small file can say that it is much larger.
const MOST_PIXELS: u32 = 16_384;
const MOST_BYTES: u64 = 512 << 20;

const QUALITY: u8 = 85;

fn read(file: &[u8]) -> Option<DynamicImage> {
    let mut reader = ImageReader::new(Cursor::new(file))
        .with_guessed_format()
        .ok()?;
    let mut limits = Limits::default();
    limits.max_image_width = Some(MOST_PIXELS);
    limits.max_image_height = Some(MOST_PIXELS);
    limits.max_alloc = Some(MOST_BYTES);
    reader.limits(limits);
    reader.decode().ok()
}

/// At most this large, for showing it.
pub fn show(file: &[u8], most: u32) -> Option<ColorImage> {
    let image = no_larger(read(file)?, most).into_rgba8();
    let size = [image.width() as usize, image.height() as usize];
    Some(ColorImage::from_rgba_unmultiplied(size, &image))
}

fn no_larger(image: DynamicImage, most: u32) -> DynamicImage {
    if image.width().max(image.height()) > most {
        image.thumbnail(most, most)
    } else {
        image
    }
}

/// How wide the small picture of a desktop is in its file. It shows half as large, for screens
/// with two pixels for one.
const PREVIEW: u32 = 192;

/// Makes a file with a small picture of a desktop.
pub fn preview(desktop: RgbaImage) -> Option<Vec<u8>> {
    write(no_larger(desktop.into(), PREVIEW))
}

/// Makes a file as small as the desktop wants it. This also leaves out where a photo was taken.
/// None if it isn't an image.
pub fn shrink(file: &[u8]) -> Option<Vec<u8>> {
    write(read(file)?)
}

/// The same for one from the clipboard.
pub fn from_clipboard(image: &ColorImage) -> Option<Vec<u8>> {
    let [width, height] = image.resolution().map(|side| side as u32);
    let bytes = image
        .pixels()
        .iter()
        .flat_map(|pixel| pixel.to_srgba_unmultiplied());
    write(RgbaImage::from_raw(width, height, bytes.collect())?.into())
}

fn write(image: DynamicImage) -> Option<Vec<u8>> {
    let mut image = no_larger(image, WIDEST);
    loop {
        let mut file = Cursor::new(Vec::new());
        // Screenshots stay exact if they are small enough.
        image.write_to(&mut file, ImageFormat::Png).ok()?;
        if file.get_ref().len() > LARGEST {
            file = Cursor::new(Vec::new());
            let encoder = JpegEncoder::new_with_quality(&mut file, QUALITY);
            on_white(&image).write_with_encoder(encoder).ok()?;
        }
        if file.get_ref().len() <= LARGEST {
            return Some(file.into_inner());
        }
        image = no_larger(image.clone(), image.width().max(image.height()) * 7 / 10);
    }
}

/// JPEG has no transparent parts.
fn on_white(image: &DynamicImage) -> DynamicImage {
    if !image.color().has_alpha() {
        return image.to_rgb8().into();
    }
    let mut white = RgbaImage::from_pixel(image.width(), image.height(), [255; 4].into());
    image::imageops::overlay(&mut white, &image.to_rgba8(), 0, 0);
    DynamicImage::from(white).into_rgb8().into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn any_image_gets_small_enough() {
        // Noise is the hardest to make small.
        let mut last = 1_u32;
        let noise = RgbaImage::from_fn(3000, 1000, |_, _| {
            last = last.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            last.to_be_bytes().into()
        });
        let file = write(noise.into()).unwrap();
        assert!(file.len() <= LARGEST);
        let shown = show(&file, 640).unwrap();
        assert!(shown.resolution()[0] <= 640 && shown.resolution()[1] > 100);

        let small = ColorImage::filled([4, 3], egui::Color32::RED);
        let file = from_clipboard(&small).unwrap();
        assert_eq!(show(&file, 640).unwrap().pixels(), small.pixels());
        assert_eq!(shrink(&file).unwrap(), file);
        assert!(shrink(b"no image").is_none());
    }
}
