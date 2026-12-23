//! Picks a GPU and draws on it with no monitor attached.

use smithay::backend::allocator::Fourcc;
use smithay::backend::egl::{EGLContext, EGLDevice, EGLDisplay};
use smithay::backend::renderer::element::Kind;
use smithay::backend::renderer::element::surface::{
    WaylandSurfaceRenderElement, render_elements_from_surface_tree,
};
use smithay::backend::renderer::gles::{GlesRenderer, GlesTexture, ffi};
use smithay::backend::renderer::utils::draw_render_elements;
use smithay::backend::renderer::{Bind, Color32F, ExportMem, Frame, Offscreen, Renderer};
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::{Physical, Rectangle, Size, Transform};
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
        let screen = renderer.create_buffer(Fourcc::Abgr8888, (size.w, size.h).into())?;
        Ok(Self {
            renderer,
            name,
            is_nvidia,
            render_node,
            screen,
            size,
        })
    }

    /// Draws the windows, last on top, and waits until the GPU is done.
    pub fn draw(&mut self, windows: &[WlSurface]) -> Result<(), Box<dyn Error>> {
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
        frame.finish()?.wait()?;
        Ok(())
    }

    /// Copies what was last drawn, as RGBA rows from the top.
    pub fn read(&mut self, pixels: &mut [u8]) -> Result<(), Box<dyn Error>> {
        let area = Rectangle::from_size((self.size.w, self.size.h).into());
        let target = self.renderer.bind(&mut self.screen)?;
        let mapping = self
            .renderer
            .copy_framebuffer(&target, area, Fourcc::Abgr8888)?;
        pixels.copy_from_slice(self.renderer.map_texture(&mapping)?);
        Ok(())
    }

    /// Saves what was last drawn.
    pub fn screenshot(&mut self, path: &Path) -> Result<(), Box<dyn Error>> {
        let mut pixels = vec![0; self.size.w as usize * self.size.h as usize * 4];
        self.read(&mut pixels)?;
        // The desktop is opaque, whatever its apps leave in the alpha channel.
        pixels.iter_mut().skip(3).step_by(4).for_each(|a| *a = 255);

        let mut image =
            png::Encoder::new(File::create(path)?, self.size.w as u32, self.size.h as u32);
        image.set_color(png::ColorType::Rgba);
        image.write_header()?.write_image_data(&pixels)?;
        Ok(())
    }
}
