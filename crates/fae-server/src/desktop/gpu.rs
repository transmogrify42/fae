//! Picks a GPU and draws on it with no monitor attached.

use smithay::backend::allocator::Fourcc;
use smithay::backend::egl::{EGLContext, EGLDevice, EGLDisplay};
use smithay::backend::renderer::element::Kind;
use smithay::backend::renderer::element::surface::{
    WaylandSurfaceRenderElement, render_elements_from_surface_tree,
};
use smithay::backend::renderer::gles::{GlesRenderer, GlesTexture, ffi};
use smithay::backend::renderer::utils::{draw_render_elements, with_renderer_surface_state};
use smithay::backend::renderer::{Bind, Color32F, ExportMem, Frame, Offscreen, Renderer};
use smithay::reexports::wayland_server::protocol::wl_buffer::WlBuffer;
use smithay::reexports::wayland_server::protocol::wl_shm::Format;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::{Physical, Rectangle, Size, Transform};
use smithay::wayland::compositor::get_children;
use smithay::wayland::shm::with_buffer_contents;
use std::error::Error;
use std::ffi::CStr;
use std::fs::File;
use std::path::{Path, PathBuf};

pub struct Gpu {
    pub renderer: GlesRenderer,
    /// The GPU's name, as apps see it.
    pub name: String,
    /// Whether NVIDIA's own driver draws. The name often doesn't say.
    pub is_nvidia: bool,
    /// None when drawing in software.
    pub render_node: Option<PathBuf>,
    screen: GlesTexture,
    size: Size<i32, Physical>,
}

impl Gpu {
    /// Uses the GPU behind `wanted`, and fails without it. When none is asked for, uses
    /// the first one, or the CPU if there is none.
    pub fn open(wanted: Option<&Path>, size: Size<i32, Physical>) -> Result<Self, Box<dyn Error>> {
        let mut devices: Vec<_> = EGLDevice::enumerate()?.collect();
        devices.sort_by_key(EGLDevice::is_software);
        let device = devices
            .into_iter()
            .find(|device| match wanted {
                Some(node) => device.render_device_path().is_ok_and(|path| path == node),
                None => true,
            })
            .ok_or("Fae can't draw on that GPU. `fae probe` lists the ones here")?;
        let render_node = device
            .render_device_path()
            .ok()
            .filter(|_| !device.is_software());

        // SAFETY: the device came from EGL and has no window system to outlive.
        let display = unsafe { EGLDisplay::new(device)? };
        let context = EGLContext::new(&display)?;
        // SAFETY: the context is new, so no other renderer uses it.
        let mut renderer = unsafe { GlesRenderer::new(context)? };
        let mut text = |name| {
            // SAFETY: the two names used here are always static strings that end with a
            // zero byte.
            renderer.with_context(|gl| unsafe {
                CStr::from_ptr(gl.GetString(name).cast())
                    .to_string_lossy()
                    .into_owned()
            })
        };
        let name = text(ffi::RENDERER)?;
        let is_nvidia = text(ffi::VENDOR)?.contains("NVIDIA");
        let screen = renderer.create_buffer(Fourcc::Argb8888, (size.w, size.h).into())?;
        Ok(Self {
            renderer,
            name,
            is_nvidia,
            render_node,
            screen,
            size,
        })
    }

    /// Copies a picture of the windows, last on top, as rows from the top. Each pixel is
    /// blue, green, red and an unused byte.
    pub fn picture(
        &mut self,
        windows: &[WlSurface],
        pixels: &mut [u8],
    ) -> Result<(), Box<dyn Error>> {
        // Without a GPU, the window that fills the desktop already is the picture.
        if let [window] = windows
            && self.render_node.is_none()
            && self.copy_window(window, pixels)
        {
            return Ok(());
        }
        self.draw(windows)?;
        let area = Rectangle::from_size((self.size.w, self.size.h).into());
        let target = self.renderer.bind(&mut self.screen)?;
        let mapping = self
            .renderer
            .copy_framebuffer(&target, area, Fourcc::Argb8888)?;
        pixels.copy_from_slice(self.renderer.map_texture(&mapping)?);
        Ok(())
    }

    /// Copies a window from shared memory. Returns false if it isn't just one picture
    /// there, of the desktop's size.
    fn copy_window(&self, window: &WlSurface, pixels: &mut [u8]) -> bool {
        if !get_children(window).is_empty() {
            return false;
        }
        let copied = with_renderer_surface_state(window, |state| {
            state.buffer().and_then(|buffer| {
                let image = Image::in_shared_memory(buffer, |image| {
                    let fits = image.width == self.size.w && image.height == self.size.h;
                    fits.then(|| image.copy(pixels))
                });
                image.flatten()
            })
        });
        copied.flatten().is_some()
    }

    fn draw(&mut self, windows: &[WlSurface]) -> Result<(), Box<dyn Error>> {
        let elements: Vec<WaylandSurfaceRenderElement<GlesRenderer>> = windows
            .iter()
            .rev()
            .flat_map(|window| {
                let renderer = &mut self.renderer;
                render_elements_from_surface_tree(
                    renderer,
                    window,
                    (0, 0),
                    1.0,
                    1.0,
                    Kind::Unspecified,
                )
            })
            .collect();
        let everything = Rectangle::from_size(self.size);
        let mut target = self.renderer.bind(&mut self.screen)?;
        let mut frame = self
            .renderer
            .render(&mut target, self.size, Transform::Normal)?;
        frame.clear(Color32F::BLACK, &[everything])?;
        draw_render_elements(&mut frame, 1.0, &elements, &[everything])?;
        // Reading the picture waits for it.
        let _ = frame.finish()?;
        Ok(())
    }

    /// Saves a picture of the windows.
    pub fn screenshot(&mut self, windows: &[WlSurface], path: &Path) -> Result<(), Box<dyn Error>> {
        let mut pixels = vec![0; self.size.w as usize * self.size.h as usize * 4];
        self.picture(windows, &mut pixels)?;
        for pixel in pixels.chunks_exact_mut(4) {
            pixel.swap(0, 2);
            pixel[3] = 255;
        }
        let mut image =
            png::Encoder::new(File::create(path)?, self.size.w as u32, self.size.h as u32);
        image.set_color(png::ColorType::Rgba);
        image.write_header()?.write_image_data(&pixels)?;
        Ok(())
    }
}

/// A picture that an app has put in memory it shares with the desktop. Each pixel is blue,
/// green, red and alpha.
pub struct Image {
    pub width: i32,
    pub height: i32,
    stride: usize,
    start: *const u8,
}

impl Image {
    /// Passes the picture in this buffer to `use_it`. None if it isn't in shared memory, or
    /// is in another format or damaged.
    pub fn in_shared_memory<T>(buffer: &WlBuffer, use_it: impl FnOnce(&Self) -> T) -> Option<T> {
        let result = with_buffer_contents(buffer, |start, length, data| {
            let is_known = matches!(data.format, Format::Argb8888 | Format::Xrgb8888);
            let [offset, stride, width, height] =
                [data.offset, data.stride, data.width, data.height]
                    .map(|number| usize::try_from(number).unwrap_or(usize::MAX));
            let end = stride.checked_mul(height)?.checked_add(offset)?;
            if !is_known || width == 0 || stride < width.checked_mul(4)? || end > length {
                return None;
            }
            Some(use_it(&Self {
                width: data.width,
                height: data.height,
                stride,
                // SAFETY: the picture was just checked to be inside this memory.
                start: unsafe { start.add(offset) },
            }))
        });
        result.ok().flatten()
    }

    /// Copies all rows, without gaps between them.
    pub fn copy(&self, pixels: &mut [u8]) {
        let row = self.width as usize * 4;
        assert_eq!(pixels.len(), row * self.height as usize);
        for (y, line) in pixels.chunks_exact_mut(row).enumerate() {
            // SAFETY: the picture was checked to end inside the shared memory. The app may
            // write to it at the same time, so this never makes a reference to it.
            unsafe {
                let from = self.start.add(y * self.stride);
                std::ptr::copy_nonoverlapping(from, line.as_mut_ptr(), row);
            }
        }
    }
}
