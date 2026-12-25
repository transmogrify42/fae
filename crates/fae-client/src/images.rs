//! Images in the chat, and the faces of people. Other people send them, so they can be anything.

use crate::session::CursorImage;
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

/// Makes a cursor smaller by this factor.
pub fn shrink_cursor(cursor: CursorImage, by: f64) -> CursorImage {
    let shorter = |side: u16| (f64::from(side) / by).round() as u16;
    let (width, height) = (shorter(cursor.width), shorter(cursor.height));
    let old = (cursor.width.into(), cursor.height.into());
    if width == 0 || height == 0 {
        return cursor;
    }
    let mut pixels = cursor.pixels.clone();
    // Transparent pixels have no color that others could mix with.
    for pixel in pixels.as_chunks_mut::<4>().0 {
        let alpha = u16::from(pixel[3]);
        for color in &mut pixel[..3] {
            *color = (u16::from(*color) * alpha / 255) as u8;
        }
    }
    let Some(image) = RgbaImage::from_raw(old.0, old.1, pixels) else {
        return cursor;
    };
    let mut image = image::imageops::resize(
        &image,
        width.into(),
        height.into(),
        image::imageops::FilterType::Triangle,
    );
    for pixel in image.pixels_mut() {
        let alpha = u16::from(pixel[3]).max(1);
        for color in &mut pixel.0[..3] {
            *color = (u16::from(*color) * 255 / alpha).min(255) as u8;
        }
    }
    let hotspot = |place: u16, side: u16| ((f64::from(place) / by) as u16).min(side - 1);
    CursorImage {
        width,
        height,
        hotspot: (
            hotspot(cursor.hotspot.0, width),
            hotspot(cursor.hotspot.1, height),
        ),
        pixels: image.into_raw(),
    }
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
    fn a_smaller_cursor_keeps_its_colors() {
        // The left half is white, and the right half is transparent.
        let row = |x: usize| if x < 4 { [255; 4] } else { [0; 4] };
        let cursor = CursorImage {
            width: 8,
            height: 8,
            hotspot: (7, 2),
            pixels: (0..64).flat_map(|at| row(at % 8)).collect(),
        };
        let small = shrink_cursor(cursor, 2.0);
        assert_eq!((small.width, small.height, small.hotspot), (4, 4, (3, 1)));
        for pixel in small.pixels.as_chunks::<4>().0 {
            let has_color = pixel[3] > 0;
            assert_eq!(pixel[0], if has_color { 255 } else { 0 });
        }
    }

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
