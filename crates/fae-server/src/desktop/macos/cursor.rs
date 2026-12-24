//! What the mouse looks like.

use super::super::attached::Image;
use objc2::rc::Retained;
use objc2_app_kit::NSCursor;
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_core_graphics::{CGBitmapContextCreate, CGColorSpace, CGContext, CGImageAlphaInfo};

/// Larger ones would be a mistake.
const LARGEST: f64 = 512.0;

/// The last one.
#[derive(Default)]
pub struct Seen(Option<Vec<u8>>);

impl Seen {
    /// None if it is the same as the last time. `scale` says how many pixels a point has.
    pub fn look(&mut self, scale: f64) -> Option<Image> {
        // Only this one says what other apps show. What Apple has instead draws it into the
        // picture, where it would follow people's hands too late.
        #[expect(deprecated)]
        let cursor = NSCursor::currentSystemCursor().unwrap_or_else(NSCursor::arrowCursor);
        let image = read(&cursor, scale)?;
        if self.0.as_ref() == Some(&image.pixels) {
            return None;
        }
        self.0 = Some(image.pixels.clone());
        Some(image)
    }
}

fn read(cursor: &Retained<NSCursor>, scale: f64) -> Option<Image> {
    let (picture, hotspot) = (cursor.image(), cursor.hotSpot());
    let size = picture.size();
    let (width, height) = ((size.width * scale).ceil(), (size.height * scale).ceil());
    if !(1.0..=LARGEST).contains(&width) || !(1.0..=LARGEST).contains(&height) {
        return None;
    }
    let mut place = CGRect::new(CGPoint::new(0.0, 0.0), CGSize::new(width, height));
    // SAFETY: the place is there while this runs, and there are no hints.
    let picture = unsafe { picture.CGImageForProposedRect_context_hints(&mut place, None, None) }?;
    let (across, down) = (width as usize, height as usize);
    let mut pixels = vec![0; across * down * 4];
    let colors = CGColorSpace::new_device_rgb();
    let alpha = CGImageAlphaInfo::PremultipliedLast.0;
    // SAFETY: there is room for as many pixels as this says, and the context is gone before them.
    unsafe {
        let to = pixels.as_mut_ptr().cast();
        let context =
            CGBitmapContextCreate(to, across, down, 8, across * 4, colors.as_deref(), alpha)?;
        let whole = CGRect::new(CGPoint::new(0.0, 0.0), CGSize::new(width, height));
        CGContext::draw_image(Some(&context), whole, Some(&picture));
    }
    // The colors come darker by how much shows through.
    for [colors @ .., alpha] in pixels.as_chunks_mut::<4>().0 {
        for color in colors {
            let whole = u16::from(*color) * 255 / u16::from(*alpha).max(1);
            *color = whole.min(255) as u8;
        }
    }
    Some(Image {
        width: across as u16,
        height: down as u16,
        hotspot: ((hotspot.x * scale) as u16, (hotspot.y * scale) as u16),
        pixels,
    })
}
