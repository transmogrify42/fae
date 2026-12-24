//! Draws the desktop's picture in a window, on this computer's GPU.

use crate::exact::{Row, SIDE};
use crate::overlay::{Brush, Overlay, View, page};
use crate::pen::Pen;
use crate::session::Frame;
use crate::ui::{Layer, plain_context};
use fae_protocol::BOARD;
use image::RgbaImage;
use std::sync::Arc;
use wgpu::{CurrentSurfaceTexture, PresentMode, TextureFormat};
use winit::dpi::PhysicalSize;
use winit::event_loop::OwnedDisplayHandle;
use winit::window::Window;

pub struct Painter {
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
    device: wgpu::Device,
    queue: wgpu::Queue,
    pipeline: wgpu::RenderPipeline,
    brush: Brush,
    panels: egui_wgpu::Renderer,
    sampler: wgpu::Sampler,
    picture: Option<Picture>,
    /// How much of the window is for something else, above the picture.
    pub top: u32,
}

/// The last frame, on the GPU.
struct Picture {
    size: (u32, u32),
    full_color: bool,
    planes: [wgpu::Texture; 3],
    /// What is in them. None at first.
    data: [Option<Arc<Vec<u8>>>; 3],
    /// The original pixels, where there are any, and what is in there.
    exact: wgpu::Texture,
    rows: Vec<Option<Row>>,
    bindings: wgpu::BindGroup,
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
}

impl Painter {
    pub fn new(window: Arc<Window>, display: OwnedDisplayHandle) -> Result<Self, String> {
        let size = window.inner_size();
        let mut options = wgpu::InstanceDescriptor::new_without_display_handle();
        options.display = Some(Box::new(display));
        let instance = wgpu::Instance::new(options);
        let surface = instance
            .create_surface(window)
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

        let mut config = surface
            .get_default_config(&adapter, size.width.max(1), size.height.max(1))
            .ok_or("The graphics driver can't draw in this window")?;
        let can = surface.get_capabilities(&adapter);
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
        surface.configure(&device, &config);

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
        Ok(Self {
            brush: Brush::new(&device, config.format),
            panels: egui_wgpu::Renderer::new(&device, config.format, Default::default()),
            surface,
            config,
            device,
            queue,
            pipeline,
            sampler,
            picture: None,
            top: 0,
        })
    }

    pub fn resize(&mut self, size: PhysicalSize<u32>) {
        if size.width > 0 && size.height > 0 {
            (self.config.width, self.config.height) = (size.width, size.height);
            self.surface.configure(&self.device, &self.config);
        }
    }

    /// Where the picture is in the window. None before the first one.
    pub fn area(&self) -> Option<Area> {
        let picture = self.picture.as_ref()?;
        let window = (
            self.config.width,
            self.config.height.saturating_sub(self.top),
        );
        let area = Area::fit(picture.size, window);
        Some(Area {
            y: area.y + self.top as f32,
            ..area
        })
    }

    pub fn set(&mut self, frame: &Frame) {
        let size = (frame.width, frame.height);
        let largest = self.device.limits().max_texture_dimension_2d;
        if size.0.max(size.1) > largest {
            return;
        }
        let kind = (size, frame.full_color);
        if (self.picture.as_ref()).is_none_or(|old| (old.size, old.full_color) != kind) {
            self.picture = Some(self.new_picture(size, frame.full_color));
        }
        let Some(picture) = &mut self.picture else {
            return;
        };
        let planes = picture.planes.iter().zip(&mut picture.data);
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
            self.queue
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
            let mut place = picture.exact.as_image_copy();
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
            self.queue.write_texture(place, pixels, layout, area);
        }
    }

    fn new_picture(&self, (width, height): (u32, u32), full_color: bool) -> Picture {
        let shared = if full_color { 1 } else { 2 };
        let color = (width.div_ceil(shared), height.div_ceil(shared));
        let planes = [(width, height), color, color]
            .map(|(width, height)| self.new_texture(width, height, TextureFormat::R8Unorm));
        let exact = self.new_texture(width, height, TextureFormat::Rgba8Unorm);
        let [y, blue, red] = &planes;
        let views = [y, blue, red, &exact].map(|plane| plane.create_view(&Default::default()));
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
        let bindings = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &self.pipeline.get_bind_group_layout(0),
            entries: &entries,
        });
        Picture {
            size: (width, height),
            full_color,
            planes,
            data: [None, None, None],
            exact,
            rows: vec![None; height.div_ceil(SIDE as u32) as usize],
            bindings,
        }
    }

    fn new_texture(&self, width: u32, height: u32, format: TextureFormat) -> wgpu::Texture {
        self.device.create_texture(&wgpu::TextureDescriptor {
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
        let Some(layer) = layer else {
            return self.show(window, pen, None);
        };
        // Even if nothing can be painted now, because these don't come again.
        let mut textures = std::mem::take(&mut layer.textures);
        for (id, changes) in &textures.set {
            for change in changes {
                self.panels
                    .update_texture(&self.device, &self.queue, *id, change);
            }
        }
        let retry = self.show(window, pen, Some(layer));
        for id in &textures.free {
            self.panels.free_texture(id);
        }
        textures.clear();
        retry
    }

    fn show(&mut self, window: &Window, pen: Option<&Pen>, layer: Option<&Layer>) -> bool {
        let (target, retry) = match self.surface.get_current_texture() {
            CurrentSurfaceTexture::Success(target) => (target, false),
            CurrentSurfaceTexture::Suboptimal(target) => (target, true),
            CurrentSurfaceTexture::Outdated | CurrentSurfaceTexture::Lost => {
                self.surface.configure(&self.device, &self.config);
                return true;
            }
            CurrentSurfaceTexture::Timeout => return true,
            CurrentSurfaceTexture::Occluded | CurrentSurfaceTexture::Validation => return false,
        };
        let view = target.texture.create_view(&Default::default());
        let mut encoder = self.device.create_command_encoder(&Default::default());
        let screen = egui_wgpu::ScreenDescriptor {
            size_in_pixels: [self.config.width, self.config.height],
            pixels_per_point: layer.map_or(1.0, |layer| layer.pixels_per_point),
        };
        let shapes = layer.map_or(&[][..], |layer| &layer.shapes);
        self.panels
            .update_buffers(&self.device, &self.queue, &mut encoder, shapes, &screen);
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
        let scale = window.scale_factor() as f32;
        let mut strokes = Vec::new();
        if let Some(pen) = pen.filter(|pen| pen.is_on_board()) {
            strokes.push(page(pen.view(scale).1, pen.around));
        } else if let (Some(picture), Some(area)) = (&self.picture, self.area()) {
            pass.set_viewport(area.x, area.y, area.width, area.height, 0.0, 1.0);
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &picture.bindings, &[]);
            pass.draw(0..3, 0..1);
        }
        if let Some((overlay, view)) = pen.map(|pen| pen.view(scale)) {
            strokes.extend(overlay.strokes(view));
        }
        let size = (self.config.width, self.config.height);
        self.brush.draw(&self.device, &mut pass, size, &strokes);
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
        self.queue.submit([encoder.finish()]);
        window.pre_present_notify();
        self.queue.present(target);
        if retry {
            self.surface.configure(&self.device, &self.config);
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
        let target = self.device.create_texture(&wgpu::TextureDescriptor {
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
            egui_wgpu::Renderer::new(&self.device, self.config.format, Default::default());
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
                letters.update_texture(&self.device, &self.queue, *id, change);
            }
        }
        textures.clear();
        let shapes = context.tessellate(output.shapes, 1.0);
        let screen = egui_wgpu::ScreenDescriptor {
            size_in_pixels: [size.0, size.1],
            pixels_per_point: 1.0,
        };

        let mut encoder = self.device.create_command_encoder(&Default::default());
        letters.update_buffers(&self.device, &self.queue, &mut encoder, &shapes, &screen);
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
            .draw(&self.device, &mut pass, size, &board.strokes(view));
        letters.render(&mut pass.forget_lifetime(), &shapes, &screen);

        // The rows of this size are as long as a GPU wants them.
        let row = size.0 * 4;
        let buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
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
        self.queue.submit([encoder.finish()]);
        buffer.slice(..).map_async(wgpu::MapMode::Read, |_| {});
        self.device.poll(wgpu::PollType::wait_indefinitely()).ok()?;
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
    }
}
