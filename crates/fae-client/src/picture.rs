//! Draws the desktop's picture in a window, on this computer's GPU.

use crate::decoder;
use crate::direct::{Direct, is_far_from_gpu};
use crate::exact::{Row, SIDE};
use crate::glass::Glass;
use crate::overlay::{Brush, Overlay, Stroke, View, page};
use crate::pen::Pen;
use crate::plain;
use crate::session::{Frame, Video};
use crate::ui::{Layer, plain_context};
use crate::upload::Upload;
use fae_protocol::color::chosen;
use fae_protocol::{BOARD, Monitor};
use image::RgbaImage;
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use wgpu::{CurrentSurfaceTexture, PresentMode, TextureFormat};
use winit::dpi::PhysicalSize;
use winit::event_loop::OwnedDisplayHandle;
use winit::window::Window;

/// The one that all windows draw with, so that they can share a picture.
#[derive(Clone)]
struct Gpu {
    instance: wgpu::Instance,
    adapter: wgpu::Adapter,
    device: wgpu::Device,
    queue: wgpu::Queue,
    can_decode: bool,
    /// The CPU does the work of a GPU, which there isn't.
    is_imitated: bool,
}

pub struct Painter {
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
    /// The picture is copied into the window, which is faster than drawing it if there is no GPU.
    copies: bool,
    /// Shows it without the driver, which is faster still. Only if there is no GPU either.
    direct: Option<Direct>,
    gpu: Gpu,
    joiner: Joiner,
    pipeline: wgpu::RenderPipeline,
    brush: Brush,
    glass: Glass,
    /// Windows that show the same images share it.
    panels: Rc<RefCell<egui_wgpu::Renderer>>,
    sampler: wgpu::Sampler,
    picture: Option<Picture>,
    /// The newest frame, which isn't in `picture` yet.
    waiting: Option<Frame>,
    /// `direct` has shown that one.
    is_seen: bool,
    /// The only part of the picture that this window shows, if there is one, and where the shader
    /// finds it.
    part: Option<Monitor>,
    part_there: wgpu::Buffer,
    /// The part of the window that the picture gets, from the left and from the top, and its size.
    /// None for all of it.
    pub free: Option<[u32; 4]>,
}

/// The last frame, on the GPU.
struct Picture {
    size: (u32, u32),
    /// Other windows show the same one.
    whole: wgpu::Texture,
    /// The newest frame is only in the joiner's `made`.
    is_behind: bool,
    bindings: wgpu::BindGroup,
}

/// Puts the parts of a frame together into one picture.
struct Joiner {
    pipeline: wgpu::RenderPipeline,
    parts: Option<Parts>,
    /// The picture, if the CPU makes it.
    made: Upload,
}

/// The parts of the last frame, on the GPU.
struct Parts {
    average: Textures,
    /// Tiny if there is no second video.
    details: Textures,
    /// The original pixels, where there are any, and what is in them.
    exact: wgpu::Texture,
    rows: Vec<Option<Row>>,
    /// Has one value for each block.
    coarse: wgpu::Texture,
    counts: Arc<[u8]>,
    /// Tells the shader which of the videos have U and V together.
    pairs: wgpu::Buffer,
    /// None until the videos are there.
    bindings: Option<wgpu::BindGroup>,
}

/// The planes of one video.
struct Textures {
    size: (u32, u32),
    full_color: bool,
    /// None if the video is decoded on the GPU, which has its own then.
    planes: Option<[wgpu::Texture; 3]>,
    /// What is in them. None at first.
    video: Option<Arc<Video>>,
}

/// Where the picture is in the window, in pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Area {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl Area {
    /// As large as fits in the window without changing the picture's shape, in the middle.
    pub fn fit(picture: (u32, u32), window: (u32, u32)) -> Self {
        let [across, down] = [(window.0, picture.0), (window.1, picture.1)]
            .map(|(window, picture)| window as f32 / picture.max(1) as f32);
        let scale = across.min(down);
        // Whole pixels, so that a picture shown at its own size stays sharp.
        let width = (picture.0 as f32 * scale).round();
        let height = (picture.1 as f32 * scale).round();
        Self {
            x: ((window.0 as f32 - width) / 2.0).floor(),
            y: ((window.1 as f32 - height) / 2.0).floor(),
            width,
            height,
        }
    }

    /// Where all of the picture is if this is where only a part of it is.
    fn around(self, part: Monitor, picture: (u32, u32)) -> Self {
        let across = self.width / f32::from(part.width);
        let down = self.height / f32::from(part.height);
        Self {
            x: self.x - f32::from(part.x) * across,
            y: self.y - f32::from(part.y) * down,
            width: picture.0 as f32 * across,
            height: picture.1 as f32 * down,
        }
    }
}

impl Painter {
    pub fn new(window: Arc<Window>, display: OwnedDisplayHandle) -> Result<Self, String> {
        let mut options = wgpu::InstanceDescriptor::new_without_display_handle();
        options.display = Some(Box::new(display));
        let instance = wgpu::Instance::new(options);
        let surface = instance
            .create_surface(Arc::clone(&window))
            .map_err(|reason| format!("Can't draw in a window: {reason}"))?;
        let adapter = |is_imitated| {
            pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
                compatible_surface: Some(&surface),
                force_fallback_adapter: is_imitated,
                ..Default::default()
            }))
        };
        // Not every computer has a driver that imitates a GPU.
        let imitated = is_far_from_gpu(&window).then(|| adapter(true).ok());
        let adapter = imitated
            .flatten()
            .map_or_else(|| adapter(false), Ok)
            .map_err(|reason| format!("Found nothing to draw with: {reason}"))?;
        let limits = wgpu::Limits::downlevel_webgl2_defaults().using_resolution(adapter.limits());
        let decoder = decoder::Gpu::open(&adapter, &limits);
        let can_decode = decoder.is_some();
        let (device, queue) = if let Some(gpu) = decoder {
            (gpu.device, gpu.queue)
        } else {
            let device = adapter.request_device(&wgpu::DeviceDescriptor {
                required_limits: limits,
                // There are few textures, so large blocks for more of them would only stay empty.
                memory_hints: wgpu::MemoryHints::MemoryUsage,
                ..Default::default()
            });
            pollster::block_on(device)
                .map_err(|reason| format!("Can't use the graphics driver: {reason}"))?
        };
        let gpu = Gpu {
            is_imitated: adapter.get_info().device_type == wgpu::DeviceType::Cpu,
            instance,
            adapter,
            device,
            queue,
            can_decode,
        };
        Self::with(gpu, surface, &window)
    }

    pub fn has_gpu(&self) -> bool {
        !self.gpu.is_imitated
    }

    /// What can decode the videos where they are drawn. None if the GPU can't.
    pub fn decoder(&self) -> Option<decoder::Gpu> {
        self.gpu.can_decode.then(|| decoder::Gpu {
            device: self.gpu.device.clone(),
            queue: self.gpu.queue.clone(),
        })
    }

    /// One for another window, which shows the same picture.
    pub fn beside(&self, window: Arc<Window>) -> Result<Self, String> {
        let surface = (self.gpu.instance)
            .create_surface(Arc::clone(&window))
            .map_err(|reason| format!("Can't draw in another window: {reason}"))?;
        Self::with(self.gpu.clone(), surface, &window)
    }

    /// One for another window, which draws with the same images as this one.
    pub fn with_same_images(&self, window: Arc<Window>) -> Result<Self, String> {
        let mut painter = self.beside(window)?;
        if painter.config.format != self.config.format {
            return Err("Another window has other colors".into());
        }
        painter.panels = Rc::clone(&self.panels);
        Ok(painter)
    }

    fn with(
        gpu: Gpu,
        surface: wgpu::Surface<'static>,
        window: &Arc<Window>,
    ) -> Result<Self, String> {
        let size = window.inner_size();
        let (adapter, device) = (&gpu.adapter, &gpu.device);
        let mut config = surface
            .get_default_config(adapter, size.width.max(1), size.height.max(1))
            .ok_or("The graphics driver can't draw in this window")?;
        let can = surface.get_capabilities(adapter);
        // The picture's colors are ready for the screen, so nothing may convert them.
        if let Some(plain) = can
            .formats
            .iter()
            .find(|format| format.remove_srgb_suffix() == **format)
        {
            config.format = *plain;
        }
        // The newest picture replaces one that is still waiting, without tearing.
        config.present_mode = if can.present_modes.contains(&PresentMode::Mailbox) {
            PresentMode::Mailbox
        } else {
            PresentMode::Fifo
        };
        config.desired_maximum_frame_latency = 1;
        let copies = gpu.is_imitated
            && [TextureFormat::Bgra8Unorm, WHOLE].contains(&config.format)
            && can.usages.contains(wgpu::TextureUsages::COPY_DST);
        if copies {
            config.usage |= wgpu::TextureUsages::COPY_DST;
        }
        surface.configure(device, &config);

        let shader = wgpu::include_wgsl!("picture.wgsl");
        let pipeline = new_pipeline(device, shader, config.format);
        let joiner = Joiner {
            pipeline: new_pipeline(device, wgpu::include_wgsl!("join.wgsl"), WHOLE),
            parts: None,
            made: Upload::default(),
        };
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let part_there = device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: size_of::<[f32; 4]>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        Ok(Self {
            brush: Brush::new(device, config.format),
            glass: Glass::new(device, &sampler, config.format),
            panels: Rc::new(RefCell::new(egui_wgpu::Renderer::new(
                device,
                config.format,
                Default::default(),
            ))),
            surface,
            config,
            copies,
            direct: gpu.is_imitated.then(|| Direct::new(window)).flatten(),
            gpu,
            part: None,
            part_there,
            joiner,
            pipeline,
            sampler,
            picture: None,
            waiting: None,
            is_seen: false,
            free: None,
        })
    }

    pub fn resize(&mut self, size: PhysicalSize<u32>) {
        if size.width > 0 && size.height > 0 {
            (self.config.width, self.config.height) = (size.width, size.height);
            self.surface.configure(&self.gpu.device, &self.config);
        }
    }

    /// Where the picture is in the window. None before the first one.
    pub fn area(&self) -> Option<Area> {
        let area = self.shown_area()?;
        let size = self.picture.as_ref()?.size;
        Some(self.part().map_or(area, |part| area.around(part, size)))
    }

    /// The same for the part that shows.
    fn shown_area(&self) -> Option<Area> {
        let size = self.picture.as_ref()?.size;
        let part = self.part();
        let size = part.map_or(size, |part| (part.width.into(), part.height.into()));
        let whole = [0, 0, self.config.width, self.config.height];
        let [left, top, width, height] = self.free.unwrap_or(whole);
        let area = Area::fit(size, (width, height));
        Some(Area {
            x: area.x + left as f32,
            y: area.y + top as f32,
            ..area
        })
    }

    /// None shows all of it.
    pub fn set_part(&mut self, part: Option<Monitor>) {
        self.part = part;
    }

    /// None if the picture doesn't have that part, because it has just changed.
    fn part(&self) -> Option<Monitor> {
        let size = self.picture.as_ref()?.size;
        self.part.filter(|part| {
            let ends = Monitor::whole(&[*part]);
            u32::from(ends.0) <= size.0 && u32::from(ends.1) <= size.1
        })
    }

    /// Shows the picture of another window's painter.
    pub fn share(&mut self, other: &mut Self) {
        other.join_whole();
        let theirs = other.picture.as_ref().map(|picture| &picture.whole);
        let ours = self.picture.as_ref().map(|picture| &picture.whole);
        if ours != theirs {
            self.picture = theirs.map(|theirs| self.picture_of(theirs.clone()));
        }
    }

    /// The next time that something is drawn, it will be this. Returns whether that comes too late for
    /// the frame before, which nobody has seen then.
    pub fn set(&mut self, frame: &Frame) -> bool {
        let size = (frame.width, frame.height);
        let largest = self.gpu.device.limits().max_texture_dimension_2d;
        if size.0.max(size.1) > largest {
            return true;
        }
        if self.picture.as_ref().is_none_or(|old| old.size != size) {
            let usage = wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::COPY_SRC
                | wgpu::TextureUsages::COPY_DST;
            let format = if self.copies {
                self.config.format
            } else {
                WHOLE
            };
            let whole = new_texture(&self.gpu.device, size, format, usage);
            self.picture = Some(self.picture_of(whole));
        }
        let is_seen = std::mem::take(&mut self.is_seen);
        self.waiting.replace(frame.clone()).is_some() && !is_seen
    }

    fn join(&mut self) {
        if let Some(frame) = self.waiting.take()
            && let Some(picture) = &mut self.picture
        {
            if !self.gpu.is_imitated {
                self.joiner.join(&self.gpu, &frame, &picture.whole);
            } else if self.joiner.make(&self.gpu, &frame, &picture.whole) {
                picture.is_behind = true;
            }
        }
    }

    /// The same, so that `whole` has it.
    fn join_whole(&mut self) {
        self.join();
        if let Some(picture) = &mut self.picture
            && std::mem::take(&mut picture.is_behind)
        {
            let mut encoder = self.gpu.device.create_command_encoder(&Default::default());
            self.joiner.made.copy(&mut encoder, &picture.whole);
            self.gpu.queue.submit([encoder.finish()]);
        }
    }

    /// What the desktop shows now, without anything over it.
    pub fn shown(&mut self) -> Option<RgbaImage> {
        self.join_whole();
        let whole = &self.picture.as_ref()?.whole;
        let mut pixels = read(&self.gpu, whole)?;
        if whole.format() != WHOLE {
            let pixels = pixels.as_chunks_mut::<4>().0.iter_mut();
            pixels.for_each(|pixel| pixel.swap(0, 2));
        }
        RgbaImage::from_raw(whole.width(), whole.height(), pixels)
    }

    fn picture_of(&self, whole: wgpu::Texture) -> Picture {
        let view = whole.create_view(&Default::default());
        let bindings = [
            wgpu::BindingResource::Sampler(&self.sampler),
            wgpu::BindingResource::TextureView(&view),
            self.part_there.as_entire_binding(),
        ];
        Picture {
            size: (whole.width(), whole.height()),
            bindings: bind(&self.gpu.device, &self.pipeline, bindings),
            whole,
            is_behind: false,
        }
    }

    /// Returns whether it has to be tried again.
    /// Takes the changes to the textures from `layer`, which can be shown again after that.
    pub fn paint(&mut self, window: &Window, pen: Option<&Pen>, layer: Option<&mut Layer>) -> bool {
        let scale = window.scale_factor() as f32;
        let is_on_board = pen.is_some_and(Pen::is_on_board);
        let mut strokes = Vec::new();
        if let Some(pen) = pen {
            let (overlay, view) = pen.view(scale);
            if is_on_board {
                strokes.push(page(view, pen.around));
            }
            strokes.extend(overlay.strokes(view));
        }
        self.paint_with(window, &strokes, !is_on_board, layer)
    }

    /// The same with these drawings, and only if it `has_picture` over the picture.
    pub fn paint_with(
        &mut self,
        window: &Window,
        strokes: &[Stroke],
        has_picture: bool,
        layer: Option<&mut Layer>,
    ) -> bool {
        let Some(layer) = layer else {
            return self.show(window, strokes, has_picture, None);
        };
        // Even if nothing can be painted now, because these don't come again.
        let mut textures = std::mem::take(&mut layer.textures);
        for (id, changes) in &textures.set {
            for change in changes {
                self.panels.borrow_mut().update_texture(
                    &self.gpu.device,
                    &self.gpu.queue,
                    *id,
                    change,
                );
            }
        }
        let retry = self.show(window, strokes, has_picture, Some(layer));
        for id in &textures.free {
            self.panels.borrow_mut().free_texture(id);
        }
        textures.clear();
        retry
    }

    fn show(
        &mut self,
        window: &Window,
        strokes: &[Stroke],
        has_picture: bool,
        layer: Option<&Layer>,
    ) -> bool {
        let size = (self.config.width, self.config.height);
        let panes = layer.map_or(&[][..], |layer| &layer.panes);
        let shapes = layer.map_or(&[][..], |layer| &layer.shapes);
        // Only if it covers the window as it is.
        let fits = has_picture
            && panes.is_empty()
            && self.part().is_none()
            && (self.picture.as_ref().zip(self.shown_area())).is_some_and(|(picture, area)| {
                picture.size == size
                    && [area.x, area.y, area.width, area.height]
                        == [0.0, 0.0, size.0 as f32, size.1 as f32]
            });
        if let Some(direct) = &mut self.direct {
            let is_alone = fits && strokes.is_empty() && shapes.is_empty();
            if let Some(frame) = self.waiting.as_ref().filter(|_| is_alone)
                && direct.show(window, frame).is_some()
            {
                self.is_seen = true;
                return false;
            }
            direct.is_covered = true;
        }
        let (target, retry) = match self.surface.get_current_texture() {
            CurrentSurfaceTexture::Success(target) => (target, false),
            CurrentSurfaceTexture::Suboptimal(target) => (target, true),
            CurrentSurfaceTexture::Outdated | CurrentSurfaceTexture::Lost => {
                self.surface.configure(&self.gpu.device, &self.config);
                return true;
            }
            CurrentSurfaceTexture::Timeout => return true,
            CurrentSurfaceTexture::Occluded | CurrentSurfaceTexture::Validation => return false,
        };
        self.join();
        let has_format = |picture: &Picture| picture.whole.format() == self.config.format;
        let is_copied = self.copies && fits && self.picture.as_ref().is_some_and(has_format);
        if !is_copied {
            self.join_whole();
        }
        let view = target.texture.create_view(&Default::default());
        let mut encoder = self.gpu.device.create_command_encoder(&Default::default());
        let screen = egui_wgpu::ScreenDescriptor {
            size_in_pixels: [self.config.width, self.config.height],
            pixels_per_point: layer.map_or(1.0, |layer| layer.pixels_per_point),
        };
        let mut panels = self.panels.borrow_mut();
        panels.update_buffers(
            &self.gpu.device,
            &self.gpu.queue,
            &mut encoder,
            shapes,
            &screen,
        );
        let shown = self.picture.as_ref().zip(self.shown_area());
        let shown = shown.filter(|_| has_picture);
        if shown.is_some() {
            // As shares of the picture.
            let (width, height) = self.picture.as_ref().map_or((1, 1), |picture| picture.size);
            let across = |pixels: u16| f32::from(pixels) / width as f32;
            let down = |pixels: u16| f32::from(pixels) / height as f32;
            let part = self.part().map_or([0.0, 0.0, 1.0, 1.0], |part| {
                [
                    across(part.x),
                    down(part.y),
                    across(part.width),
                    down(part.height),
                ]
            });
            let part: Vec<u8> = part.iter().flat_map(|share| share.to_ne_bytes()).collect();
            self.gpu.queue.write_buffer(&self.part_there, 0, &part);
        }
        // Smaller for what is behind glass.
        let draw_picture = |pass: &mut wgpu::RenderPass, scale: f32| {
            if let Some((picture, area)) = shown {
                let [x, y, width, height] =
                    [area.x, area.y, area.width, area.height].map(|side| side * scale);
                pass.set_viewport(x, y, width, height, 0.0, 1.0);
                pass.set_pipeline(&self.pipeline);
                pass.set_bind_group(0, &picture.bindings, &[]);
                pass.draw(0..3, 0..1);
            }
        };
        let scale = screen.pixels_per_point;
        if !panes.is_empty() {
            let device = &self.gpu.device;
            (self.glass).blur(device, &mut encoder, size, scale, draw_picture);
        }
        let copied = shown.map(|(picture, _)| picture).filter(|_| is_copied);
        if let Some(picture) = copied {
            if picture.is_behind {
                self.joiner.made.copy(&mut encoder, &target.texture);
            } else {
                encoder.copy_texture_to_texture(
                    picture.whole.as_image_copy(),
                    target.texture.as_image_copy(),
                    picture.whole.size(),
                );
            }
        }
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: if copied.is_some() {
                        wgpu::LoadOp::Load
                    } else {
                        wgpu::LoadOp::Clear(wgpu::Color::BLACK)
                    },
                    store: wgpu::StoreOp::Store,
                },
            })],
            ..Default::default()
        });
        if copied.is_none() {
            draw_picture(&mut pass, 1.0);
        }
        self.brush.draw(&self.gpu.device, &mut pass, size, strokes);
        let mut pass = pass.forget_lifetime();
        pass.set_viewport(
            0.0,
            0.0,
            self.config.width as f32,
            self.config.height as f32,
            0.0,
            1.0,
        );
        for pane in panes {
            (self.glass).paint(&self.gpu.device, &mut pass, size, scale, pane);
        }
        panels.render(&mut pass, shapes, &screen);
        drop(pass);
        self.gpu.queue.submit([encoder.finish()]);
        window.pre_present_notify();
        self.gpu.queue.present(target);
        if retry {
            self.surface.configure(&self.gpu.device, &self.config);
        }
        retry
    }
}

/// How the picture is kept. Its colors are ready for the screen.
const WHOLE: TextureFormat = TextureFormat::Rgba8Unorm;

impl Joiner {
    /// The CPU does it, for a copy into `whole`. Returns whether that worked.
    fn make(&mut self, gpu: &Gpu, frame: &Frame, whole: &wgpu::Texture) -> bool {
        let is_blue_first = whole.format() != WHOLE;
        let size = (frame.width, frame.height);
        self.made.write(&gpu.device, size, |stride, there, show| {
            plain::draw(frame, is_blue_first, stride, there, show)
        })
    }

    fn join(&mut self, gpu: &Gpu, frame: &Frame, whole: &wgpu::Texture) {
        let size = (frame.width, frame.height);
        let fits = |parts: &Parts| {
            parts.average.can_have(size, &frame.average)
                && match &frame.details {
                    Some(details) => parts.details.can_have(size, details),
                    None => parts.details.size != size,
                }
        };
        if !self.parts.as_ref().is_some_and(fits) {
            self.parts = Some(self.new_parts(gpu, frame));
        }
        let Some(parts) = &mut self.parts else { return };
        let mut has_others = parts.average.set(&gpu.queue, &frame.average);
        if let Some(details) = &frame.details {
            has_others |= parts.details.set(&gpu.queue, details);
        }
        if has_others {
            parts.bindings = Some(parts.bind(&gpu.device, &self.pipeline));
        }
        parts.set_exact(&gpu.queue, frame);
        parts.set_coarse(&gpu.queue, &frame.coarse);

        let view = whole.create_view(&Default::default());
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &view,
                depth_slice: None,
                resolve_target: None,
                ops: Default::default(),
            })],
            ..Default::default()
        });
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &parts.bindings, &[]);
        pass.draw(0..3, 0..1);
        drop(pass);
        gpu.queue.submit([encoder.finish()]);
    }

    fn new_parts(&self, gpu: &Gpu, frame: &Frame) -> Parts {
        let device = &gpu.device;
        let size = (frame.width, frame.height);
        let average = Textures::new(device, size, Some(&frame.average));
        // The shader sees from its size that it doesn't count.
        let small = if frame.details.is_some() {
            size
        } else {
            (2, 2)
        };
        let details = Textures::new(device, small, frame.details.as_ref());
        let blocks = (blocks(size.0), blocks(size.1));
        let usage = wgpu::TextureUsages::COPY_DST;
        let exact = new_texture(device, size, TextureFormat::Bgra8Unorm, usage);
        let coarse = new_texture(device, blocks, TextureFormat::R8Uint, usage);
        let pairs = [&average, &details].map(|video| u32::from(video.planes.is_none()));
        let pairs = pairs.map(u32::to_ne_bytes).concat();
        let pairs_there = device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: pairs.len() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        gpu.queue.write_buffer(&pairs_there, 0, &pairs);
        Parts {
            average,
            details,
            exact,
            rows: vec![None; blocks.1 as usize],
            coarse,
            counts: Arc::default(),
            pairs: pairs_there,
            bindings: None,
        }
    }
}

impl Parts {
    fn bind(&self, device: &wgpu::Device, pipeline: &wgpu::RenderPipeline) -> wgpu::BindGroup {
        let [y, blue, red] = self.average.views();
        let [places, blue_diagonal, red_diagonal] = self.details.views();
        let [exact, coarse] =
            [&self.exact, &self.coarse].map(|texture| texture.create_view(&Default::default()));
        let [
            y,
            blue,
            red,
            places,
            blue_diagonal,
            red_diagonal,
            exact,
            coarse,
        ] = [
            &y,
            &blue,
            &red,
            &places,
            &blue_diagonal,
            &red_diagonal,
            &exact,
            &coarse,
        ]
        .map(wgpu::BindingResource::TextureView);
        let pairs = self.pairs.as_entire_binding();
        let all = [
            y,
            blue,
            red,
            places,
            blue_diagonal,
            red_diagonal,
            exact,
            coarse,
            pairs,
        ];
        bind(device, pipeline, all)
    }

    fn set_exact(&mut self, queue: &wgpu::Queue, frame: &Frame) {
        for ((row, old), new) in (0..).zip(&mut self.rows).zip(&frame.exact) {
            let is_same = match (&*old, new) {
                (Some(old), Some(new)) => Arc::ptr_eq(old, new),
                (None, None) => true,
                _ => false,
            };
            if is_same {
                continue;
            }
            old.clone_from(new);
            let top = row * SIDE as u32;
            let size = (frame.width, (frame.height - top).min(SIDE as u32));
            // All four are 0 where the video shows.
            let stride = size.0 as usize * 4;
            let mut pixels = vec![0; stride * size.1 as usize];
            let blocks = new.iter().flat_map(|row| row.iter()).enumerate();
            for (column, block) in blocks {
                if let Some(block) = block {
                    plain::cover(&mut pixels, stride, column, block, true);
                }
            }
            write(queue, &self.exact, top, size, &pixels, size.0 * 4);
        }
    }

    fn set_coarse(&mut self, queue: &wgpu::Queue, counts: &Arc<[u8]>) {
        if self.counts == *counts {
            return;
        }
        self.counts = Arc::clone(counts);
        let size = (self.coarse.width(), self.coarse.height());
        let blocks = chosen(counts, (size.0 * size.1) as usize);
        let blocks: Vec<u8> = blocks.map(u8::from).collect();
        write(queue, &self.coarse, 0, size, &blocks, size.0);
    }
}

impl Textures {
    /// For videos like this one.
    fn new(device: &wgpu::Device, size: (u32, u32), video: Option<&Arc<Video>>) -> Self {
        let full_color = video.is_some_and(|video| video.has_full_color());
        let shared = if full_color { 1 } else { 2 };
        let color = (size.0.div_ceil(shared), size.1.div_ceil(shared));
        let usage = wgpu::TextureUsages::COPY_DST;
        let is_on_gpu = matches!(video.map(|video| &**video), Some(Video::OnGpu(_)));
        let planes = (!is_on_gpu).then(|| {
            [size, color, color]
                .map(|size| new_texture(device, size, TextureFormat::R8Unorm, usage))
        });
        Self {
            size,
            full_color,
            planes,
            video: None,
        }
    }

    fn can_have(&self, size: (u32, u32), video: &Video) -> bool {
        self.size == size
            && self.full_color == video.has_full_color()
            && self.planes.is_none() == matches!(video, Video::OnGpu(_))
    }

    /// Returns whether the shader needs other textures now.
    fn set(&mut self, queue: &wgpu::Queue, new: &Arc<Video>) -> bool {
        if self.video.as_ref().is_some_and(|old| Arc::ptr_eq(old, new)) {
            return false;
        }
        let is_first = self.video.replace(Arc::clone(new)).is_none();
        if let (Video::Here(new), Some(planes)) = (&**new, &self.planes) {
            for ((texture, data), stride) in planes.iter().zip(&new.data).zip(new.strides) {
                let size = (texture.width(), texture.height());
                write(queue, texture, 0, size, data, stride as u32);
            }
            return is_first;
        }
        true
    }

    /// U and V are the same if they are together.
    fn views(&self) -> [wgpu::TextureView; 3] {
        if let Some(planes) = &self.planes {
            return planes
                .each_ref()
                .map(|plane| plane.create_view(&Default::default()));
        }
        let Some(Video::OnGpu(video)) = self.video.as_deref() else {
            unreachable!("only a video on the GPU has no planes, and it is set before this");
        };
        [&video.luma, &video.color, &video.color].map(Clone::clone)
    }
}

/// How many blocks cover this many pixels.
fn blocks(pixels: u32) -> u32 {
    pixels.div_ceil(SIDE as u32)
}

/// Puts these pixels into the rows below `top`. There are `stride` bytes from one row to the next.
fn write(
    queue: &wgpu::Queue,
    texture: &wgpu::Texture,
    top: u32,
    (width, height): (u32, u32),
    pixels: &[u8],
    stride: u32,
) {
    let mut place = texture.as_image_copy();
    place.origin.y = top;
    let layout = wgpu::TexelCopyBufferLayout {
        offset: 0,
        bytes_per_row: Some(stride),
        rows_per_image: None,
    };
    let area = wgpu::Extent3d {
        width,
        height,
        depth_or_array_layers: 1,
    };
    queue.write_texture(place, pixels, layout, area);
}

/// Copies what is in a texture.
fn read(gpu: &Gpu, texture: &wgpu::Texture) -> Option<Vec<u8>> {
    let line = texture.width() * 4;
    let row = line.next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
    let buffer = gpu.device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: u64::from(row * texture.height()),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let copy = wgpu::TexelCopyBufferInfo {
        buffer: &buffer,
        layout: wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(row),
            rows_per_image: None,
        },
    };
    let mut encoder = gpu.device.create_command_encoder(&Default::default());
    encoder.copy_texture_to_buffer(texture.as_image_copy(), copy, texture.size());
    gpu.queue.submit([encoder.finish()]);
    buffer.slice(..).map_async(wgpu::MapMode::Read, |_| {});
    gpu.device.poll(wgpu::PollType::wait_indefinitely()).ok()?;
    let rows = buffer.slice(..).get_mapped_range().ok()?;
    let lines = rows.chunks(row as usize).map(|row| &row[..line as usize]);
    Some(lines.collect::<Vec<_>>().concat())
}

/// Shaders can read it, whatever else it is for.
pub fn new_texture(
    device: &wgpu::Device,
    (width, height): (u32, u32),
    format: TextureFormat,
    usage: wgpu::TextureUsages,
) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: usage | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    })
}

/// One that draws a triangle over everything.
fn new_pipeline(
    device: &wgpu::Device,
    shader: wgpu::ShaderModuleDescriptor,
    format: TextureFormat,
) -> wgpu::RenderPipeline {
    let shader = device.create_shader_module(shader);
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: None,
        layout: None,
        vertex: wgpu::VertexState {
            module: &shader,
            entry_point: None,
            compilation_options: Default::default(),
            buffers: &[],
        },
        primitive: Default::default(),
        depth_stencil: None,
        multisample: Default::default(),
        fragment: Some(wgpu::FragmentState {
            module: &shader,
            entry_point: None,
            compilation_options: Default::default(),
            targets: &[Some(format.into())],
        }),
        multiview_mask: None,
        cache: None,
    })
}

/// Binds these in the order of their numbers in the shader.
pub fn bind<const COUNT: usize>(
    device: &wgpu::Device,
    pipeline: &wgpu::RenderPipeline,
    resources: [wgpu::BindingResource; COUNT],
) -> wgpu::BindGroup {
    let entries: Vec<_> = (0..)
        .zip(resources)
        .map(|(binding, resource)| wgpu::BindGroupEntry { binding, resource })
        .collect();
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: None,
        layout: &pipeline.get_bind_group_layout(0),
        entries: &entries,
    })
}

/// How many pixels a picture of the whiteboard has for one of its own.
const SHARP: u32 = 2;

impl Painter {
    /// Makes a picture of a whiteboard.
    pub fn save(&self, board: &Overlay) -> Option<RgbaImage> {
        let size = (BOARD.0 * SHARP, BOARD.1 * SHARP);
        let extent = wgpu::Extent3d {
            width: size.0,
            height: size.1,
            depth_or_array_layers: 1,
        };
        let target = self.gpu.device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: extent,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: self.config.format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let view = View {
            area: Area {
                x: 0.0,
                y: 0.0,
                width: size.0 as f32,
                height: size.1 as f32,
            },
            size: BOARD,
            scale: 1.0,
            is_board: true,
        };

        // Another one than for the window, whose letters have other sizes.
        let context = plain_context();
        let mut letters =
            egui_wgpu::Renderer::new(&self.gpu.device, self.config.format, Default::default());
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(size.0 as f32, size.1 as f32),
            )),
            ..Default::default()
        };
        let output = context.run_ui(input, |ui| board.paint_texts(ui.painter(), view));
        let mut textures = output.textures_delta;
        for (id, changes) in &textures.set {
            for change in changes {
                letters.update_texture(&self.gpu.device, &self.gpu.queue, *id, change);
            }
        }
        textures.clear();
        let shapes = context.tessellate(output.shapes, 1.0);
        let screen = egui_wgpu::ScreenDescriptor {
            size_in_pixels: [size.0, size.1],
            pixels_per_point: 1.0,
        };

        let mut encoder = self.gpu.device.create_command_encoder(&Default::default());
        letters.update_buffers(
            &self.gpu.device,
            &self.gpu.queue,
            &mut encoder,
            &shapes,
            &screen,
        );
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &target.create_view(&Default::default()),
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::WHITE),
                    store: wgpu::StoreOp::Store,
                },
            })],
            ..Default::default()
        });
        self.brush
            .draw(&self.gpu.device, &mut pass, size, &board.strokes(view));
        letters.render(&mut pass.forget_lifetime(), &shapes, &screen);

        self.gpu.queue.submit([encoder.finish()]);
        let mut pixels = read(&self.gpu, &target)?;
        if self.config.format == TextureFormat::Bgra8Unorm {
            pixels
                .as_chunks_mut::<4>()
                .0
                .iter_mut()
                .for_each(|pixel| pixel.swap(0, 2));
        }
        RgbaImage::from_raw(size.0, size.1, pixels)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::exact::Block;
    use crate::session::{Decoders, Planes};
    use std::sync::OnceLock;

    #[test]
    fn a_picture_keeps_its_shape_and_its_own_size_is_exact() {
        let area = |x, y, width, height| Area {
            x,
            y,
            width,
            height,
        };
        let picture = (1920, 1080);
        assert_eq!(Area::fit(picture, picture), area(0.0, 0.0, 1920.0, 1080.0));
        assert_eq!(
            Area::fit(picture, (960, 1000)),
            area(0.0, 230.0, 960.0, 540.0)
        );
        assert_eq!(
            Area::fit(picture, (3840, 1080)),
            area(960.0, 0.0, 1920.0, 1080.0)
        );

        // The right one of two monitors, on one with twice as many pixels.
        let part = Monitor {
            x: 1280,
            y: 0,
            width: 640,
            height: 480,
        };
        let shown = Area::fit((640, 480), (1280, 960));
        let all = shown.around(part, picture);
        assert_eq!(all, area(-2560.0, 0.0, 3840.0, 2160.0));
    }

    /// Something to draw with, which can be the CPU. Without it, there is nothing to test.
    fn gpu() -> Option<Gpu> {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        let adapter = pollster::block_on(instance.request_adapter(&Default::default())).ok()?;
        let decoder = decoder::Gpu::open(&adapter, &wgpu::Limits::default());
        let can_decode = decoder.is_some();
        let (device, queue) = match decoder {
            Some(gpu) => (gpu.device, gpu.queue),
            None => pollster::block_on(adapter.request_device(&Default::default())).unwrap(),
        };
        Some(Gpu {
            instance,
            adapter,
            device,
            queue,
            can_decode,
            // So that the tests are about the shader.
            is_imitated: false,
        })
    }

    fn joined(gpu: &Gpu, frames: &[&Frame]) -> Vec<u8> {
        let size = (frames[0].width, frames[0].height);
        let usage = wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC;
        let whole = new_texture(&gpu.device, size, WHOLE, usage);
        let mut joiner = Joiner {
            pipeline: new_pipeline(&gpu.device, wgpu::include_wgsl!("join.wgsl"), WHOLE),
            parts: None,
            made: Upload::default(),
        };
        for frame in frames {
            joiner.join(gpu, frame, &whole);
        }
        read(gpu, &whole).unwrap()
    }

    fn noise(seed: &mut u32, pixels: u32) -> Vec<u8> {
        let values = (0..pixels).map(|_| {
            *seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            16 + (*seed >> 24) as u8 % 225
        });
        values.collect()
    }

    /// The same video as if the GPU had decoded it.
    fn on_gpu(gpu: &Gpu, video: &Video) -> Video {
        let Video::Here(planes) = video else {
            unreachable!()
        };
        let (width, height) = (planes.size.0 as u32, planes.size.1 as u32);
        let [luma, blue, red] = &planes.data;
        let color: Vec<u8> = blue.iter().zip(red).flat_map(|(b, r)| [*b, *r]).collect();
        let half = (width / 2, height / 2);
        let [luma, color] = [
            ((width, height), TextureFormat::R8Unorm, luma),
            (half, TextureFormat::Rg8Unorm, &color),
        ]
        .map(|(size, format, data)| {
            let usage = wgpu::TextureUsages::COPY_DST;
            let texture = new_texture(&gpu.device, size, format, usage);
            write(&gpu.queue, &texture, 0, size, data, width);
            texture.create_view(&Default::default())
        });
        Video::OnGpu(decoder::Decoded {
            size: planes.size,
            luma,
            color,
        })
    }

    /// Compares it with `plain::draw` and with the formula.
    fn check_joined(gpu: &Gpu, frame: &Frame) {
        let shown = joined(gpu, &[frame]);
        assert_eq!(shown[..4], [1, 2, 3, 255]);
        for is_blue_first in [false, true] {
            let mut plain = vec![0; shown.len()];
            let mut there = vec![];
            let mut show =
                |from: usize, bytes: usize, fill: &mut dyn FnMut(&mut [u8]) -> Option<()>| {
                    fill(&mut plain[from..][..bytes])
                };
            plain::draw(frame, is_blue_first, 64 * 4, &mut there, &mut show).unwrap();
            assert_eq!(there, [1; 3]);
            let mut show = |_: usize, _: usize, _: &mut dyn FnMut(&mut [u8]) -> Option<()>| {
                panic!("it is there already")
            };
            plain::draw(frame, is_blue_first, 64 * 4, &mut there, &mut show).unwrap();
            if is_blue_first {
                let pixels = plain.as_chunks_mut::<4>().0.iter_mut();
                pixels.for_each(|pixel| pixel.swap(0, 2));
            }
            assert!(shown.iter().zip(&plain).all(|(a, b)| a.abs_diff(*b) <= 1));
        }
        let mut joiner = frame.join().unwrap();
        let (planes, strides) = joiner.rows(0..48);
        for (index, shown) in shown.as_chunks::<4>().0.iter().enumerate() {
            let (x, y) = (index % 64, index / 64);
            if x < SIDE && y < SIDE {
                assert_eq!(shown[..], [1, 2, 3, 255]);
                continue;
            }
            let value = |plane: usize| f32::from(planes[plane][y * strides[plane] + x]);
            let light = (value(0) - 16.0) / 219.0;
            let [blue, red] = [1, 2].map(|plane| (value(plane) - 128.0) / 224.0);
            let wanted = [
                light + 1.5748 * red,
                light - 0.1873 * blue - 0.4681 * red,
                light + 1.8556 * blue,
            ];
            for (shown, wanted) in shown.iter().zip(wanted) {
                let off = f32::from(*shown) - (wanted * 255.0).clamp(0.0, 255.0);
                assert!(off.abs() <= 1.0, "{x}, {y}: off by {off}");
            }
        }
    }

    #[test]
    fn the_gpu_joins_a_frame_as_the_cpu_does() {
        let Some(gpu) = gpu() else { return };
        const SIZE: (u32, u32) = (64, 48);
        let mut seed = 1_u32;
        let mut video = || {
            let pixels = SIZE.0 * SIZE.1;
            Arc::new(Video::Here(Planes {
                size: (SIZE.0 as usize, SIZE.1 as usize),
                data: [pixels, pixels / 4, pixels / 4].map(|pixels| noise(&mut seed, pixels)),
                strides: [64, 32, 32],
                full_color: false,
            }))
        };
        let block: Block = [3, 2, 1, 255].repeat(SIDE * SIDE).into();
        let mut frame = Frame {
            width: SIZE.0,
            height: SIZE.1,
            average: video(),
            details: Some(video()),
            // Every third block.
            coarse: fae_protocol::color::count((0..12).map(|block| block % 3 == 1)).into(),
            exact: vec![Some([Some(block), None, None, None].into()), None, None],
            versions: [1, 1, 1].into(),
            decoding: None,
            bytes: 0,
        };
        let with_details = frame.details.clone();
        // Last with both videos, because the rest is about that.
        for details in [None, with_details] {
            frame.details = details;
            check_joined(&gpu, &frame);
        }

        // What another decoder makes, after something else, so that it changes in between.
        let shown = joined(&gpu, &[&frame]);
        let average = Arc::new(on_gpu(&gpu, &frame.average));
        let details = frame.details.as_deref();
        let details = details.map(|details| Arc::new(on_gpu(&gpu, details)));
        (frame.average, frame.details) = (average, details);
        assert!(frame.join().is_none());
        let other = Frame {
            average: Arc::new(on_gpu(&gpu, &video())),
            details: Some(Arc::new(on_gpu(&gpu, &video()))),
            ..frame.clone()
        };
        assert!(joined(&gpu, &[&other]) != shown);
        assert!(joined(&gpu, &[&other, &frame]) == shown);
    }

    /// Only does something if the GPU can decode.
    #[test]
    fn the_gpu_decodes_what_the_cpu_does() {
        let Some(gpu) = gpu().filter(|gpu| gpu.can_decode) else {
            eprintln!("This GPU can't decode");
            return;
        };
        // No side is a multiple of 16, so that something is cut off.
        const SIZE: (u32, u32) = (318, 182);
        let there = Arc::new(OnceLock::from(decoder::Gpu {
            device: gpu.device.clone(),
            queue: gpu.queue.clone(),
        }));
        let mut decoders = [there, Arc::default()].map(Decoders::new);
        let settings = fae_x264::Settings {
            width: SIZE.0 as u16,
            height: SIZE.1 as u16,
            full_color: false,
            frames_per_second: 60,
            threads: 1,
            quality: 23,
            is_fast: false,
            more_effort: false,
        };
        let mut encoders =
            [settings, settings].map(|settings| fae_x264::Encoder::new(settings).unwrap());
        let mut seed = 1;
        let mut planes = [SIZE.0 * SIZE.1, SIZE.0 * SIZE.1 / 4, SIZE.0 * SIZE.1 / 4]
            .map(|pixels| noise(&mut seed, pixels));
        for number in 0..8 {
            planes.iter_mut().for_each(|plane| plane.rotate_right(5));
            let [y, blue, red] = &planes;
            let whole = number % 5 == 0;
            let [data, color] = encoders.each_mut().map(|encoder| {
                let picture = fae_x264::Picture {
                    planes: [y, blue, red],
                    strides: [318, 159, 159],
                };
                let shown = encoder.show(picture, whole, 1_000_000).unwrap();
                shown.data.to_vec()
            });
            let picture = fae_protocol::Picture {
                number,
                whole,
                width: SIZE.0 as u16,
                height: SIZE.1 as u16,
                format: fae_protocol::Format::H264,
                data: &data,
                color: &color,
                coarse: &[],
                strips: Vec::new(),
                exact: &[],
            };
            let frames = decoders
                .each_mut()
                .map(|decoders| decoders.decode(&picture).unwrap().unwrap());
            assert!(matches!(*frames[0].average, Video::OnGpu(_)));
            let [new, old] = frames.each_ref().map(|frame| joined(&gpu, &[frame]));
            assert!(new == old, "picture {number} is different");
        }
    }
}
