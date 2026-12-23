//! What other people show over the desktop: where they point, and what they draw.

use crate::picture::Area;
use crate::shapes::{Place, outline};
use fae_protocol::{Light, Line, Person, Point, Shown, Tool};
use std::collections::HashMap;
use std::time::{Duration, Instant};
use wgpu::util::DeviceExt;

/// How long a pointer stays after it has moved.
const POINTING: Duration = Duration::from_secs(5);

/// Everyone has one of these, by their number. The browser has the same.
const COLORS: [u32; 8] = [
    0xc2185b, 0x1565c0, 0xb35900, 0x1b7f5c, 0x7b3fc4, 0x8a6d00, 0x007a8a, 0xc0392b,
];

/// More than anyone could tell apart.
const MOST_POINTERS: usize = 1000;

const WHITE: u32 = 0xffffff;

/// In units that this computer's own apps use.
const LINE: f32 = 1.5;
const POINTER: f32 = 5.0;
/// Shows both on any color.
const EDGE: f32 = 1.0;
/// Below this one, everything stays readable.
const MARKER: f32 = 9.0;
const THROUGH: f32 = 0.35;

/// How dark it is around a light.
const DARK: f32 = 0.68;

/// More than people can draw. A GPU doesn't take any number of them.
const MOST_STROKES: usize = 1_000_000;

/// No line goes on there.
const NOWHERE: Place = [1e9, 1e9];

#[derive(Default)]
pub struct Overlay {
    lines: Vec<Line>,
    pointers: HashMap<u64, (Point, Instant)>,
    light: Option<Light>,
}

/// As the shader has it.
type Stroke = [f32; 12];

/// How a line looks. Half of its width is in pixels of the window.
#[derive(Clone, Copy)]
struct Style {
    half: f32,
    color: u32,
    opacity: f32,
}

impl Style {
    /// `next` is where the line goes on. If something shows through, that part is left out here.
    fn stroke(self, [ax, ay]: Place, [bx, by]: Place, [nx, ny]: Place) -> Stroke {
        let [_, r, g, b] = self.color.to_be_bytes().map(|c| f32::from(c) / 255.0);
        [
            ax,
            ay,
            bx,
            by,
            r,
            g,
            b,
            self.opacity,
            nx,
            ny,
            self.half,
            0.0,
        ]
    }

    fn strokes(self, line: &[Place]) -> impl Iterator<Item = Stroke> {
        // A single point is a line too.
        let at = |index: usize| line.get(index).or(line.last()).copied();
        (0..line.len().saturating_sub(1).max(1)).filter_map(move |index| {
            let next = line.get(index + 2).filter(|_| self.opacity < 1.0);
            Some(self.stroke(at(index)?, at(index + 1)?, *next.unwrap_or(&NOWHERE)))
        })
    }
}

impl Overlay {
    pub fn add(&mut self, shown: Shown) {
        for whose in shown.cleared {
            self.lines.retain(|line| whose != 0 && line.person != whose);
        }
        for whose in shown.undone {
            if let Some(last) = self.lines.iter().rposition(|line| line.person == whose) {
                self.lines.remove(last);
            }
        }
        if let Some(light) = shown.light {
            self.light = Some(light).filter(|light| light.radius > 0);
        }
        for new in shown.lines {
            let mut lines = self.lines.iter_mut();
            match lines.rfind(|line| line.person == new.person) {
                Some(line) if !new.starts => line.points.extend(new.points),
                _ => self.lines.push(new),
            }
        }
        let until = Instant::now() + POINTING;
        for pointer in shown.pointers {
            self.pointers.insert(pointer.person, (pointer.place, until));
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
        // In the middle of the pixel.
        let middle = |point: &Point| [point.x as f32 + 0.5, point.y as f32 + 0.5];
        let place = |[x, y]: Place| {
            [
                area.x + x * area.width / desktop.0.max(1) as f32,
                area.y + y * area.height / desktop.1.max(1) as f32,
            ]
        };
        let color = |person: u64| COLORS[(person % COLORS.len() as u64) as usize];
        let solid = |half: f32, color| Style {
            half: half * scale,
            color,
            opacity: 1.0,
        };
        let mut strokes = Vec::new();
        for line in &self.lines {
            if strokes.len() > MOST_STROKES {
                break;
            }
            let color = color(line.person);
            let styles = if line.tool == Tool::Marker {
                &[Style {
                    opacity: THROUGH,
                    ..solid(MARKER, color)
                }][..]
            } else {
                &[solid(LINE + EDGE, WHITE), solid(LINE, color)]
            };
            let points: Vec<_> = line.points.iter().map(middle).collect();
            let mut lines = outline(line.tool, &points);
            for point in lines.iter_mut().flatten() {
                *point = place(*point);
            }
            for style in styles {
                strokes.extend(lines.iter().flat_map(|line| style.strokes(line)));
            }
        }
        // The drawings get darker too, but not the pointers.
        if let Some(light) = &self.light {
            let at = place(middle(&light.place));
            let radius = f32::from(light.radius) * area.height / desktop.1.max(1) as f32;
            let dark = Style {
                half: radius,
                color: 0,
                opacity: DARK,
            };
            let mut stroke = dark.stroke(at, at, NOWHERE);
            stroke[11] = 1.0;
            strokes.push(stroke);
        }
        for (person, (point, _)) in self.pointers.iter().take(MOST_POINTERS) {
            let place = [place(middle(point))];
            strokes.extend(solid(POINTER + EDGE, WHITE).strokes(&place));
            strokes.extend(solid(POINTER, color(*person)).strokes(&place));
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
        let parts = wgpu::vertex_attr_array![0 => Float32x4, 1 => Float32x4, 2 => Float32x4];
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
            tool: Tool::Pen,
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
        // First in white and then in color, from the first point to the last.
        let half = strokes.len() / 2;
        let [first, last] = [strokes[half], strokes[strokes.len() - 1]];
        assert_eq!((first[..2].to_vec(), first[10]), (vec![11.0, 21.0], 3.0));
        assert_eq!(last[2..4], [209.0, 119.0]);
        assert_eq!(strokes[0][10], 5.0);
        overlay.add(Shown {
            cleared: vec![2],
            ..Shown::default()
        });
        assert_eq!(overlay.lines.len(), 1);
        overlay.add(Shown {
            undone: vec![1],
            ..Shown::default()
        });
        assert!(overlay.lines.is_empty());

        // A server that wants to do harm can send any number of these.
        let oval = Line {
            tool: Tool::Oval,
            ..line(true, &[(1, 1)])
        };
        overlay.add(Shown {
            lines: vec![oval; 50_000],
            ..Shown::default()
        });
        assert!(overlay.strokes((100, 50), area, 2.0).len() < 2 * MOST_STROKES);
    }
}
