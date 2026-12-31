//! What people show each other over the desktop or on the whiteboard: where they point, and what
//! they draw.

use crate::people::People;
use crate::picture::Area;
use crate::ui::{bold, color_of, opaque};
use egui::text::{LayoutJob, TextFormat, TextWrapping};
use egui::{Color32, CornerRadius, Pos2, Rect, Stroke as Edge, Vec2, pos2, vec2};
use fae_protocol::shapes::{Place, hits, outline};
use fae_protocol::{Light, Line, Look, Mark, Person, Point, Shown, Tool};
use std::collections::HashMap;
use std::time::{Duration, Instant};
use wgpu::util::DeviceExt;

/// How long a pointer stays after it has moved.
const POINTING: Duration = Duration::from_secs(5);

/// More than anyone could tell apart.
const MOST_POINTERS: usize = 1000;

const WHITE: u32 = 0xffffff;

/// In units that this computer's own apps use.
const LINE: f32 = 1.5;
/// Shows it on any color.
const EDGE: f32 = 1.25;
/// Below this one, everything stays readable.
const MARKER: f32 = 9.0;
const THROUGH: f32 = 0.35;

/// The same on the whiteboard, in its own pixels, so that everyone sees the same page.
const BOARD_LINE: f32 = 2.0;
const BOARD_MARKER: f32 = 12.0;

/// How far apart its dots are, and what is around it in the light and in the dark.
const DOTS: f32 = 40.0;
pub const AROUND: [u32; 2] = [0xe4e4ea, 0x131316];

/// How dark it is around a light.
const DARK: f32 = 0.68;

/// More than people can draw. A GPU doesn't take any number of them.
const MOST_STROKES: usize = 1_000_000;

/// No line goes on there.
const NOWHERE: Place = [1e9, 1e9];

/// How wide the name of someone can be, and how high it is.
const NAME: f32 = 192.0;
const TAG: f32 = 21.0;

#[derive(Clone, Copy)]
struct Pointed {
    place: Point,
    look: Look,
    until: Instant,
}

/// What people have drawn in one place.
#[derive(Default)]
pub struct Overlay {
    lines: Vec<Line>,
    pointers: HashMap<u64, Pointed>,
    light: Option<Light>,
}

/// How an overlay lies in the window.
#[derive(Clone, Copy)]
pub struct View {
    /// In pixels of the window.
    pub area: Area,
    /// In the pixels that people draw on.
    pub size: (u32, u32),
    /// How many pixels of the window a point has.
    pub scale: f32,
    pub is_board: bool,
}

impl View {
    /// Where that is in the window, in pixels.
    fn place(&self, [x, y]: Place) -> Place {
        [
            self.area.x + x * self.area.width / self.size.0.max(1) as f32,
            self.area.y + y * self.fit(),
        ]
    }

    fn fit(&self) -> f32 {
        self.area.height / self.size.1.max(1) as f32
    }

    /// The same in points.
    fn position(&self, point: Point) -> Pos2 {
        let [x, y] = self.place(middle(&point));
        pos2(x / self.scale, y / self.scale)
    }
}

/// In the middle of the pixel.
fn middle(point: &Point) -> Place {
    [point.x as f32 + 0.5, point.y as f32 + 0.5]
}

/// How far apart the lines of a text are.
pub fn line_height(size: f32) -> f32 {
    size * 1.3
}

fn lay_out(text: &str, size: f32, color: Color32) -> LayoutJob {
    let format = TextFormat {
        font_id: bold(size),
        line_height: Some(line_height(size)),
        color,
        ..Default::default()
    };
    let mut job = LayoutJob::single_section(text.to_owned(), format);
    job.wrap = TextWrapping::no_max_width();
    job
}

/// How large a text is.
pub fn measure(context: &egui::Context, text: &str, size: f32) -> (f32, f32) {
    let job = lay_out(text, size, Color32::BLACK);
    let galley = context.fonts_mut(|fonts| fonts.layout_job(job));
    (galley.size().x, galley.size().y)
}

/// As the shader has it.
pub type Stroke = [f32; 12];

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
        shown
            .cleared
            .into_iter()
            .for_each(|whose| self.clear(whose));
        shown.undone.into_iter().for_each(|whose| self.undo(whose));
        shown.erased.into_iter().for_each(|mark| self.erase(mark));
        if let Some(light) = shown.light {
            self.set_light(light);
        }
        shown.lines.into_iter().for_each(|line| self.draw(line));
        let until = Instant::now() + POINTING;
        for pointer in shown.pointers {
            let pointed = Pointed {
                place: pointer.place,
                look: pointer.look,
                until,
            };
            self.pointers.insert(pointer.person, pointed);
        }
    }

    /// Zero is for everyone's.
    pub fn clear(&mut self, whose: u64) {
        self.lines.retain(|line| whose != 0 && line.person != whose);
    }

    /// Removes someone's last one.
    pub fn undo(&mut self, whose: u64) {
        if let Some(last) = self.lines.iter().rposition(|line| line.person == whose) {
            self.lines.remove(last);
        }
    }

    pub fn erase(&mut self, mark: Mark) {
        self.lines.retain(|line| line.mark() != mark);
    }

    /// Adds a new one, or a part of the last one.
    pub fn draw(&mut self, new: Line) {
        if new.starts {
            self.lines.push(new);
            return;
        }
        // Someone may have erased it while the rest was on its way.
        let mut lines = self.lines.iter_mut();
        if let Some(line) = lines.rfind(|line| line.mark() == new.mark()) {
            line.points.extend(new.points);
        }
    }

    /// Returns whether it is another one. Without a radius there is none.
    pub fn set_light(&mut self, light: Light) -> bool {
        let new = Some(light).filter(|light| light.radius > 0);
        std::mem::replace(&mut self.light, new) != new
    }

    pub fn has_lines(&self, person: u64) -> bool {
        self.lines.iter().any(|line| line.person == person)
    }

    /// The owner can clear everything, and everyone else only their own.
    pub fn can_clear(&self, is_owner: bool, you: u64) -> bool {
        is_owner && !self.lines.is_empty() || self.has_lines(you)
    }

    /// The uppermost drawing there, of this person or of anyone.
    pub fn find(&self, context: &egui::Context, place: Point, whose: Option<u64>) -> Option<Mark> {
        let is_there = |line: &&Line| {
            if whose.is_some_and(|whose| line.person != whose) {
                return false;
            }
            if line.tool != Tool::Text {
                let points: Vec<_> = line.points.iter().map(middle).collect();
                return hits(&outline(line.tool, &points), middle(&place));
            }
            let (width, height) = measure(context, &line.text, line.size.into());
            line.points.first().is_some_and(|at| {
                let (x, y) = ((place.x - at.x) as f32, (place.y - at.y) as f32);
                (0.0..=width).contains(&x) && (0.0..=height).contains(&y)
            })
        };
        self.lines.iter().rev().find(is_there).map(Line::mark)
    }

    /// Below everything that is drawn.
    pub fn bottom(&self) -> i32 {
        let ends = self.lines.iter().flat_map(|line| {
            let height = line_height(line.size.into()) * line.text.split('\n').count() as f32;
            line.points.iter().map(move |point| point.y + height as i32)
        });
        ends.max().unwrap_or(0)
    }

    /// Whether there are texts or names.
    pub fn has_letters(&self) -> bool {
        !self.pointers.is_empty() || self.lines.iter().any(|line| line.tool == Tool::Text)
    }

    pub fn paint_texts(&self, painter: &egui::Painter, view: View) {
        for line in self.lines.iter().filter(|line| line.tool == Tool::Text) {
            let Some(&at) = line.points.first() else {
                continue;
            };
            let place = view.position(at);
            let size = f32::from(line.size) * view.fit() / view.scale;
            let color = opaque(color_of(line.person));
            let job = lay_out(&line.text, size, color);
            let galley = painter.layout_job(job);
            if !view.is_board {
                // It shows on any color.
                for part in 0..12 {
                    let way = Vec2::angled(part as f32 / 12.0 * std::f32::consts::TAU);
                    let place = place + way * size * 0.09;
                    painter.galley_with_override_text_color(place, galley.clone(), Color32::WHITE);
                }
            }
            painter.galley(place, galley, color);
        }
    }

    pub fn paint_pointers(&self, painter: &egui::Painter, view: View, people: &People) {
        for (person, pointed) in self.pointers.iter().take(MOST_POINTERS) {
            let name = people.name_of(*person).unwrap_or_default();
            let place = view.position(pointed.place);
            paint_pointer(painter, place, name, *person, pointed.look);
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
        self.pointers.retain(|_, pointed| pointed.until > now);
        self.pointers.len() < before
    }

    /// When to do that next.
    pub fn next_fade(&self) -> Option<Instant> {
        self.pointers.values().map(|pointed| pointed.until).min()
    }

    /// Everything without letters.
    pub fn strokes(&self, view: View) -> Vec<Stroke> {
        let solid = |half: f32, color| Style {
            half,
            color,
            opacity: 1.0,
        };
        let [line_half, marker_half] = if view.is_board {
            [BOARD_LINE, BOARD_MARKER].map(|half| half * view.fit())
        } else {
            [LINE, MARKER].map(|half| half * view.scale)
        };
        let mut strokes = Vec::new();
        for line in &self.lines {
            if strokes.len() > MOST_STROKES {
                break;
            }
            let color = color_of(line.person);
            let marker = Style {
                opacity: THROUGH,
                ..solid(marker_half, color)
            };
            let edge = solid(line_half + EDGE * view.scale, WHITE);
            let styles = match line.tool {
                Tool::Marker => &[marker][..],
                _ if view.is_board => &[solid(line_half, color)],
                _ => &[edge, solid(line_half, color)],
            };
            let points: Vec<_> = line.points.iter().map(middle).collect();
            let mut lines = outline(line.tool, &points);
            for point in lines.iter_mut().flatten() {
                *point = view.place(*point);
            }
            for style in styles {
                strokes.extend(lines.iter().flat_map(|line| style.strokes(line)));
            }
        }
        // The lines get darker too, but not the letters.
        if let Some(light) = &self.light {
            let at = view.place(middle(&light.place));
            let dark = Style {
                half: f32::from(light.radius) * view.fit(),
                color: 0,
                opacity: DARK,
            };
            let mut stroke = dark.stroke(at, at, NOWHERE);
            stroke[11] = 1.0;
            strokes.push(stroke);
        }
        strokes
    }
}

/// The white page, and what is around it.
pub fn page(view: View, around: u32) -> Stroke {
    let Area {
        x,
        y,
        width,
        height,
    } = view.area;
    let style = Style {
        half: DOTS * view.fit(),
        color: around,
        opacity: 1.0,
    };
    let mut stroke = style.stroke([x, y], [x + width, y + height], [view.scale, 0.0]);
    stroke[11] = 2.0;
    stroke
}

/// Where someone points, as they want others to see it.
pub fn paint_pointer(painter: &egui::Painter, at: Pos2, name: &str, person: u64, look: Look) {
    let color = opaque(color_of(person));
    let mut job = LayoutJob::simple_singleline(name.to_owned(), bold(12.0), Color32::WHITE);
    job.wrap = TextWrapping::truncate_at_width(NAME);
    let galley = painter.layout_job(job);
    let mut round = CornerRadius::same(11);
    let away = match look {
        Look::Name => {
            // The corner without a radius points.
            round.nw = 0;
            Vec2::ZERO
        }
        Look::Arrow => {
            let white = Edge::new(5.0, Color32::WHITE);
            let shape = [(0.0, 0.0), (17.0, 6.4), (9.2, 9.2), (6.4, 17.0)];
            let shape: Vec<_> = shape.map(|(x, y)| at + vec2(x, y)).to_vec();
            painter.add(egui::Shape::closed_line(shape.clone(), white));
            // Only a shape without a dent can be filled at once. The halves overlap a little, or
            // there would be a seam.
            let tip = shape[2] + vec2(-0.5, -0.5);
            for half in [
                [shape[0], shape[1], shape[2]],
                [shape[0], shape[2], shape[3]],
            ] {
                let edge = Edge::new(1.0, color);
                painter.add(egui::Shape::convex_polygon(half.to_vec(), color, edge));
            }
            painter.line_segment([at + vec2(1.5, 1.5), tip], Edge::new(2.0, color));
            painter.add(egui::Shape::closed_line(shape, Edge::new(2.0, color)));
            vec2(15.0, 17.0)
        }
        // As a laser would.
        Look::Dot => {
            for (radius, alpha) in [(16.0, 0.10), (13.0, 0.14), (10.0, 0.22)] {
                painter.circle_filled(at, radius, color.gamma_multiply(alpha));
            }
            painter.circle_filled(at, 8.0, Color32::from_white_alpha(204));
            painter.circle_filled(at, 7.0, color);
            painter.circle_filled(at, 2.5, Color32::WHITE);
            vec2(10.0, 10.0)
        }
    };
    if name.is_empty() {
        return;
    }
    let tag = Rect::from_min_size(at + away, vec2(galley.size().x + 18.0, TAG));
    painter.rect_filled(tag.expand(1.0), round, Color32::from_white_alpha(230));
    painter.rect_filled(tag, round, color);
    let place = tag.center() - galley.size() / 2.0;
    painter.galley(place, galley, Color32::WHITE);
}

/// Draws strokes on the GPU.
pub struct Brush {
    pipeline: wgpu::RenderPipeline,
}

impl Brush {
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
            number: 1,
            text: String::new(),
            size: 0,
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
        let view = View {
            area,
            size: (100, 50),
            scale: 2.0,
            is_board: false,
        };
        let strokes = overlay.strokes(view);
        // First in white and then in color, from the first point to the last.
        let half = strokes.len() / 2;
        let [first, last] = [strokes[half], strokes[strokes.len() - 1]];
        assert_eq!((first[..2].to_vec(), first[10]), (vec![11.0, 21.0], 3.0));
        assert_eq!(last[2..4], [209.0, 119.0]);
        assert_eq!(strokes[0][10], 5.5);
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

        // The rest of a line that someone has erased starts no new one.
        overlay.draw(line(true, &[(1, 1)]));
        overlay.erase(line(true, &[]).mark());
        overlay.draw(line(false, &[(2, 2)]));
        assert!(!overlay.has_lines(1));

        // A server that wants to do harm can send any number of these.
        let oval = Line {
            tool: Tool::Oval,
            ..line(true, &[(1, 1)])
        };
        overlay.add(Shown {
            lines: vec![oval; 50_000],
            ..Shown::default()
        });
        assert!(overlay.strokes(view).len() < 2 * MOST_STROKES);
    }
}
