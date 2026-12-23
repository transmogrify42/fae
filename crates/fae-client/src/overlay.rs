//! What other people show over the desktop: where they point, and what they draw.

use crate::picture::Area;
use fae_protocol::{Line, Person, Point, Shown};
use std::collections::HashMap;
use std::time::{Duration, Instant};
use wgpu::util::DeviceExt;

/// How long a pointer stays after it has moved.
const POINTING: Duration = Duration::from_secs(5);

/// Everyone has one of these, by their number. The browser has the same.
const COLORS: [u32; 8] = [
    0xc2185b, 0x1565c0, 0xb35900, 0x1b7f5c, 0x7b3fc4, 0x8a6d00, 0x007a8a, 0xc0392b,
];

const WHITE: u32 = 0xffffff;

/// In units that this computer's own apps use.
const LINE: f32 = 1.5;
const POINTER: f32 = 5.0;
/// Shows both on any color.
const EDGE: f32 = 1.0;

#[derive(Default)]
pub struct Overlay {
    lines: Vec<Line>,
    pointers: HashMap<u64, (Point, Instant)>,
}

/// As the shader has it.
type Stroke = [f32; 8];

impl Overlay {
    pub fn add(&mut self, shown: Shown) {
        for whose in shown.cleared {
            self.lines.retain(|line| whose != 0 && line.person != whose);
        }
        for new in shown.lines {
            let mut lines = self.lines.iter_mut();
            match lines.rfind(|line| line.person == new.person) {
                Some(line) if !new.starts => line.points.extend(new.points),
                _ => self.lines.push(new),
            }
        }
        let until = Instant::now() + POINTING;
        for (person, place) in shown.pointers {
            self.pointers.insert(person, (place, until));
        }
    }

    /// Forgets the pointers of those who have left.
    pub fn keep(&mut self, people: &[Person]) {
        self.pointers
            .retain(|number, _| people.iter().any(|person| person.number == *number));
    }

    /// Hides pointers that haven't moved for a while. Returns whether that changes something.
    pub fn fade(&mut self) -> bool {
        let now = Instant::now();
        let before = self.pointers.len();
        self.pointers.retain(|_, (_, until)| *until > now);
        self.pointers.len() < before
    }

    /// When to do that next.
    pub fn next_fade(&self) -> Option<Instant> {
        self.pointers.values().map(|(_, until)| *until).min()
    }

    /// `scale` is how many pixels a unit has.
    pub fn strokes(&self, desktop: (u32, u32), area: Area, scale: f32) -> Vec<Stroke> {
        let place = |point: &Point| {
            [
                area.x + (point.x as f32 + 0.5) * area.width / desktop.0.max(1) as f32,
                area.y + (point.y as f32 + 0.5) * area.height / desktop.1.max(1) as f32,
            ]
        };
        let stroke = |[ax, ay]: [f32; 2], [bx, by]: [f32; 2], half: f32, color: u32| {
            let [_, r, g, b] = color.to_be_bytes().map(|part| f32::from(part) / 255.0);
            [ax, ay, bx, by, half * scale, r, g, b]
        };
        let color = |person: u64| COLORS[(person % COLORS.len() as u64) as usize];
        let mut strokes = Vec::new();
        for line in &self.lines {
            for (half, color) in [(LINE + EDGE, WHITE), (LINE, color(line.person))] {
                // A single point is a line too.
                let ends = line.points.iter().skip(1).chain(line.points.last());
                let parts = line.points.iter().zip(ends);
                strokes.extend(parts.map(|(a, b)| stroke(place(a), place(b), half, color)));
            }
        }
        for (person, (point, _)) in &self.pointers {
            let place = place(point);
            strokes.push(stroke(place, place, POINTER + EDGE, WHITE));
            strokes.push(stroke(place, place, POINTER, color(*person)));
        }
        strokes
    }
}

/// Draws strokes on the GPU.
pub struct Pen {
    pipeline: wgpu::RenderPipeline,
}

impl Pen {
    pub fn new(device: &wgpu::Device, format: wgpu::TextureFormat) -> Self {
        let shader = device.create_shader_module(wgpu::include_wgsl!("overlay.wgsl"));
        let parts = wgpu::vertex_attr_array![0 => Float32x4, 1 => Float32, 2 => Float32x3];
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: None,
            layout: None,
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: None,
                compilation_options: Default::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: size_of::<Stroke>() as u64,
                    step_mode: wgpu::VertexStepMode::Instance,
                    attributes: &parts,
                })],
            },
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleStrip,
                ..Default::default()
            },
            depth_stencil: None,
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: None,
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache: None,
        });
        Self { pipeline }
    }

    pub fn draw(
        &self,
        device: &wgpu::Device,
        pass: &mut wgpu::RenderPass,
        window: (u32, u32),
        strokes: &[Stroke],
    ) {
        if strokes.is_empty() {
            return;
        }
        let bytes =
            |numbers: &[f32]| -> Vec<u8> { numbers.iter().flat_map(|n| n.to_ne_bytes()).collect() };
        let buffer = |contents: &[u8], usage| {
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: None,
                contents,
                usage,
            })
        };
        let size = bytes(&[window.0 as f32, window.1 as f32, 0.0, 0.0]);
        let size = buffer(&size, wgpu::BufferUsages::UNIFORM);
        let bindings = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &self.pipeline.get_bind_group_layout(0),
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: size.as_entire_binding(),
            }],
        });
        let all = buffer(&bytes(strokes.as_flattened()), wgpu::BufferUsages::VERTEX);
        pass.set_viewport(0.0, 0.0, window.0 as f32, window.1 as f32, 0.0, 1.0);
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &bindings, &[]);
        pass.set_vertex_buffer(0, all.slice(..));
        pass.draw(0..4, 0..strokes.len() as u32);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drawings_line_up_with_the_picture() {
        let line = |starts, points: &[(i32, i32)]| Line {
            person: 1,
            starts,
            points: points.iter().map(|&(x, y)| Point { x, y }).collect(),
        };
        let mut overlay = Overlay::default();
        for line in [line(true, &[(0, 0), (99, 0)]), line(false, &[(99, 49)])] {
            overlay.add(Shown {
                lines: vec![line],
                ..Shown::default()
            });
        }
        let area = Area {
            x: 10.0,
            y: 20.0,
            width: 200.0,
            height: 100.0,
        };
        let strokes = overlay.strokes((100, 50), area, 2.0);
        // Two parts and an end, first in white and then in color.
        assert_eq!(strokes.len(), 6);
        assert_eq!(strokes[3][..5], [11.0, 21.0, 209.0, 21.0, 3.0]);
        assert_eq!(strokes[4][..4], [209.0, 21.0, 209.0, 119.0]);
        overlay.add(Shown {
            cleared: vec![2],
            ..Shown::default()
        });
        assert_eq!(overlay.lines.len(), 1);
        overlay.add(Shown {
            cleared: vec![0],
            ..Shown::default()
        });
        assert!(overlay.lines.is_empty());
    }
}
