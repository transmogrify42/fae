//! What the monitors show, and what someone's hands do.

use super::super::attached::{Canvas, Computer, Image, Wake};
use super::capture::Capture;
use super::keyboard::Keyboard;
use super::mouse::Mouse;
use super::{cursor, keyboard};
use fae_protocol::Monitor;
use objc2::rc::autoreleasepool;
use objc2_core_foundation::{CGPoint, CGRect};
use objc2_core_graphics::{
    CGDirectDisplayID, CGDisplayBounds, CGDisplayCopyDisplayMode, CGDisplayMode, CGError,
    CGGetActiveDisplayList, CGPreflightPostEventAccess, CGPreflightScreenCaptureAccess,
    CGRequestPostEventAccess, CGRequestScreenCaptureAccess,
};
use std::error::Error;

type Result<T> = std::result::Result<T, Box<dyn Error>>;

/// More than any Mac can have.
const MOST_MONITORS: usize = 16;

pub struct Mac {
    places: Places,
    /// One for each monitor. None if there is none yet, or if it broke.
    captures: Option<Vec<Capture>>,
    wake: Option<Wake>,
    keyboard: Keyboard,
    mouse: Mouse,
    cursor: cursor::Seen,
}

/// Where the monitors are. Macs count in points, of which sharp monitors have two pixels in each
/// direction. The picture has the pixels of the sharpest one, and the others are enlarged.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Places {
    monitors: Vec<(CGDirectDisplayID, CGRect)>,
    /// How many pixels a point has.
    scale: f64,
}

impl Places {
    fn now() -> Self {
        let mut ids = [0; MOST_MONITORS];
        let mut count = 0;
        // SAFETY: there is room for as many as this says.
        let asked =
            unsafe { CGGetActiveDisplayList(ids.len() as u32, ids.as_mut_ptr(), &mut count) };
        let count = if asked == CGError::Success { count } else { 0 };
        let ids = &ids[..(count as usize).min(MOST_MONITORS)];
        let scales = ids.iter().map(|id| {
            let mode = CGDisplayCopyDisplayMode(*id);
            let points = CGDisplayMode::width(mode.as_deref()).max(1);
            CGDisplayMode::pixel_width(mode.as_deref()) as f64 / points as f64
        });
        Self {
            // The main one comes first.
            monitors: ids.iter().map(|id| (*id, CGDisplayBounds(*id))).collect(),
            scale: scales.fold(1.0, f64::max),
        }
    }

    /// The top left of all of them. It can be less than zero, because the main one starts there.
    fn origin(&self) -> CGPoint {
        let corners = self.monitors.iter().map(|(_, place)| place.origin);
        let first = CGPoint::new(0.0, 0.0);
        corners.fold(first, |least, corner| {
            CGPoint::new(least.x.min(corner.x), least.y.min(corner.y))
        })
    }

    /// In the picture.
    fn monitors(&self) -> Vec<Monitor> {
        let origin = self.origin();
        // This stops at the largest number instead of starting over.
        let pixels = |points: f64| (points * self.scale).round() as u16;
        let monitors = self.monitors.iter().map(|(_, place)| Monitor {
            x: pixels(place.origin.x - origin.x),
            y: pixels(place.origin.y - origin.y),
            width: pixels(place.size.width),
            height: pixels(place.size.height),
        });
        monitors.collect()
    }

    fn point(&self, x: i32, y: i32) -> CGPoint {
        let origin = self.origin();
        CGPoint::new(
            origin.x + f64::from(x) / self.scale,
            origin.y + f64::from(y) / self.scale,
        )
    }
}

impl Computer for Mac {
    const NAME: &str = "macOS";

    fn open() -> Result<Self> {
        // ScreenCaptureKit only works in programs that have asked for something like this before.
        let places = Places::now();
        if places.monitors.is_empty() {
            return Err(
                "There is no desktop to see. Run this where you are signed in at the Mac, and \
                 turn its screen on"
                    .into(),
            );
        }
        // The second ones ask the person. macOS only does that once.
        let sees = CGPreflightScreenCaptureAccess() || CGRequestScreenCaptureAccess();
        let acts = CGPreflightPostEventAccess() || CGRequestPostEventAccess();
        let missing = match (sees, acts) {
            (true, true) => None,
            (false, true) => Some("Screen Recording"),
            (true, false) => Some("Accessibility"),
            (false, false) => Some("Screen Recording and Accessibility"),
        };
        if let Some(missing) = missing {
            return Err(format!(
                "macOS doesn't let Fae use your desktop yet. Open System Settings > Privacy & \
                 Security, and allow {missing} for the app that you run this in, such as \
                 Terminal. Then open that app again"
            )
            .into());
        }
        Ok(Self {
            places,
            captures: None,
            wake: None,
            keyboard: Keyboard::default(),
            mouse: Mouse::default(),
            cursor: cursor::Seen::default(),
        })
    }

    fn watch(&mut self, wake: Wake) -> Result<()> {
        self.wake = Some(wake);
        Ok(())
    }

    fn monitors(&mut self) -> Vec<Monitor> {
        let places = Places::now();
        if self.places != places {
            self.places = places;
            self.captures = None;
        }
        self.places.monitors()
    }

    fn look(&mut self, canvas: &mut Canvas) -> Result<bool> {
        let captures = match &mut self.captures {
            Some(captures) => captures,
            none => {
                let places = self.places.monitors.iter().zip(self.places.monitors());
                let captures = places.map(|((id, _), place)| {
                    autoreleasepool(|_| Capture::start(*id, place, self.wake.clone()))
                });
                none.insert(captures.collect::<Result<_>>()?)
            }
        };
        let mut is_new = false;
        for capture in captures {
            match capture.look(canvas) {
                Ok(new) => is_new |= new,
                Err(reason) => {
                    self.captures = None;
                    return Err(reason);
                }
            }
        }
        Ok(is_new)
    }

    fn cursor(&mut self) -> Option<Image> {
        autoreleasepool(|_| self.cursor.look(self.places.scale))
    }

    fn key_for(&mut self, character: char) -> Option<(u16, u8)> {
        self.keyboard.key_for(character)
    }

    fn press(&mut self, code: u16, down: bool) -> Result<()> {
        self.keyboard.press(code, down)
    }

    fn write(&mut self, text: &str) -> Result<()> {
        keyboard::write(text)
    }

    fn move_to(&mut self, x: i32, y: i32) -> Result<()> {
        let to = self.places.point(x, y);
        self.mouse.move_to(to, self.keyboard.flags())
    }

    fn click(&mut self, button: u16, down: bool) -> Result<()> {
        self.mouse.click(button, down, self.keyboard.flags())
    }

    fn scroll(&mut self, x: i32, y: i32) -> Result<()> {
        self.mouse.scroll(x, y, self.keyboard.flags())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use objc2_core_foundation::CGSize;

    #[test]
    fn a_plain_monitor_stands_left_of_a_sharp_one() {
        let place =
            |x, y, width, height| CGRect::new(CGPoint::new(x, y), CGSize::new(width, height));
        let places = Places {
            monitors: vec![
                (1, place(0.0, 0.0, 1512.0, 982.0)),
                (2, place(-1920.0, -98.0, 1920.0, 1080.0)),
            ],
            scale: 2.0,
        };
        let monitors = places.monitors();
        assert_eq!((monitors[0].x, monitors[0].y), (3840, 196));
        assert_eq!((monitors[1].x, monitors[1].y), (0, 0));
        assert_eq!((monitors[1].width, monitors[1].height), (3840, 2160));
        assert_eq!(places.point(3842, 200), CGPoint::new(1.0, 2.0));
    }
}
