//! Draws the desktop's picture in a window, on this computer's GPU.

use crate::exact::{Row, SIDE};
use crate::overlay::{Brush, Overlay, Stroke, View, page};
use crate::pen::Pen;
use crate::session::Frame;
use crate::ui::{Layer, plain_context};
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
    textures: Arc<Textures>,
    /// What is in the planes. None at first.
    data: [Option<Arc<Vec<u8>>>; 3],
    /// What is in the original pixels.
    rows: Vec<Option<Row>>,
    bindings: wgpu::BindGroup,
}

struct Textures {
    size: (u32, u32),
    full_color: bool,
    planes: [wgpu::Texture; 3],
    /// The original pixels, where there are any.
    exact: wgpu::Texture,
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

        let shader = device.create_shader_module(wgpu::include_wgsl!("picture.wgsl"));
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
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
                targets: &[Some(config.format.into())],
            }),
            multiview_mask: None,
            cache: None,
        });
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
        let size = self.picture.as_ref()?.textures.size;
        Some(self.part().map_or(area, |part| area.around(part, size)))
    }

    /// The same for the part that shows.
    fn shown_area(&self) -> Option<Area> {
        let size = self.picture.as_ref()?.textures.size;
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
        let size = self.picture.as_ref()?.textures.size;
        self.part.filter(|part| {
            let ends = Monitor::whole(&[*part]);
            u32::from(ends.0) <= size.0 && u32::from(ends.1) <= size.1
        })
    }

    /// Shows the picture of another window's painter.
    pub fn share(&mut self, other: &Self) {
        let theirs = other.picture.as_ref().map(|picture| &picture.textures);
        let ours = self.picture.as_ref().map(|picture| &picture.textures);
        let is_same = match (ours, theirs) {
            (Some(ours), Some(theirs)) => Arc::ptr_eq(ours, theirs),
            (None, None) => true,
            _ => false,
        };
        if !is_same {
            self.picture = theirs.map(|theirs| self.picture_of(Arc::clone(theirs)));
        }
    }

    pub fn set(&mut self, frame: &Frame) {
        let size = (frame.width, frame.height);
        let largest = self.gpu.device.limits().max_texture_dimension_2d;
        if size.0.max(size.1) > largest {
            return;
        }
        let kind = (size, frame.full_color);
        let old = self.picture.as_ref().map(|old| &old.textures);
        if old.is_none_or(|old| (old.size, old.full_color) != kind) {
            let textures = self.new_textures(size, frame.full_color);
            self.picture = Some(self.picture_of(textures.into()));
        }
        let Some(picture) = &mut self.picture else {
            return;
        };
        let planes = picture.textures.planes.iter().zip(&mut picture.data);
        let new = frame.planes.iter().zip(frame.strides);
        for ((texture, old), (data, stride)) in planes.zip(new) {
            if old.as_ref().is_some_and(|old| Arc::ptr_eq(old, data)) {
                continue;
            }
            *old = Some(Arc::clone(data));
            let layout = wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(stride),
                rows_per_image: None,
            };
            self.gpu
                .queue
                .write_texture(texture.as_image_copy(), data, layout, texture.size());
        }
        for ((row, old), new) in (0..).zip(&mut picture.rows).zip(&frame.exact) {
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
            let area = wgpu::Extent3d {
                width: frame.width,
                height: (frame.height - top).min(SIDE as u32),
                depth_or_array_layers: 1,
            };
            let mut place = picture.textures.exact.as_image_copy();
            place.origin.y = top;
            let layout = wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(frame.width * 4),
                rows_per_image: None,
            };
            let nothing = vec![
                0;
                if new.is_none() {
                    (area.width * area.height * 4) as usize
                } else {
                    0
                }
            ];
            let pixels = new.as_deref().unwrap_or(&nothing);
            self.gpu.queue.write_texture(place, pixels, layout, area);
        }
    }

    fn new_textures(&self, (width, height): (u32, u32), full_color: bool) -> Textures {
        let shared = if full_color { 1 } else { 2 };
        let color = (width.div_ceil(shared), height.div_ceil(shared));
        let planes = [(width, height), color, color]
            .map(|(width, height)| self.new_texture(width, height, TextureFormat::R8Unorm));
        Textures {
            size: (width, height),
            full_color,
            planes,
            exact: self.new_texture(width, height, TextureFormat::Rgba8Unorm),
        }
    }

    fn picture_of(&self, textures: Arc<Textures>) -> Picture {
        let [y, blue, red] = &textures.planes;
        let views =
            [y, blue, red, &textures.exact].map(|plane| plane.create_view(&Default::default()));
        let mut entries = vec![wgpu::BindGroupEntry {
            binding: 0,
            resource: wgpu::BindingResource::Sampler(&self.sampler),
        }];
        entries.extend(
            (1..)
                .zip(&views)
                .map(|(binding, view)| wgpu::BindGroupEntry {
                    binding,
                    resource: wgpu::BindingResource::TextureView(view),
                }),
        );
        entries.push(wgpu::BindGroupEntry {
            binding: 5,
            resource: self.part_there.as_entire_binding(),
        });
        let bindings = self
            .gpu
            .device
            .create_bind_group(&wgpu::BindGroupDescriptor {
                label: None,
                layout: &self.pipeline.get_bind_group_layout(0),
                entries: &entries,
            });
        let rows = textures.size.1.div_ceil(SIDE as u32);
        Picture {
            data: [None, None, None],
            rows: vec![None; rows as usize],
            bindings,
            textures,
        }
    }

    fn new_texture(&self, width: u32, height: u32, format: TextureFormat) -> wgpu::Texture {
        self.gpu.device.create_texture(&wgpu::TextureDescriptor {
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
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        })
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
            let (width, height) = picture.textures.size;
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

        // The rows of this size are as long as a GPU wants them.
        let row = size.0 * 4;
        let buffer = self.gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: u64::from(row * size.1),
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
        encoder.copy_texture_to_buffer(target.as_image_copy(), copy, extent);
        self.gpu.queue.submit([encoder.finish()]);
        buffer.slice(..).map_async(wgpu::MapMode::Read, |_| {});
        self.gpu
            .device
            .poll(wgpu::PollType::wait_indefinitely())
            .ok()?;
        let mut pixels = buffer.slice(..).get_mapped_range().ok()?.to_vec();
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
}
