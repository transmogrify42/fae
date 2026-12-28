//! Shows the picture without the graphics driver. If that only imitates a GPU, it would copy all of
//! the picture twice for each letter that someone types.

use crate::plain;
use crate::session::Frame;
use softbuffer::{Context, Rect, Surface};
use std::num::NonZeroU32;
use std::sync::Arc;
use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
use winit::window::Window;

pub struct Direct {
    surface: Surface<Arc<Window>, Arc<Window>>,
    size: (u32, u32),
    /// What of the picture is in the memory of the surface.
    versions: Vec<u64>,
    /// The driver has drawn something else in the window since.
    pub is_covered: bool,
}

impl Direct {
    /// None if the window can't be shared with the driver. Only X11 is known to allow that.
    pub fn new(window: &Arc<Window>) -> Option<Self> {
        let handle = window.window_handle().ok()?.as_raw();
        if !matches!(handle, RawWindowHandle::Xlib(_) | RawWindowHandle::Xcb(_)) {
            return None;
        }
        let context = Context::new(Arc::clone(window)).ok()?;
        Some(Self {
            surface: Surface::new(&context, Arc::clone(window)).ok()?,
            size: (0, 0),
            versions: Vec::new(),
            is_covered: true,
        })
    }

    /// Fills the window with a frame of the same size. None if that doesn't work.
    pub fn show(&mut self, window: &Window, frame: &Frame) -> Option<()> {
        let size = (frame.width, frame.height);
        let [width, height] = [size.0, size.1].map(NonZeroU32::new);
        let (width, height) = (width?, height?);
        if self.size != size {
            self.surface.resize(width, height).ok()?;
            self.size = size;
            self.versions.clear();
        }
        let mut buffer = self.surface.buffer_mut().ok()?;
        if buffer.age() != 1 {
            self.versions.clear();
        }
        let stride = size.0 as usize * 4;
        let mut damage: Vec<Rect> = Vec::new();
        plain::draw(
            frame,
            true,
            stride,
            &mut self.versions,
            &mut |from, bytes, fill| {
                fill(bytemuck::cast_slice_mut(
                    &mut buffer[from / 4..][..bytes / 4],
                ))?;
                if let Some(height) = NonZeroU32::new((bytes / stride) as u32) {
                    damage.push(Rect {
                        x: 0,
                        y: (from / stride) as u32,
                        width,
                        height,
                    });
                }
                Some(())
            },
        )?;
        window.pre_present_notify();
        if self.is_covered || damage.is_empty() {
            buffer.present().ok()?;
        } else {
            buffer.present_with_damage(&damage).ok()?;
        }
        self.is_covered = false;
        Some(())
    }
}
