//! Draws the desktop's picture in a window, on this computer's GPU.

use crate::exact::{Row, SIDE};
use crate::overlay::{Brush, Overlay, Stroke, View, page};
use crate::pen::Pen;
use crate::session::{Frame, Planes};
use crate::ui::{Layer, plain_context};
use fae_protocol::color::chosen;
use fae_protocol::{BOARD, Monitor};
use image::RgbaImage;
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
}

pub struct Painter {
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
    gpu: Gpu,
    joiner: Joiner,
    pipeline: wgpu::RenderPipeline,
    brush: Brush,
    panels: egui_wgpu::Renderer,
    sampler: wgpu::Sampler,
    picture: Option<Picture>,
    /// The only part of the picture that this window shows, if there is one, and where the shader
    /// finds it.
    part: Option<Monitor>,
    part_there: wgpu::Buffer,
    /// How much of the window is for something else, above the picture.
    pub top: u32,
    /// The same on its left.
    pub left: u32,
}

/// The last frame, on the GPU.
struct Picture {
    size: (u32, u32),
    /// Other windows show the same one.
    whole: wgpu::Texture,
    bindings: wgpu::BindGroup,
}

/// Puts the parts of a frame together into one picture.
struct Joiner {
    pipeline: wgpu::RenderPipeline,
    parts: Option<Parts>,
}

/// The parts of the last frame, on the GPU.
struct Parts {
    average: Video,
    /// Tiny if there is no second video.
    details: Video,
    /// The original pixels, where there are any, and what is in them.
    exact: wgpu::Texture,
    rows: Vec<Option<Row>>,
    /// Has one value for each block.
    coarse: wgpu::Texture,
    counts: Arc<[u8]>,
    bindings: wgpu::BindGroup,
}

/// The planes of one video.
struct Video {
    size: (u32, u32),
    full_color: bool,
    planes: [wgpu::Texture; 3],
    /// What is in them. None at first.
    data: Option<Arc<Planes>>,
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
        let adapter = instance.request_adapter(&wgpu::RequestAdapterOptions {
            compatible_surface: Some(&surface),
            ..Default::default()
        });
        let adapter = pollster::block_on(adapter)
            .map_err(|reason| format!("Found nothing to draw with: {reason}"))?;
        let limits = wgpu::Limits::downlevel_webgl2_defaults().using_resolution(adapter.limits());
        let device = adapter.request_device(&wgpu::DeviceDescriptor {
            required_limits: limits,
            ..Default::default()
        });
        let (device, queue) = pollster::block_on(device)
            .map_err(|reason| format!("Can't use the graphics driver: {reason}"))?;
        let gpu = Gpu {
            instance,
            adapter,
            device,
            queue,
        };
        Self::with(gpu, surface, &window)
    }

    /// One for another window, which shows the same picture.
    pub fn beside(&self, window: Arc<Window>) -> Result<Self, String> {
        let surface = (self.gpu.instance)
            .create_surface(Arc::clone(&window))
            .map_err(|reason| format!("Can't draw in another window: {reason}"))?;
        Self::with(self.gpu.clone(), surface, &window)
    }

    fn with(gpu: Gpu, surface: wgpu::Surface<'static>, window: &Window) -> Result<Self, String> {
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
        surface.configure(device, &config);

        let shader = wgpu::include_wgsl!("picture.wgsl");
        let pipeline = new_pipeline(device, shader, config.format);
        let joiner = Joiner {
            pipeline: new_pipeline(device, wgpu::include_wgsl!("join.wgsl"), WHOLE),
            parts: None,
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
            panels: egui_wgpu::Renderer::new(device, config.format, Default::default()),
            surface,
            config,
            gpu,
            part: None,
            part_there,
            joiner,
            pipeline,
            sampler,
            picture: None,
            top: 0,
            left: 0,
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
        let window = (
            self.config.width.saturating_sub(self.left),
            self.config.height.saturating_sub(self.top),
        );
        let area = Area::fit(size, window);
        Some(Area {
            x: area.x + self.left as f32,
            y: area.y + self.top as f32,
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
    pub fn share(&mut self, other: &Self) {
        let theirs = other.picture.as_ref().map(|picture| &picture.whole);
        let ours = self.picture.as_ref().map(|picture| &picture.whole);
        if ours != theirs {
            self.picture = theirs.map(|theirs| self.picture_of(theirs.clone()));
        }
    }

    pub fn set(&mut self, frame: &Frame) {
        let size = (frame.width, frame.height);
        let largest = self.gpu.device.limits().max_texture_dimension_2d;
        if size.0.max(size.1) > largest {
            return;
        }
        if self.picture.as_ref().is_none_or(|old| old.size != size) {
            let usage = wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC;
            let whole = new_texture(&self.gpu.device, size, WHOLE, usage);
            self.picture = Some(self.picture_of(whole));
        }
        if let Some(picture) = &self.picture {
            self.joiner.join(&self.gpu, frame, &picture.whole);
        }
    }

    /// What the desktop shows now, without anything over it.
    pub fn shown(&self) -> Option<RgbaImage> {
        let whole = &self.picture.as_ref()?.whole;
        let pixels = read(&self.gpu, whole)?;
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
                self.panels
                    .update_texture(&self.gpu.device, &self.gpu.queue, *id, change);
            }
        }
        let retry = self.show(window, strokes, has_picture, Some(layer));
        for id in &textures.free {
            self.panels.free_texture(id);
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
        let view = target.texture.create_view(&Default::default());
        let mut encoder = self.gpu.device.create_command_encoder(&Default::default());
        let screen = egui_wgpu::ScreenDescriptor {
            size_in_pixels: [self.config.width, self.config.height],
            pixels_per_point: layer.map_or(1.0, |layer| layer.pixels_per_point),
        };
        let shapes = layer.map_or(&[][..], |layer| &layer.shapes);
        self.panels.update_buffers(
            &self.gpu.device,
            &self.gpu.queue,
            &mut encoder,
            shapes,
            &screen,
        );
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                    store: wgpu::StoreOp::Store,
                },
            })],
            ..Default::default()
        });
        let shown = self.picture.as_ref().zip(self.shown_area());
        if let Some((picture, area)) = shown.filter(|_| has_picture) {
            // As shares of the picture.
            let (width, height) = picture.size;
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
            pass.set_viewport(area.x, area.y, area.width, area.height, 0.0, 1.0);
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &picture.bindings, &[]);
            pass.draw(0..3, 0..1);
        }
        let size = (self.config.width, self.config.height);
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
        self.panels.render(&mut pass, shapes, &screen);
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
    fn join(&mut self, gpu: &Gpu, frame: &Frame, whole: &wgpu::Texture) {
        let size = (frame.width, frame.height);
        let details = frame.details.as_deref();
        let fits = |parts: &Parts| {
            parts.average.size == size
                && parts.average.full_color == frame.average.full_color
                && (parts.details.size == size) == details.is_some()
        };
        if !self.parts.as_ref().is_some_and(fits) {
            self.parts = Some(self.new_parts(&gpu.device, frame));
        }
        let Some(parts) = &mut self.parts else { return };
        parts.average.set(&gpu.queue, &frame.average);
        if let Some(details) = &frame.details {
            parts.details.set(&gpu.queue, details);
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

    fn new_parts(&self, device: &wgpu::Device, frame: &Frame) -> Parts {
        let size = (frame.width, frame.height);
        let average = Video::new(device, size, frame.average.full_color);
        // The shader sees from its size that it doesn't count.
        let small = if frame.details.is_some() {
            size
        } else {
            (2, 2)
        };
        let details = Video::new(device, small, false);
        let blocks = (blocks(size.0), blocks(size.1));
        let usage = wgpu::TextureUsages::COPY_DST;
        let exact = new_texture(device, size, TextureFormat::Rgba8Unorm, usage);
        let coarse = new_texture(device, blocks, TextureFormat::R8Uint, usage);
        let [y, blue, red] = &average.planes;
        let [places, blue_diagonal, red_diagonal] = &details.planes;
        let views = [
            y,
            blue,
            red,
            places,
            blue_diagonal,
            red_diagonal,
            &exact,
            &coarse,
        ]
        .map(|texture| texture.create_view(&Default::default()));
        let views = views.each_ref().map(wgpu::BindingResource::TextureView);
        let bindings = bind(device, &self.pipeline, views);
        Parts {
            average,
            details,
            exact,
            rows: vec![None; blocks.1 as usize],
            coarse,
            counts: Arc::default(),
            bindings,
        }
    }
}

impl Parts {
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
            let nothing;
            let pixels = if let Some(new) = new {
                &new[..]
            } else {
                nothing = vec![0; (size.0 * size.1 * 4) as usize];
                &nothing
            };
            write(queue, &self.exact, top, size, pixels, size.0 * 4);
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

impl Video {
    fn new(device: &wgpu::Device, size: (u32, u32), full_color: bool) -> Self {
        let shared = if full_color { 1 } else { 2 };
        let color = (size.0.div_ceil(shared), size.1.div_ceil(shared));
        let usage = wgpu::TextureUsages::COPY_DST;
        Self {
            size,
            full_color,
            planes: [size, color, color]
                .map(|size| new_texture(device, size, TextureFormat::R8Unorm, usage)),
            data: None,
        }
    }

    fn set(&mut self, queue: &wgpu::Queue, new: &Arc<Planes>) {
        if self.data.as_ref().is_some_and(|old| Arc::ptr_eq(old, new)) {
            return;
        }
        for ((texture, data), stride) in self.planes.iter().zip(&new.data).zip(new.strides) {
            let size = (texture.width(), texture.height());
            write(queue, texture, 0, size, data, stride as u32);
        }
        self.data = Some(Arc::clone(new));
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
fn new_texture(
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
fn bind<const COUNT: usize>(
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

    /// Needs something to draw with, which can be the CPU. Without it, there is nothing to test.
    #[test]
    fn the_gpu_joins_a_frame_as_the_cpu_does() {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        let adapter = pollster::block_on(instance.request_adapter(&Default::default()));
        let Ok(adapter) = adapter else { return };
        let device = pollster::block_on(adapter.request_device(&Default::default()));
        let (device, queue) = device.unwrap();
        let gpu = Gpu {
            instance,
            adapter,
            device,
            queue,
        };

        // A row of 64 pixels is as long as a GPU wants it.
        const SIZE: (u32, u32) = (64, 48);
        let mut seed = 1_u32;
        let mut plane = |pixels: u32| -> Vec<u8> {
            let values = (0..pixels).map(|_| {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                16 + (seed >> 24) as u8 % 225
            });
            values.collect()
        };
        let mut planes = || {
            let pixels = SIZE.0 * SIZE.1;
            Arc::new(Planes {
                size: (SIZE.0 as usize, SIZE.1 as usize),
                data: [pixels, pixels / 4, pixels / 4].map(&mut plane),
                strides: [64, 32, 32],
                full_color: false,
            })
        };
        let mut exact = vec![0; 64 * SIDE * 4];
        exact[..4].copy_from_slice(&[1, 2, 3, 255]);
        let frame = Frame {
            width: SIZE.0,
            height: SIZE.1,
            average: planes(),
            details: Some(planes()),
            // Every third block.
            coarse: fae_protocol::color::count((0..12).map(|block| block % 3 == 1)).into(),
            exact: vec![Some(exact.into()), None, None],
            bytes: 0,
        };

        let usage = wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC;
        let whole = new_texture(&gpu.device, SIZE, WHOLE, usage);
        let mut joiner = Joiner {
            pipeline: new_pipeline(&gpu.device, wgpu::include_wgsl!("join.wgsl"), WHOLE),
            parts: None,
        };
        joiner.join(&gpu, &frame, &whole);
        let shown = read(&gpu, &whole).unwrap();

        assert_eq!(shown[..4], [1, 2, 3, 255]);
        let (planes, strides) = frame.join();
        for (index, shown) in shown.as_chunks::<4>().0.iter().enumerate().skip(1) {
            let (x, y) = (index % 64, index / 64);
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
}
