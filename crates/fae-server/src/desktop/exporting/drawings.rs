//! What people showed each other over the desktop, drawn into the picture. The app and the page show
//! the same.

use super::scene::Planes;
use crate::desktop::letters::{Letters, Side};
use fae_protocol::shapes::{Place, color_of, outline};
use fae_protocol::{Light, Line, Look, Mark, Person, Point, Pointer, Shown, Tool};
use std::collections::{BTreeMap, HashMap};
use std::f32::consts::TAU;
use tiny_skia::{
    Color, FillRule, LineCap, LineJoin, Paint, Path, PathBuilder, Pixmap, PremultipliedColorU8,
    Rect, Stroke, Transform,
};

/// How long a pointer stays after it has moved, in milliseconds.
const POINTING: u32 = 5000;

/// In pixels of a desktop that is this high at most. In others, everything is larger.
const HEIGHT: f32 = 1200.0;
const LINE: f32 = 3.0;
const EDGE: f32 = 5.5;
const MARKER: f32 = 18.0;
const THROUGH: f32 = 0.35;

/// How dark it is around a light, in parts of 256.
const DARK: i32 = 174;

/// Of a name, and how far apart the lines of a text are compared to its size.
const NAME: f32 = 12.0;
const SPACING: f32 = 1.3;

struct Drawn {
    line: Line,
    /// None if it has to be made again.
    layer: Option<Layer>,
}

#[derive(Default)]
pub struct Drawings {
    lines: Vec<Drawn>,
    /// And when each one goes away.
    pointers: BTreeMap<u64, (Pointer, u32)>,
    light: Option<Light>,
    /// Empty while there is only one, whose pointer needs none.
    names: HashMap<u64, Letters>,
}

impl Drawings {
    pub fn add(&mut self, shown: Shown, now: u32) {
        for whose in shown.cleared {
            (self.lines).retain(|drawn| whose != 0 && drawn.line.person != whose);
        }
        for whose in shown.undone {
            if let Some(last) = (self.lines.iter()).rposition(|drawn| drawn.line.person == whose) {
                self.lines.remove(last);
            }
        }
        for mark in shown.erased {
            self.lines.retain(|drawn| drawn.line.mark() != mark);
        }
        if let Some(light) = shown.light {
            self.light = Some(light).filter(|light| light.radius > 0);
        }
        for line in shown.lines {
            self.add_line(line);
        }
        for pointer in shown.pointers {
            (self.pointers).insert(pointer.person, (pointer, now + POINTING));
        }
    }

    fn add_line(&mut self, line: Line) {
        let mark: Mark = line.mark();
        let old = (self.lines.iter_mut()).rfind(|drawn| drawn.line.mark() == mark);
        match old {
            // Each piece of a recording says again what is there.
            Some(drawn) if line.starts => *drawn = Drawn { line, layer: None },
            Some(drawn) => {
                drawn.line.points.extend(line.points);
                drawn.layer = None;
            }
            None if line.starts => self.lines.push(Drawn { line, layer: None }),
            None => {}
        }
    }

    pub fn set_people(&mut self, people: &[Person]) {
        self.names.clear();
        (self.pointers).retain(|number, _| people.iter().any(|person| person.number == *number));
        if people.len() > 1 {
            let names = people.iter().map(|person| {
                let name = Letters::write(&person.name, NAME, 1.25, Side::Start);
                (person.number, name)
            });
            self.names = names.collect();
        }
    }

    /// When the next pointer goes away.
    pub fn next_fade(&self) -> Option<u32> {
        self.pointers.values().map(|(_, until)| *until).min()
    }

    pub fn fade(&mut self, now: u32) {
        self.pointers.retain(|_, (_, until)| *until > now);
    }

    pub fn draw(&mut self, planes: &mut Planes, size: [usize; 2]) {
        let scale = (size[1] as f32 / HEIGHT).max(1.0);
        let (texts, lines): (Vec<_>, Vec<_>) =
            (self.lines.iter_mut()).partition(|drawn| drawn.line.tool == Tool::Text);
        for drawn in lines {
            let layer = (drawn.layer).get_or_insert_with(|| draw_line(&drawn.line, scale, size));
            layer.put(planes, size);
        }
        // The lines get darker too, but not the letters.
        if let Some(light) = &self.light {
            darken(light, planes, size);
        }
        for drawn in texts {
            let layer = (drawn.layer).get_or_insert_with(|| draw_text(&drawn.line, size));
            layer.put(planes, size);
        }
        for (pointer, _) in self.pointers.values() {
            draw_pointer(pointer, self.names.get(&pointer.person), scale, size).put(planes, size);
        }
    }
}

fn middle(point: &Point) -> Place {
    [point.x as f32 + 0.5, point.y as f32 + 0.5]
}

fn paint(color: u32, opacity: f32) -> Paint<'static> {
    let [_, red, green, blue] = color.to_be_bytes();
    let mut color = Color::from_rgba8(red, green, blue, 255);
    color.apply_opacity(opacity);
    let mut paint = Paint::default();
    paint.set_color(color);
    paint
}

const WHITE: u32 = 0xff_ffff;

/// A part of the picture. Both sides and the place are even, because four pixels share a color.
struct Layer {
    left: usize,
    top: usize,
    /// None if nothing of it is in the picture.
    pixels: Option<Pixmap>,
}

impl Layer {
    /// Around these places, with this much on each side.
    fn new(places: impl Iterator<Item = Place>, around: f32, size: [usize; 2]) -> Self {
        let mut sides = [[f32::MAX, f32::MIN]; 2];
        for place in places {
            for (side, place) in sides.iter_mut().zip(place) {
                *side = [side[0].min(place - around), side[1].max(place + around)];
            }
        }
        let [across, down] = [0, 1].map(|side| {
            let [from, to] = sides[side].map(|place| place.clamp(0.0, size[side] as f32));
            (
                from as usize / 2 * 2,
                (to.ceil() as usize).next_multiple_of(2).min(size[side]),
            )
        });
        let [width, height] = [across, down].map(|(from, to)| to.saturating_sub(from) as u32);
        Self {
            left: across.0,
            top: down.0,
            pixels: Pixmap::new(width, height),
        }
    }

    fn place(&self) -> Transform {
        Transform::from_translate(-(self.left as f32), -(self.top as f32))
    }

    fn line(&mut self, path: &Path, color: u32, width: f32) {
        let (place, stroke) = (
            self.place(),
            Stroke {
                width,
                line_cap: LineCap::Round,
                line_join: LineJoin::Round,
                ..Stroke::default()
            },
        );
        if let Some(pixels) = &mut self.pixels {
            pixels.stroke_path(path, &paint(color, 1.0), &stroke, place, None);
        }
    }

    fn fill(&mut self, path: &Path, color: u32, opacity: f32) {
        let place = self.place();
        if let Some(pixels) = &mut self.pixels {
            pixels.fill_path(path, &paint(color, opacity), FillRule::Winding, place, None);
        }
    }

    fn circle(&mut self, [x, y]: Place, radius: f32, color: u32, opacity: f32) {
        if let Some(path) = PathBuilder::from_circle(x, y, radius) {
            self.fill(&path, color, opacity);
        }
    }

    /// Covers what is there with letters.
    fn write(&mut self, letters: &Letters, [x, y]: Place, color: u32) {
        let (left, top) = (self.left, self.top);
        let Some(pixels) = &mut self.pixels else {
            return;
        };
        let [_, red, green, blue] = color.to_be_bytes();
        let (width, height) = (pixels.width() as usize, pixels.height() as usize);
        let [x, y] = [x - left as f32, y - top as f32].map(|place| place.round() as isize);
        let covers = letters.cover.chunks(letters.width.max(1)).enumerate();
        for (line, covers) in covers {
            let Some(line) = y.checked_add_unsigned(line).filter(|line| *line >= 0) else {
                continue;
            };
            if line as usize >= height {
                break;
            }
            let start = line as usize * width;
            let row = &mut pixels.pixels_mut()[start..start + width];
            for (column, &cover) in covers.iter().enumerate().filter(|(_, cover)| **cover > 0) {
                let column = usize::try_from(x + column as isize).ok();
                if let Some(pixel) = column.and_then(|column| row.get_mut(column)) {
                    *pixel = over(*pixel, [red, green, blue], cover);
                }
            }
        }
    }

    fn put(&self, planes: &mut Planes, size: [usize; 2]) {
        let Some(pixels) = &self.pixels else { return };
        let width = pixels.width() as usize;
        let [light, blue, red] = planes;
        for (index, line) in pixels.pixels().chunks(width).enumerate() {
            let to = &mut light[(self.top + index) * size[0] + self.left..][..width];
            for (to, pixel) in to
                .iter_mut()
                .zip(line)
                .filter(|(_, pixel)| pixel.alpha() > 0)
            {
                let rest = 255 - i32::from(pixel.alpha());
                let [value, ..] = yuv(sum([*pixel].into_iter()), 1);
                *to = ((i32::from(*to) * rest + value + 127) / 255) as u8;
            }
        }
        for (index, lines) in pixels.pixels().chunks_exact(width * 2).enumerate() {
            let (upper, lower) = lines.split_at(width);
            let start = (self.top / 2 + index) * (size[0] / 2) + self.left / 2;
            let to = blue[start..].iter_mut().zip(&mut red[start..]);
            let four = upper
                .as_chunks::<2>()
                .0
                .iter()
                .zip(lower.as_chunks::<2>().0);
            for ((blue, red), (upper, lower)) in to.zip(four) {
                let sum = sum(upper.iter().chain(lower).copied());
                if sum[3] == 0 {
                    continue;
                }
                let [_, new_blue, new_red] = yuv(sum, 4);
                let rest = 255 * 4 - sum[3];
                for (to, new) in [(blue, new_blue), (red, new_red)] {
                    *to = ((i32::from(*to) * rest + new + 510) / 1020).clamp(0, 255) as u8;
                }
            }
        }
    }
}

/// Red, green, blue and alpha of these pixels together.
fn sum(pixels: impl Iterator<Item = PremultipliedColorU8>) -> [i32; 4] {
    pixels.fold([0; 4], |mut sum, pixel| {
        let pixel = [pixel.red(), pixel.green(), pixel.blue(), pixel.alpha()];
        for (sum, value) in sum.iter_mut().zip(pixel) {
            *sum += i32::from(value);
        }
        sum
    })
}

/// In BT.709 with limited range, and 255 times as large for each pixel. Transparent parts add nothing.
fn yuv([red, green, blue, alpha]: [i32; 4], pixels: i32) -> [i32; 3] {
    // In parts of 65536.
    let mix = |by: [i32; 3]| {
        let sum = i64::from(red) * i64::from(by[0])
            + i64::from(green) * i64::from(by[1])
            + i64::from(blue) * i64::from(by[2]);
        ((sum * 255) >> 16) as i32
    };
    debug_assert!(alpha <= 255 * pixels);
    [
        mix([11966, 40254, 4064]) + 16 * alpha,
        mix([-6596, -22189, 28784]) + 128 * alpha,
        mix([28784, -26145, -2639]) + 128 * alpha,
    ]
}

/// A color that covers this much of a pixel.
fn over(under: PremultipliedColorU8, color: [u8; 3], cover: u8) -> PremultipliedColorU8 {
    let (cover, rest) = (u32::from(cover), 255 - u32::from(cover));
    let mix =
        |new: u8, old: u8| ((u32::from(new) * cover + u32::from(old) * rest + 127) / 255) as u8;
    let alpha = mix(255, under.alpha());
    let mixed = PremultipliedColorU8::from_rgba(
        mix(color[0], under.red()).min(alpha),
        mix(color[1], under.green()).min(alpha),
        mix(color[2], under.blue()).min(alpha),
        alpha,
    );
    mixed.unwrap_or(under)
}

fn draw_line(line: &Line, scale: f32, size: [usize; 2]) -> Layer {
    let points: Vec<_> = line.points.iter().map(middle).collect();
    let lines = outline(line.tool, &points);
    let width = if line.tool == Tool::Marker {
        MARKER
    } else {
        EDGE
    };
    let mut layer = Layer::new(
        lines.iter().flatten().copied(),
        width * scale / 2.0 + 1.0,
        size,
    );
    let mut path = PathBuilder::new();
    for line in &lines {
        for (index, [x, y]) in line.iter().enumerate() {
            if index == 0 {
                path.move_to(*x, *y);
            }
            // A single point is a line too.
            path.line_to(*x, *y);
        }
    }
    let Some(path) = path.finish() else {
        return layer;
    };
    let color = color_of(line.person);
    if line.tool == Tool::Marker {
        layer.line(&path, color, MARKER * scale);
        if let Some(pixels) = &mut layer.pixels {
            // What is below shows through, also where the line crosses itself.
            for value in pixels.data_mut() {
                *value = (f32::from(*value) * THROUGH) as u8;
            }
        }
    } else {
        layer.line(&path, WHITE, EDGE * scale);
        layer.line(&path, color, LINE * scale);
    }
    layer
}

fn draw_text(line: &Line, size: [usize; 2]) -> Layer {
    let height = f32::from(line.size);
    let letters = Letters::write(&line.text, height, SPACING, Side::Start);
    let at = line.points.first().map_or([0.0; 2], middle);
    let end = [at[0] + letters.width as f32, at[1] + letters.height as f32];
    let edge = height * 0.09;
    let mut layer = Layer::new([at, end].into_iter(), edge + 1.0, size);
    // It shows on any color.
    for part in 0..12 {
        let (sin, cos) = (part as f32 / 12.0 * TAU).sin_cos();
        layer.write(&letters, [at[0] + cos * edge, at[1] + sin * edge], WHITE);
    }
    layer.write(&letters, at, color_of(line.person));
    layer
}

fn draw_pointer(pointer: &Pointer, name: Option<&Letters>, scale: f32, size: [usize; 2]) -> Layer {
    let color = color_of(pointer.person);
    let at = middle(&pointer.place);
    let by = |x: f32, y: f32| [at[0] + x * scale, at[1] + y * scale];
    let name = name.filter(|name| name.width > 0);
    // Without a name, there is always an arrow.
    let look = if name.is_some() {
        pointer.look
    } else {
        Look::Arrow
    };
    let away = match look {
        Look::Name => 0.0,
        Look::Arrow => 16.0,
        Look::Dot => 10.0,
    };
    let tag = name.map(|name| [name.width as f32 + 18.0, 21.0].map(|side| side.max(21.0)));
    let end = tag.map_or(0.0, |tag| away * scale + tag[0]);
    let mut layer = Layer::new([at, [at[0] + end, at[1]]].into_iter(), 40.0 * scale, size);
    match look {
        Look::Name => {}
        Look::Arrow => {
            let mut path = PathBuilder::new();
            let [x, y] = by(0.0, 0.0);
            path.move_to(x, y);
            for (x, y) in [(17.0, 6.4), (9.2, 9.2), (6.4, 17.0)] {
                let [x, y] = by(x, y);
                path.line_to(x, y);
            }
            path.close();
            if let Some(path) = path.finish() {
                layer.line(&path, WHITE, 5.0 * scale);
                layer.line(&path, color, 2.0 * scale);
                layer.fill(&path, color, 1.0);
            }
        }
        // As a laser would.
        Look::Dot => {
            for (radius, color, opacity) in [
                (16.0, color, 0.10),
                (13.0, color, 0.14),
                (10.0, color, 0.22),
                (8.0, WHITE, 0.8),
                (7.0, color, 1.0),
                (2.5, WHITE, 1.0),
            ] {
                layer.circle(at, radius * scale, color, opacity);
            }
        }
    }
    if let (Some(name), Some([width, height])) = (name, tag) {
        let [left, top] = by(away, away);
        for (around, color) in [(1.0, WHITE), (0.0, color)] {
            let area = Rect::from_ltrb(
                left - around,
                top - around,
                left + width + around,
                top + height + around,
            );
            if let Some(path) = area.and_then(|area| rounded(area, 10.5 + around)) {
                layer.fill(&path, color, 1.0);
            }
        }
        let place = [
            left + (width - name.width as f32) / 2.0,
            top + (height - name.height as f32) / 2.0,
        ];
        layer.write(name, place, WHITE);
    }
    layer
}

/// The upper left corner points to the place, so it isn't round.
fn rounded(area: Rect, radius: f32) -> Option<Path> {
    // How far a curve goes to look like a part of a circle.
    let bend = radius * 0.4477;
    let (left, top, right, bottom) = (area.left(), area.top(), area.right(), area.bottom());
    let mut path = PathBuilder::new();
    path.move_to(left, top);
    path.line_to(right - radius, top);
    path.cubic_to(right - bend, top, right, top + bend, right, top + radius);
    path.line_to(right, bottom - radius);
    path.cubic_to(
        right,
        bottom - bend,
        right - bend,
        bottom,
        right - radius,
        bottom,
    );
    path.line_to(left + radius, bottom);
    path.cubic_to(
        left + bend,
        bottom,
        left,
        bottom - bend,
        left,
        bottom - radius,
    );
    path.close();
    path.finish()
}

fn darken(light: &Light, planes: &mut Planes, size: [usize; 2]) {
    let [x, y] = middle(&light.place);
    let radius = f32::from(light.radius);
    for (index, plane) in planes.iter_mut().enumerate() {
        let (part, black) = if index == 0 { (1, 16) } else { (2, 128) };
        for (line, values) in plane.chunks_mut(size[0] / part).enumerate() {
            let down = (line * part) as f32 + part as f32 / 2.0 - y;
            for (column, value) in values.iter_mut().enumerate() {
                let across = (column * part) as f32 + part as f32 / 2.0 - x;
                let outside = (across.hypot(down) - radius + 0.5).clamp(0.0, 1.0);
                let dark = (outside * DARK as f32) as i32;
                *value = (black + (i32::from(*value) - black) * (256 - dark) / 256) as u8;
            }
        }
    }
}
