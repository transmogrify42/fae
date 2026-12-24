//! The picture of the desktop, for the encoders.

use super::Size;
use std::error::Error;
use std::fs::File;
use std::path::Path;

/// Each pixel is blue, green, red and an unused byte.
pub struct Canvas {
    size: Size,
    pixels: Vec<u8>,
}

impl Canvas {
    pub fn new(size: Size) -> Self {
        let pixels = usize::from(size.width) * usize::from(size.height);
        Self {
            size,
            pixels: vec![0; pixels * 4],
        }
    }

    pub fn size(&self) -> Size {
        self.size
    }

    pub fn pixels(&self) -> &[u8] {
        &self.pixels
    }

    /// Puts a part of a row here, as far as there is room. Returns whether that changes anything.
    pub fn put(&mut self, x: i32, y: i32, row: &[u8]) -> bool {
        let (width, height) = (i32::from(self.size.width), i32::from(self.size.height));
        let end = x.saturating_add((row.len() / 4) as i32).min(width);
        let start = x.max(0);
        if !(0..height).contains(&y) || start >= end {
            return false;
        }
        let at = |x: i32| (y as usize * width as usize + x as usize) * 4;
        let new = &row[(start - x) as usize * 4..(end - x) as usize * 4];
        let old = &mut self.pixels[at(start)..at(end)];
        let is_new = old != new;
        if is_new {
            old.copy_from_slice(new);
        }
        is_new
    }

    pub fn save(&self, path: &Path) -> Result<(), Box<dyn Error>> {
        let pixels = self.pixels.as_chunks::<4>().0.iter();
        let pixels: Vec<u8> = pixels
            .flat_map(|&[blue, green, red, _]| [red, green, blue])
            .collect();
        let (width, height) = (self.size.width.into(), self.size.height.into());
        let mut image = png::Encoder::new(File::create(path)?, width, height);
        image.set_color(png::ColorType::Rgb);
        Ok(image.write_header()?.write_image_data(&pixels)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_are_cut_off_at_the_edges() {
        let size = Size {
            width: 4,
            height: 2,
        };
        let mut canvas = Canvas::new(size);
        let row = [1; 12];
        assert!(canvas.put(-1, 0, &row));
        assert!(!canvas.put(-1, 0, &row));
        assert!(canvas.put(3, 1, &row));
        for (x, y) in [(-3, 0), (4, 0), (0, -1), (0, 2)] {
            assert!(!canvas.put(x, y, &row));
        }
        let first: Vec<u8> = canvas.pixels().iter().copied().step_by(4).collect();
        assert_eq!(first, [1, 1, 0, 0, 0, 0, 0, 1]);
    }
}
