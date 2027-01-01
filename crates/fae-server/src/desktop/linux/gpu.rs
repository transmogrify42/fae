//! Picks a GPU and draws on it with no monitor attached.

use super::converting::{SIDE, Shared};
use super::encoders::{Connection, Encoder, Pixels, X264};
use super::mark::Mark;
use super::nvidia::{Nvidia, OnNvidia};
use super::va::{OnVa, Va};
use smithay::backend::allocator::dmabuf::Dmabuf;
use smithay::backend::allocator::{Format as PixelFormat, Fourcc};
use smithay::backend::egl::{EGLContext, EGLDevice, EGLDisplay};
use smithay::backend::renderer::element::Kind;
use smithay::backend::renderer::element::surface::{
    WaylandSurfaceRenderElement, render_elements_from_surface_tree,
};
use smithay::backend::renderer::gles::{GlesRenderer, GlesTexture, ffi};
use smithay::backend::renderer::utils::{
    Buffer, CommitCounter, RendererSurfaceState, SurfaceView, draw_render_elements,
    with_renderer_surface_state,
};
use smithay::backend::renderer::{
    Bind, Color32F, ExportMem, Frame, ImportDma, ImportMem, Offscreen, Renderer, Texture,
};
use smithay::reexports::wayland_server::protocol::wl_buffer::WlBuffer;
use smithay::reexports::wayland_server::protocol::wl_shm::Format;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::{Physical, Rectangle, Size, Transform};
use smithay::wayland::compositor::{TraversalAction, get_parent, with_surface_tree_downward};
use smithay::wayland::shm::with_buffer_contents;
use std::error::Error;
use std::ffi::CStr;
use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Where a picture of the desktop comes from.
pub enum Source<'a> {
    /// The last is on top.
    Windows(&'a [WlSurface]),
    /// As large as the desktop, without gaps between the rows. Each pixel is blue, green, red and
    /// an unused byte.
    Memory(&'a [u8]),
    /// What `Gpu::put` has put together.
    Together,
}

/// Which pictures of other programs the GPU can use where they are, without copying them.
#[derive(Clone)]
pub struct Takes {
    pub render_node: PathBuf,
    pub formats: Vec<PixelFormat>,
}

/// The encoders of GPUs.
enum Hardware {
    Nvidia(Nvidia),
    /// AMD and Intel.
    Va(Va),
}

/// A picture where one of them needs it.
pub enum OnGpu {
    Nvidia(OnNvidia),
    Va(OnVa),
}

pub struct Gpu {
    /// None if the GPU's encoder can't be used. It reads from the renderer, so it is dropped
    /// first.
    hardware: Option<Hardware>,
    /// None as long as nothing had to be drawn in software. That takes a lot of memory.
    drawing: Option<Drawing>,
    /// The GPU's name, as apps see it.
    pub name: String,
    /// Whether NVIDIA's own driver draws. The name often doesn't say.
    pub is_nvidia: bool,
    /// None when drawing in software.
    pub render_node: Option<PathBuf>,
    /// Why the CPU encodes the video although there is a GPU.
    pub on_cpu_because: Option<String>,
    /// The size for which the GPU's encoder has failed. It may work again for another one.
    failed_at: Option<Size<i32, Physical>>,
    /// What is known of the window whose pictures are copied.
    known: Known,
    size: Size<i32, Physical>,
}

/// Puts pictures together.
pub(super) struct Drawing {
    pub(super) renderer: GlesRenderer,
    screen: GlesTexture,
    /// The pictures of all monitors, if another program draws them on the GPU.
    together: Option<GlesTexture>,
    size: Size<i32, Physical>,
    /// The last watermark, on the GPU.
    mark: Option<(Arc<Mark>, GlesTexture)>,
}

impl Hardware {
    fn start(
        &mut self,
        renderer: &mut GlesRenderer,
        size: super::Size,
        frames_per_second: u16,
    ) -> Result<(OnGpu, Encoder), String> {
        Ok(match self {
            Self::Nvidia(nvidia) => {
                let (pixels, data) = nvidia.start(renderer, size, frames_per_second)?;
                let encoder = Encoder::new(size, frames_per_second, data, Connection::Usual)?;
                (OnGpu::Nvidia(pixels), encoder)
            }
            Self::Va(va) => {
                let (pixels, data) = va.start(renderer, size, frames_per_second)?;
                let encoder = Encoder::new(size, frames_per_second, data, Connection::Usual)?;
                (OnGpu::Va(pixels), encoder)
            }
        })
    }

    fn capture(
        &mut self,
        renderer: &mut GlesRenderer,
        picture: u32,
        pixels: &mut OnGpu,
    ) -> Result<(), String> {
        match (self, pixels) {
            (Self::Nvidia(nvidia), OnGpu::Nvidia(pixels)) => {
                nvidia.capture(renderer, picture, pixels)
            }
            (Self::Va(va), OnGpu::Va(pixels)) => va.capture(renderer, picture, pixels),
            _ => Err("The picture is for another GPU".into()),
        }
    }

    fn stop(&mut self, renderer: &mut GlesRenderer) {
        match self {
            Self::Nvidia(nvidia) => nvidia.stop(renderer),
            Self::Va(va) => va.stop(renderer),
        }
    }
}

impl Gpu {
    /// Uses the GPU behind `wanted`, and fails without it. When none is asked for, uses
    /// the first one, or the CPU if there is none.
    pub fn open(wanted: Option<&Path>, size: Size<i32, Physical>) -> Result<Self, Box<dyn Error>> {
        let mut gpu = Self {
            drawing: None,
            name: "CPU".into(),
            is_nvidia: false,
            render_node: None,
            hardware: None,
            on_cpu_because: None,
            failed_at: None,
            known: Known::default(),
            size,
        };
        if wanted.is_none() && !has_render_nodes() {
            return Ok(gpu);
        }
        let (mut drawing, render_node) = Drawing::open(wanted, size)?;
        gpu.name = drawing.text(ffi::RENDERER)?;
        gpu.is_nvidia = drawing.text(ffi::VENDOR)?.contains("NVIDIA");
        let hardware = render_node.as_ref().map(|node| {
            if gpu.is_nvidia {
                Nvidia::open(node).map(Hardware::Nvidia)
            } else {
                Va::open(node).map(Hardware::Va)
            }
        });
        (gpu.hardware, gpu.on_cpu_because) = match hardware {
            Some(Ok(hardware)) => (Some(hardware), None),
            Some(Err(reason)) => (None, Some(reason)),
            None => (None, None),
        };
        gpu.render_node = render_node;
        gpu.drawing = Some(drawing);
        Ok(gpu)
    }

    fn drawing(&mut self) -> Result<&mut Drawing, Box<dyn Error>> {
        if self.drawing.is_none() {
            self.drawing = Some(Drawing::open(None, self.size)?.0);
        }
        Ok(self.drawing.as_mut().expect("it was just opened"))
    }

    /// None without a GPU.
    pub fn renderer(&mut self) -> Option<&mut GlesRenderer> {
        self.render_node.as_ref()?;
        Some(&mut self.drawing.as_mut()?.renderer)
    }

    pub fn resize(&mut self, size: super::Size) -> Result<(), Box<dyn Error>> {
        let size: Size<i32, Physical> = (size.width.into(), size.height.into()).into();
        self.size = size;
        self.drawing
            .as_mut()
            .map_or(Ok(()), |drawing| drawing.resize(size))
    }

    /// None without a GPU.
    pub fn takes(&self) -> Option<Takes> {
        let render_node = self.render_node.clone()?;
        let formats = self.drawing.as_ref()?.renderer.dmabuf_formats();
        Some(Takes {
            render_node,
            formats: formats.iter().copied().collect(),
        })
    }

    /// Puts another program's picture at this place, next to those that are there. That program can
    /// draw over it afterwards.
    pub fn put(&mut self, picture: &Dmabuf, place: (i32, i32)) -> Result<(), Box<dyn Error>> {
        self.drawing()?.put(picture, place)
    }

    /// Forgets what `put` has put there.
    pub fn clear(&mut self) {
        if let Some(drawing) = &mut self.drawing {
            drawing.together = None;
        }
    }

    /// Starts the best encoder for the desktop's size, with room for a picture.
    pub fn encoder(&mut self, frames_per_second: u16) -> Result<(Pixels, Encoder), String> {
        let size = super::Size::nearest(self.size.w as u32, self.size.h as u32);
        if let Some(hardware) = &mut self.hardware
            && let Some(drawing) = &mut self.drawing
            && self.failed_at != Some(self.size)
        {
            match hardware.start(&mut drawing.renderer, size, frames_per_second) {
                Ok((pixels, encoder)) => {
                    log!("The GPU encodes the video");
                    self.on_cpu_because = None;
                    self.failed_at = None;
                    return Ok((Pixels::OnGpu(pixels), encoder));
                }
                Err(reason) => self.on_cpu_because = Some(reason),
            }
        }
        if let Some(reason) = &self.on_cpu_because {
            log!("The CPU encodes the video: {reason}");
        }
        self.encoder_on_cpu(frames_per_second, Connection::Usual)
    }

    /// The same, but never on the GPU.
    pub fn encoder_on_cpu(
        &self,
        frames_per_second: u16,
        connection: Connection,
    ) -> Result<(Pixels, Encoder), String> {
        let size = super::Size::nearest(self.size.w as u32, self.size.h as u32);
        let (pixels, data) = X264::new(size, frames_per_second, connection)?;
        Ok((
            pixels,
            Encoder::new(size, frames_per_second, data, connection)?,
        ))
    }

    /// Uses the CPU from the next `encoder` on, until the desktop's size changes.
    pub fn give_up_encoding(&mut self, reason: String) {
        if let Some(hardware) = &mut self.hardware
            && let Some(drawing) = &mut self.drawing
        {
            hardware.stop(&mut drawing.renderer);
            self.failed_at = Some(self.size);
            self.on_cpu_because = Some(reason);
        }
    }

    /// Puts the picture where its encoder needs it, with this watermark.
    pub fn picture(
        &mut self,
        source: &Source,
        mark: Option<&Arc<Mark>>,
        pixels: &mut Pixels,
    ) -> Result<(), Box<dyn Error>> {
        match pixels {
            Pixels::InMemory(picture) => {
                if mark.is_none()
                    && let Some(window) = self.window(source)
                {
                    picture.share(Box::new(window), &self.known.versions);
                    return Ok(());
                }
                let pixels = picture.replace();
                self.copy(source, pixels)?;
                if let Some(mark) = mark {
                    let size = super::Size::nearest(self.size.w as u32, self.size.h as u32);
                    mark.draw(pixels, size);
                }
                Ok(())
            }
            Pixels::OnGpu(pixels) => {
                let drawing = self.drawing.as_mut();
                let drawing = drawing.expect("the GPU's encoder needs it");
                let picture = drawing.picture(source, mark)?;
                let hardware = self.hardware.as_mut();
                let hardware = hardware.expect("only it hands out this kind of memory");
                Ok(hardware.capture(&mut drawing.renderer, picture, pixels)?)
            }
        }
    }

    /// Copies the picture, as rows from the top. Each pixel is blue, green, red and an unused
    /// byte.
    fn copy(&mut self, source: &Source, to: &mut [u8]) -> Result<(), Box<dyn Error>> {
        if self.window(source).is_some_and(|window| window.read(0, to)) {
            return Ok(());
        }
        let windows = match source {
            Source::Windows(windows) => *windows,
            Source::Memory(memory) => {
                to.copy_from_slice(memory);
                return Ok(());
            }
            Source::Together => {
                let drawing = self.drawing()?;
                let together = drawing.together()?;
                return drawing.read(together, to);
            }
        };
        let drawing = self.drawing()?;
        drawing.draw(windows)?;
        drawing.read(drawing.screen.clone(), to)
    }

    /// Without a GPU, the window that fills the desktop already is the picture, so its memory is used as it
    /// is. None if what is on top isn't one picture in shared memory that covers the desktop. Some compositors
    /// have others behind it.
    fn window(&mut self, source: &Source) -> Option<Window> {
        let Source::Windows([window]) = source else {
            return None;
        };
        let top = top(window).filter(|_| self.render_node.is_none())?;
        let (width, height) = (self.size.w, self.size.h);
        let known = &mut self.known;
        let window = with_renderer_surface_state(&top, |state| {
            state.view().filter(|view| is_as_it_is(*view))?;
            let buffer = state.buffer()?.clone();
            let covers = |image: &Image| image.width >= width && image.height >= height;
            Image::in_shared_memory(&buffer, covers).filter(|covers| *covers)?;
            known.update(&top, state, height as usize);
            Some(Window { buffer, width })
        });
        window.flatten()
    }

    /// Saves the picture.
    pub fn screenshot(&mut self, source: &Source, path: &Path) -> Result<(), Box<dyn Error>> {
        let mut pixels = vec![0; self.size.w as usize * self.size.h as usize * 4];
        self.copy(source, &mut pixels)?;
        for pixel in pixels.as_chunks_mut::<4>().0 {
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

/// Whether there is a GPU that could draw or encode.
fn has_render_nodes() -> bool {
    let nodes = std::fs::read_dir("/dev/dri")
        .into_iter()
        .flatten()
        .flatten();
    (nodes.into_iter()).any(|node| node.file_name().as_encoded_bytes().starts_with(b"renderD"))
}

impl Drawing {
    /// Also returns which GPU draws, or None if the CPU does.
    pub(super) fn open(
        wanted: Option<&Path>,
        size: Size<i32, Physical>,
    ) -> Result<(Self, Option<PathBuf>), Box<dyn Error>> {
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
        let display = unsafe { EGLDisplay::new(device) }.map_err(|reason| {
            if render_node.is_some() {
                return reason.to_string();
            }
            "Mesa can't draw on the CPU here. That part of it comes in a package called \
             mesa-dri-drivers or libgl1-mesa-dri"
                .into()
        })?;
        let context = EGLContext::new(&display)?;
        // SAFETY: the context is new, so no other renderer uses it.
        let mut renderer = unsafe { GlesRenderer::new(context)? };
        let screen = renderer.create_buffer(Fourcc::Argb8888, (size.w, size.h).into())?;
        let drawing = Self {
            renderer,
            screen,
            together: None,
            size,
            mark: None,
        };
        Ok((drawing, render_node))
    }

    /// `name` is one of OpenGL's.
    fn text(&mut self, name: ffi::types::GLenum) -> Result<String, Box<dyn Error>> {
        // SAFETY: the two names used here are always static strings that end with a
        // zero byte.
        let text = self.renderer.with_context(|gl| unsafe {
            CStr::from_ptr(gl.GetString(name).cast())
                .to_string_lossy()
                .into_owned()
        });
        Ok(text?)
    }

    fn resize(&mut self, size: Size<i32, Physical>) -> Result<(), Box<dyn Error>> {
        let area = (size.w, size.h).into();
        self.screen = self.renderer.create_buffer(Fourcc::Argb8888, area)?;
        self.size = size;
        self.together = None;
        // Otherwise the renderer frees the old ones when it draws, which can be never.
        self.renderer.cleanup_texture_cache()?;
        Ok(())
    }

    /// Draws the picture, with this watermark, for the GPU's encoder.
    fn picture(
        &mut self,
        source: &Source,
        mark: Option<&Arc<Mark>>,
    ) -> Result<u32, Box<dyn Error>> {
        let picture = match source {
            Source::Memory(memory) => {
                self.upload(memory)?;
                self.screen.tex_id()
            }
            Source::Windows(windows) => {
                self.draw(windows)?;
                self.screen.tex_id()
            }
            Source::Together => {
                let together = self.together()?;
                if mark.is_some() {
                    // Others get the same picture without it.
                    let mut screen = self.screen.clone();
                    self.show(&together, &mut screen, (0, 0))?;
                    screen.tex_id()
                } else {
                    together.tex_id()
                }
            }
        };
        if let Some(mark) = mark {
            self.draw_mark(mark)?;
        }
        Ok(picture)
    }

    fn put(&mut self, picture: &Dmabuf, place: (i32, i32)) -> Result<(), Box<dyn Error>> {
        let picture = self.renderer.import_dmabuf(picture, None)?;
        let mut together = self.together()?;
        self.show(&picture, &mut together, place)
    }

    /// Black where nothing is yet.
    fn together(&mut self) -> Result<GlesTexture, Box<dyn Error>> {
        if let Some(together) = &self.together {
            return Ok(together.clone());
        }
        let area = (self.size.w, self.size.h).into();
        let mut new: GlesTexture = self.renderer.create_buffer(Fourcc::Argb8888, area)?;
        let everything = Rectangle::from_size(self.size);
        let mut target = self.renderer.bind(&mut new)?;
        let mut frame = self
            .renderer
            .render(&mut target, self.size, Transform::Normal)?;
        frame.clear(Color32F::BLACK, &[everything])?;
        let _ = frame.finish()?;
        drop(target);
        self.together = Some(new.clone());
        Ok(new)
    }

    /// Copies a picture as it is, and waits until the GPU has done that.
    fn show(
        &mut self,
        picture: &GlesTexture,
        to: &mut GlesTexture,
        place: (i32, i32),
    ) -> Result<(), Box<dyn Error>> {
        let mut target = self.renderer.bind(to)?;
        let mut frame = self
            .renderer
            .render(&mut target, self.size, Transform::Normal)?;
        let size = picture.size();
        let all = [Rectangle::from_size((size.w, size.h).into())];
        let flat = Transform::Normal;
        frame.render_texture_at(picture, place.into(), 1, 1.0, flat, &all, &all, 1.0)?;
        frame.finish()?.wait()?;
        Ok(())
    }

    /// Always uses the same memory of the GPU. The renderer frees what isn't needed any more only when
    /// it draws, and nothing is drawn here.
    fn upload(&mut self, picture: &[u8]) -> Result<(), Box<dyn Error>> {
        let everything = Rectangle::from_size((self.size.w, self.size.h).into());
        let renderer = &mut self.renderer;
        Ok(renderer.update_memory(&self.screen, picture, everything)?)
    }

    fn read(&mut self, mut picture: GlesTexture, pixels: &mut [u8]) -> Result<(), Box<dyn Error>> {
        let area = Rectangle::from_size((self.size.w, self.size.h).into());
        let target = self.renderer.bind(&mut picture)?;
        let mapping = self
            .renderer
            .copy_framebuffer(&target, area, Fourcc::Argb8888)?;
        pixels.copy_from_slice(self.renderer.map_texture(&mapping)?);
        Ok(())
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
        // Whatever reads the picture waits for it.
        let _ = frame.finish()?;
        Ok(())
    }

    /// Puts a watermark over the picture.
    fn draw_mark(&mut self, mark: &Arc<Mark>) -> Result<(), Box<dyn Error>> {
        let is_there = |(last, _): &&(Arc<Mark>, _)| Arc::ptr_eq(last, mark);
        let texture = match self.mark.as_ref().filter(is_there) {
            Some((_, texture)) => texture.clone(),
            None => {
                let area = (mark.width as i32, mark.height as i32).into();
                let pixels = mark.pixels();
                let format = Fourcc::Argb8888;
                let texture = self.renderer.import_memory(&pixels, format, area, false)?;
                self.mark = Some((Arc::clone(mark), texture.clone()));
                texture
            }
        };
        let mut target = self.renderer.bind(&mut self.screen)?;
        let mut frame = self
            .renderer
            .render(&mut target, self.size, Transform::Normal)?;
        let everything = Rectangle::from_size(self.size);
        for y in (0..self.size.h).step_by(mark.height) {
            for x in (0..self.size.w).step_by(mark.width) {
                let place = (x, y).into();
                let flat = Transform::Normal;
                frame.render_texture_at(&texture, place, 1, 1.0, flat, &[everything], &[], 1.0)?;
            }
        }
        let _ = frame.finish()?;
        Ok(())
    }
}

/// The surface of a window that is in front of its others.
fn top(window: &WlSurface) -> Option<WlSurface> {
    let mut all = Vec::new();
    with_surface_tree_downward(
        window,
        (),
        |_, _, ()| TraversalAction::DoChildren(()),
        |surface, _, ()| all.push(surface.clone()),
        |_, _, ()| true,
    );
    // Apart from the window itself, it has to be a direct part of it, so that its place is known.
    let top = all.into_iter().next()?;
    (top == *window || get_parent(&top).as_ref() == Some(window)).then_some(top)
}

/// Whether a surface shows its picture at the top left, neither cut nor scaled.
fn is_as_it_is(view: SurfaceView) -> bool {
    let whole = Rectangle::from_size(view.dst.to_f64());
    view.offset == (0, 0).into() && view.src == whole
}

/// Programs say which parts of their window have changed, so that the rest needn't be looked at.
#[derive(Default)]
struct Known {
    window: Option<WlSurface>,
    commit: Option<CommitCounter>,
    /// For each row of blocks. Each new picture has a higher number than all others.
    versions: Vec<u64>,
    newest: u64,
}

impl Known {
    /// Notes what has changed since the last time.
    fn update(&mut self, window: &WlSurface, state: &RendererSurfaceState, height: usize) {
        let rows = height.div_ceil(SIDE);
        self.newest += 1;
        if self.window.as_ref() != Some(window) || self.versions.len() != rows {
            self.window = Some(window.clone());
            self.versions = vec![self.newest; rows];
        } else {
            for part in state.damage_since(self.commit) {
                let first = part.loc.y.max(0) as usize / SIDE;
                let end = (part.loc.y + part.size.h).max(0) as usize;
                let end = end.div_ceil(SIDE).min(rows);
                self.versions[first.min(end)..end].fill(self.newest);
            }
        }
        self.commit = Some(state.current_commit());
    }
}

/// The picture of a window. Its program doesn't change it before this is dropped.
struct Window {
    buffer: Buffer,
    width: i32,
}

impl Shared for Window {
    fn read(&self, first: usize, rows: &mut [u8]) -> bool {
        let copy = |image: &Image| image.copy_rows(self.width, first, rows);
        Image::in_shared_memory(&self.buffer, copy).is_some()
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

    /// Copies this much of it from the top left, without gaps between the rows.
    pub fn copy(&self, width: i32, height: i32, pixels: &mut [u8]) {
        assert_eq!(pixels.len(), width as usize * 4 * height as usize);
        self.copy_rows(width, 0, pixels);
    }

    /// The same for as many rows as fit there, from `first` on.
    fn copy_rows(&self, width: i32, first: usize, pixels: &mut [u8]) {
        let row = width as usize * 4;
        let end = first + pixels.len() / row;
        assert!((1..=self.width).contains(&width) && end <= self.height as usize);
        for (y, line) in (first..).zip(pixels.chunks_exact_mut(row)) {
            // SAFETY: the picture was checked to end inside the shared memory. The app may
            // write to it at the same time, so this never makes a reference to it.
            unsafe {
                let from = self.start.add(y * self.stride);
                std::ptr::copy_nonoverlapping(from, line.as_mut_ptr(), row);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::shader::{Shader, Shaders};
    use super::*;
    use yuv::{
        YuvChromaSubsampling, YuvConversionMode, YuvPlanarImageMut, YuvRange, YuvStandardMatrix,
        bgra_to_yuv420,
    };

    /// Not a multiple of a block's size.
    const WIDTH: usize = 70;
    const HEIGHT: usize = 36;

    /// What the shaders make from a picture.
    struct Made {
        planes: Vec<u8>,
        changed: Vec<u8>,
        stored: Vec<u8>,
    }

    /// Reads a result with this many values per pixel.
    unsafe fn read(gl: &ffi::Gles2, shader: &Shader, values: usize) -> Vec<u8> {
        let mut bytes = vec![0; shader.width as usize * shader.height as usize * values];
        // SAFETY: the caller has made the context current.
        unsafe { shader.read(gl, values, &mut bytes) };
        bytes
    }

    /// Gives the shaders these pictures one after another. None if OpenGL is missing here.
    fn draw(pictures: &[&[u8]]) -> Option<Vec<Made>> {
        let size = (WIDTH as i32, HEIGHT as i32);
        let mut gpu = match Drawing::open(None, size.into()) {
            Ok((gpu, _)) => gpu,
            Err(reason) => {
                log!("Not checked: {reason}");
                return None;
            }
        };
        let desktop = super::super::Size {
            width: WIDTH as u16,
            height: HEIGHT as u16,
        };
        let made = gpu
            .renderer
            .with_context(|gl| unsafe { Shaders::new(gl, desktop) });
        let shaders = made.unwrap().unwrap();
        let made = pictures.iter().map(|pixels| {
            let renderer = &mut gpu.renderer;
            let picture = renderer
                .import_memory(pixels, Fourcc::Argb8888, size.into(), false)
                .unwrap();
            let name = picture.tex_id();
            // SAFETY: the context is current in here.
            let made = renderer.with_context(|gl| unsafe {
                shaders.draw(gl, name);
                let made = Made {
                    planes: read(gl, &shaders.planes, 1),
                    changed: read(gl, &shaders.changed, 1),
                    stored: read(gl, &shaders.stored, 4),
                };
                assert_eq!(gl.GetError(), 0);
                made
            });
            made.unwrap()
        });
        let made = made.collect();
        // SAFETY: the context is current in here.
        let deleted = gpu
            .renderer
            .with_context(|gl| unsafe { shaders.delete(gl) });
        deleted.unwrap();
        Some(made)
    }

    /// Every color at some brightness, and hard edges.
    fn colors() -> Vec<u8> {
        let pixels = (0..WIDTH * HEIGHT).flat_map(|i| {
            let (x, y) = (i % WIDTH, i / WIDTH);
            let edge = if x > 40 && x % 3 == 0 { 255 } else { 0 };
            [
                (x * 4) as u8 | edge,
                (y * 7) as u8,
                255_u8.wrapping_sub((x * 4) as u8),
                255,
            ]
        });
        pixels.collect()
    }

    /// Both ways to convert color have to agree, or the picture would change with the GPU.
    #[test]
    fn color_is_the_same_from_the_gpu_and_the_cpu() {
        let pixels = colors();
        let Some(made) = draw(&[&pixels]) else {
            return;
        };
        let (width, height) = (WIDTH as u32, HEIGHT as u32);
        let mut on_cpu = YuvPlanarImageMut::alloc(width, height, YuvChromaSubsampling::Yuv420);
        bgra_to_yuv420(
            &mut on_cpu,
            &pixels,
            width * 4,
            YuvRange::Limited,
            YuvStandardMatrix::Bt709,
            YuvConversionMode::Balanced,
        )
        .unwrap();
        let (u, v) = (on_cpu.u_plane.borrow(), on_cpu.v_plane.borrow());
        let colors = u.iter().zip(v).flat_map(|(u, v)| [*u, *v]);
        let expected = on_cpu.y_plane.borrow().iter().copied().chain(colors);
        for (i, (gpu, cpu)) in made[0].planes.iter().zip(expected).enumerate() {
            let (x, y) = (i % WIDTH, i / WIDTH);
            assert!(gpu.abs_diff(cpu) <= 2, "{x}, {y}: {gpu} instead of {cpu}");
        }
    }

    #[test]
    fn the_gpu_finds_exactly_the_blocks_that_changed() {
        let black = vec![0; WIDTH * HEIGHT * 4];
        let picture = colors();
        let mut other = picture.clone();
        // The least that a color can change: in the last pixel, and at a corner of a block.
        other[(WIDTH * HEIGHT - 1) * 4] ^= 1;
        other[(WIDTH * 15 + 31) * 4 + 2] ^= 1;
        let pictures = [&black, &picture, &picture, &other].map(Vec::as_slice);
        let Some(made) = draw(&pictures) else {
            return;
        };
        let changed = |i: usize| {
            let blocks = made[i].changed.iter().enumerate();
            let changed = blocks.filter(|(_, changed)| **changed > 0);
            changed.map(|(block, _)| block).collect::<Vec<_>>()
        };
        // Five blocks across and three down.
        assert!(changed(0).is_empty());
        assert_eq!(changed(1), (0..15).collect::<Vec<_>>());
        assert!(changed(2).is_empty());
        assert_eq!(changed(3), [1, 14]);
        for (made, picture) in made.iter().zip(pictures).skip(1) {
            assert!(made.stored == picture);
        }
    }

    #[test]
    fn a_watermark_is_the_same_from_the_gpu_and_the_cpu() {
        let size = super::super::Size::nearest(WIDTH as u32, HEIGHT as u32);
        let Ok((mut gpu, _)) = Drawing::open(None, (WIDTH as i32, HEIGHT as i32).into()) else {
            log!("Not checked, because nothing can draw here");
            return;
        };
        use crate::desktop::mark::Watermark;
        for mark in [Watermark::Shown("Zoë".into()), Watermark::Hidden(7)] {
            let mark = Mark::renew(None, &mark, size);
            let mut expected = colors();
            let area = (WIDTH as i32, HEIGHT as i32).into();
            let format = Fourcc::Argb8888;
            gpu.screen = gpu
                .renderer
                .import_memory(&expected, format, area, false)
                .unwrap();
            gpu.draw_mark(&mark).unwrap();
            mark.draw(&mut expected, size);
            let mut made = vec![0; WIDTH * HEIGHT * 4];
            gpu.read(gpu.screen.clone(), &mut made).unwrap();
            let mut both = made.iter().zip(&expected).enumerate();
            let differs = both.find(|(i, (gpu, cpu))| i % 4 < 3 && gpu.abs_diff(**cpu) > 2);
            assert_eq!(differs, None);
        }
    }

    #[test]
    fn a_picture_from_the_main_memory_gets_no_new_memory() {
        let Ok((mut gpu, _)) = Drawing::open(None, (WIDTH as i32, HEIGHT as i32).into()) else {
            log!("Not checked, because nothing can draw here");
            return;
        };
        let texture = gpu.screen.tex_id();
        for picture in [vec![7; WIDTH * HEIGHT * 4], colors()] {
            gpu.upload(&picture).unwrap();
            let mut made = vec![0; WIDTH * HEIGHT * 4];
            gpu.read(gpu.screen.clone(), &mut made).unwrap();
            assert!(made == picture);
        }
        assert_eq!(gpu.screen.tex_id(), texture);
    }

    /// Two people can see the same picture with their own watermarks.
    #[test]
    fn a_picture_that_is_put_together_stays_without_watermarks() {
        use crate::desktop::mark::Watermark;
        let size = super::super::Size::nearest(WIDTH as u32, HEIGHT as u32);
        let Ok((mut gpu, _)) = Drawing::open(None, (WIDTH as i32, HEIGHT as i32).into()) else {
            log!("Not checked, because nothing can draw here");
            return;
        };
        let read = |gpu: &mut Drawing| {
            let mut made = vec![0; WIDTH * HEIGHT * 4];
            let together = gpu.together().unwrap();
            gpu.read(together, &mut made).unwrap();
            made
        };
        assert!(read(&mut gpu).chunks(4).all(|pixel| pixel[..3] == [0; 3]));
        // The second of two monitors.
        let white = [255; 8 * 8 * 4];
        let format = Fourcc::Argb8888;
        let picture = gpu
            .renderer
            .import_memory(&white, format, (8, 8).into(), false);
        let mut together = gpu.together().unwrap();
        gpu.show(&picture.unwrap(), &mut together, (16, 4)).unwrap();
        let plain = read(&mut gpu);
        for (i, pixel) in plain.chunks(4).enumerate() {
            let is_there = (16..24).contains(&(i % WIDTH)) && (4..12).contains(&(i / WIDTH));
            assert_eq!(pixel[0], if is_there { 255 } else { 0 }, "{i}");
        }
        let mut screen = gpu.screen.clone();
        gpu.show(&together, &mut screen, (0, 0)).unwrap();
        gpu.draw_mark(&Mark::renew(None, &Watermark::Shown("Zoë".into()), size))
            .unwrap();
        assert!(read(&mut gpu) == plain);
    }
}
