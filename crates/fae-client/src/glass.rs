//! Frosted glass over the desktop, which egui can't draw.

use crate::picture::{bind, new_texture};
use egui::{Color32, Rect};
use wgpu::util::DeviceExt as _;
use wgpu::{Color, LoadOp, StoreOp, TextureFormat, TextureUsages};

/// One piece of it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pane {
    /// In points.
    pub area: Rect,
    pub radius: f32,
    pub tint: Color32,
    /// How far the shadow around it goes, and how dark it is.
    pub shadow: (f32, f32),
}

/// How strong the blur is, in points.
const BLUR: f32 = 28.0;

pub struct Glass {
    blur: wgpu::RenderPipeline,
    pane: wgpu::RenderPipeline,
    sampler: wgpu::Sampler,
    format: TextureFormat,
    /// The picture gets smaller in each, because a blur has nothing small in it. The last one is
    /// there twice, for a blur across and one down.
    steps: Vec<wgpu::Texture>,
}

impl Glass {
    pub fn new(device: &wgpu::Device, sampler: &wgpu::Sampler, format: TextureFormat) -> Self {
        let shader = device.create_shader_module(wgpu::include_wgsl!("glass.wgsl"));
        let pipeline = |corner, color, blend| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: None,
                layout: None,
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some(corner),
                    compilation_options: Default::default(),
                    buffers: &[],
                },
                primitive: Default::default(),
                depth_stencil: None,
                multisample: Default::default(),
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some(color),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format,
                        blend,
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        let over = wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING;
        Self {
            blur: pipeline("blur_corner", "blur_color", None),
            pane: pipeline("pane_corner", "pane_color", Some(over)),
            sampler: sampler.clone(),
            format,
            steps: Vec::new(),
        }
    }

    /// Blurs what is behind it. `paint` draws that into a view that is this much smaller than the
    /// window.
    pub fn blur(
        &mut self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        window: (u32, u32),
        scale: f32,
        paint: impl FnOnce(&mut wgpu::RenderPass, f32),
    ) {
        let halves = 3 + scale.log2().round().max(0.0) as u32;
        let smaller = |times: u32| ((window.0 >> times).max(1), (window.1 >> times).max(1));
        let is_same = self.steps.first().is_some_and(|first| {
            (first.width(), first.height()) == smaller(1) && self.steps.len() as u32 == halves + 2
        });
        if !is_same {
            let steps = (1..=halves).chain([halves, halves]);
            let new = |times| {
                let usage = TextureUsages::RENDER_ATTACHMENT;
                new_texture(device, smaller(times), self.format, usage)
            };
            self.steps = steps.map(new).collect();
        }
        paint(&mut begin(encoder, &view(&self.steps[0])), 0.5);
        let deviation = BLUR * scale / (1 << halves) as f32;
        let last = self.steps.len() - 1;
        for step in 1..=last {
            let (from, to) = (&self.steps[step - 1], &self.steps[step]);
            let (across, down) = (1.0 / to.width() as f32, 1.0 / to.height() as f32);
            let about = match last - step {
                0 => [0.0, down, deviation, 0.0],
                1 => [across, 0.0, deviation, 0.0],
                _ => [0.0; 4],
            };
            let mut pass = begin(encoder, &view(to));
            self.draw(device, &mut pass, &self.blur, from, &about);
        }
    }

    /// Draws one over what is in the window, with what was blurred last.
    pub fn paint(
        &self,
        device: &wgpu::Device,
        pass: &mut wgpu::RenderPass,
        window: (u32, u32),
        scale: f32,
        pane: &Pane,
    ) {
        let Some(blurred) = self.steps.last() else {
            return;
        };
        let area = pane.area * scale;
        let [r, g, b, a] = pane.tint.to_srgba_unmultiplied();
        let [r, g, b, a] = [r, g, b, a].map(|part| f32::from(part) / 255.0);
        let about = [
            area.left(),
            area.top(),
            area.width(),
            area.height(),
            r,
            g,
            b,
            a,
            window.0 as f32,
            window.1 as f32,
            pane.radius * scale,
            pane.shadow.0 * scale,
            pane.shadow.1,
            0.0,
            0.0,
            0.0,
        ];
        self.draw(device, pass, &self.pane, blurred, &about);
    }

    fn draw(
        &self,
        device: &wgpu::Device,
        pass: &mut wgpu::RenderPass,
        pipeline: &wgpu::RenderPipeline,
        from: &wgpu::Texture,
        about: &[f32],
    ) {
        let bytes: Vec<u8> = about.iter().flat_map(|part| part.to_ne_bytes()).collect();
        let about = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: None,
            contents: &bytes,
            usage: wgpu::BufferUsages::UNIFORM,
        });
        let resources = [
            wgpu::BindingResource::Sampler(&self.sampler),
            wgpu::BindingResource::TextureView(&view(from)),
            about.as_entire_binding(),
        ];
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, &bind(device, pipeline, resources), &[]);
        pass.draw(0..3, 0..1);
    }
}

fn view(texture: &wgpu::Texture) -> wgpu::TextureView {
    texture.create_view(&Default::default())
}

fn begin<'a>(
    encoder: &'a mut wgpu::CommandEncoder,
    view: &wgpu::TextureView,
) -> wgpu::RenderPass<'a> {
    encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view,
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations {
                load: LoadOp::Clear(Color::BLACK),
                store: StoreOp::Store,
            },
        })],
        ..Default::default()
    })
}
