//! What the cameras of the people in a call see. They are in a corner of the window.

use crate::people::People;
use crate::settings::Corner;
use crate::ui::{Colors, bold, color_of, opaque};
use egui::{
    Align2, Area, Color32, ColorImage, Id, Order, Pos2, Rect, Sense, Stroke, StrokeKind,
    TextureHandle, TextureOptions, Vec2, pos2, vec2,
};
use fae_protocol::{Caller, Received, ToClient};
use rusty_h264::{Decoder, YuvFrame};
use std::collections::HashMap;
use std::sync::mpsc::{Sender, channel};
use std::time::{Duration, Instant};

/// How large one is, and how much is between them and around them.
const TILE: Vec2 = vec2(192.0, 108.0);
const GAP: f32 = 8.0;
const EDGE: f32 = 12.0;

/// Without news for this long, the last picture says nothing any more.
const OLD: Duration = Duration::from_secs(3);

/// Ours are much smaller. Graphics cards can't show just any size, and anyone could send it.
const LARGEST: usize = 1920;

struct Face {
    picture: TextureHandle,
    at: Instant,
}

/// This person's own has no number.
#[derive(Default)]
pub struct Faces {
    faces: HashMap<Option<u64>, Face>,
    /// How far someone has dragged them.
    moved: Vec2,
}

impl Faces {
    pub fn see(&mut self, context: &egui::Context, person: Option<u64>, picture: ColorImage) {
        let at = Instant::now();
        let options = TextureOptions::LINEAR;
        match self.faces.get_mut(&person) {
            Some(face) => {
                face.picture.set(picture, options);
                face.at = at;
            }
            None => {
                let picture = context.load_texture("camera", picture, options);
                self.faces.insert(person, Face { picture, at });
            }
        }
    }

    pub fn keep(&mut self, is_there: impl Fn(u64) -> bool) {
        self.faces.retain(|person, _| person.is_none_or(&is_there));
    }

    pub fn forget_own(&mut self) {
        self.faces.remove(&None);
    }

    /// `top` is how much of the window the panel needs.
    pub fn draw(
        &mut self,
        context: &egui::Context,
        callers: &[Caller],
        people: &People,
        top: f32,
        corner: &mut Corner,
    ) {
        let you = people.you().map(|you| you.number);
        let mut shown: Vec<&Caller> = callers.iter().filter(|one| one.has_camera).collect();
        // This person is the last.
        shown.sort_by_key(|caller| Some(caller.person) == you);
        if shown.is_empty() {
            return;
        }
        let window = context.content_rect();
        let rows = ((window.height() - top - EDGE + GAP) / (TILE.y + GAP)).max(1.0) as usize;
        let rows = rows.min(shown.len());
        let columns = shown.len().div_ceil(rows);
        let size = vec2(columns as f32, rows as f32) * (TILE + Vec2::splat(GAP)) - Vec2::splat(GAP);
        let place = pos2(
            if corner.is_left {
                window.left() + EDGE
            } else {
                window.right() - EDGE - size.x
            },
            if corner.is_bottom {
                window.bottom() - EDGE - size.y
            } else {
                window.top() + top
            },
        );
        let area = Area::new(Id::unique("cameras"))
            .order(Order::Middle)
            .fixed_pos(place + self.moved)
            .constrain(false);
        area.show(context, |ui| {
            let (all, response) = ui.allocate_exact_size(size, Sense::drag());
            for (index, caller) in shown.iter().enumerate() {
                // The first ones are at the edge of the window.
                let column = index / rows;
                let column = if corner.is_left {
                    column
                } else {
                    columns - 1 - column
                };
                let step = vec2(column as f32, (index % rows) as f32);
                let place = all.min + step * (TILE + Vec2::splat(GAP));
                self.draw_one(ui, caller, people, Some(caller.person) == you, place);
            }
            self.moved += response.drag_delta();
            if response.drag_stopped() {
                let middle = response.rect.center();
                corner.is_left = middle.x < window.center().x;
                corner.is_bottom = middle.y > window.center().y;
                self.moved = Vec2::ZERO;
            }
            if response.dragged() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
            } else if response.hovered() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
            }
        });
    }

    fn draw_one(&self, ui: &egui::Ui, caller: &Caller, people: &People, is_you: bool, at: Pos2) {
        let painter = ui.painter();
        let area = Rect::from_min_size(at, TILE);
        let face = self.faces.get(&(!is_you).then_some(caller.person));
        let shape = match face.filter(|face| face.at.elapsed() < OLD) {
            Some(face) => {
                let mut part = middle(face.picture.resolution_vec2());
                if is_you {
                    // Like in a mirror.
                    std::mem::swap(&mut part.min.x, &mut part.max.x);
                }
                egui::epaint::RectShape::filled(area, 12.0, Color32::WHITE)
                    .with_texture(face.picture.id(), part)
            }
            None => {
                let color = opaque(color_of(caller.person)).lerp_to_gamma(Color32::BLACK, 0.45);
                egui::epaint::RectShape::filled(area, 12.0, color)
            }
        };
        painter.add(shape);
        let edge = if caller.is_talking {
            Stroke::new(2.0, Colors::of(ui.ctx()).on)
        } else {
            Stroke::new(0.5, Color32::from_black_alpha(72))
        };
        painter.rect_stroke(area, 12.0, edge, StrokeKind::Outside);
        let name = if is_you {
            "You"
        } else {
            people.name_of(caller.person).unwrap_or_default()
        };
        let mut job =
            egui::text::LayoutJob::simple_singleline(name.into(), bold(13.0), Color32::WHITE);
        job.wrap = egui::text::TextWrapping::truncate_at_width(TILE.x - 26.0);
        let name = painter.layout_job(job);
        let corner = area.left_bottom() + vec2(6.0, -6.0);
        let mark = Align2::LEFT_BOTTOM.anchor_size(corner, vec2(name.size().x + 14.0, 20.0));
        painter.rect_filled(mark, 10.0, Color32::from_black_alpha(153));
        painter.galley(mark.center() - name.size() / 2.0, name, Color32::WHITE);
    }
}

/// The largest part from the middle that has the shape of a tile.
fn middle(size: Vec2) -> Rect {
    let scale = (size.x / TILE.x).min(size.y / TILE.y);
    Rect::from_center_size(pos2(0.5, 0.5), TILE * scale / size)
}

/// Decodes what comes from other cameras, apart from the desktop, which is more important. It ends
/// when nothing more can come.
pub fn watch(tell: impl Fn(u64, ColorImage) + Send + 'static) -> std::io::Result<Sender<Received>> {
    let (to, messages) = channel::<Received>();
    std::thread::Builder::new()
        .name("cameras".into())
        .spawn(move || {
            let mut cameras: HashMap<u64, Camera> = HashMap::new();
            while let Ok(message) = messages.recv() {
                let Ok(Some(ToClient::Face { person, filmed })) = message.to_client() else {
                    continue;
                };
                cameras.retain(|_, camera| camera.at.elapsed() < OLD);
                if filmed.is_whole && !cameras.contains_key(&person) {
                    cameras.insert(person, Camera::new());
                }
                let Some(camera) = cameras.get_mut(&person) else {
                    continue;
                };
                // Whatever builds on a picture that isn't there would only be damaged.
                if !filmed.is_whole && filmed.number != camera.last + 1 {
                    continue;
                }
                camera.last = filmed.number;
                camera.at = Instant::now();
                match camera.decoder.decode(filmed.data) {
                    Ok(Some(picture)) if picture.width.max(picture.height) <= LARGEST => {
                        tell(person, color(&picture));
                    }
                    Ok(Some(_)) => {}
                    Ok(None) => {}
                    Err(_) => {
                        cameras.remove(&person);
                    }
                }
            }
        })?;
    Ok(to)
}

struct Camera {
    decoder: Decoder,
    last: u64,
    at: Instant,
}

impl Camera {
    fn new() -> Self {
        Self {
            decoder: Decoder::new(),
            last: 0,
            at: Instant::now(),
        }
    }
}

/// Cameras have the color of BT.601, with limited range.
pub fn color(picture: &YuvFrame) -> ColorImage {
    let (width, height) = (picture.width, picture.height);
    let mut pixels = Vec::with_capacity(width * height);
    for (row, y) in picture.y.chunks_exact(width).take(height).enumerate() {
        let from = row / 2 * (width / 2);
        let colors = from..from + width / 2;
        let colors = picture.u[colors.clone()].iter().zip(&picture.v[colors]);
        for (y, (u, v)) in y.chunks_exact(2).zip(colors) {
            let (u, v) = (i32::from(*u) - 128, i32::from(*v) - 128);
            let (red, green, blue) = (409 * v, -100 * u - 208 * v, 516 * u);
            for y in y {
                let y = 298 * (i32::from(*y) - 16) + 128;
                let part = |more: i32| ((y + more) >> 8).clamp(0, 255) as u8;
                pixels.push(Color32::from_rgb(part(red), part(green), part(blue)));
            }
        }
    }
    ColorImage::new([width, height], pixels)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn white_and_red_look_like_that() {
        let picture = |y: u8, u: u8, v: u8| YuvFrame {
            width: 4,
            height: 2,
            y: vec![y; 8],
            u: vec![u; 2],
            v: vec![v; 2],
        };
        assert_eq!(color(&picture(235, 128, 128)).pixels()[7], Color32::WHITE);
        let red = color(&picture(81, 90, 240)).pixels()[0];
        assert!(red.r() > 250 && red.g() < 4 && red.b() < 4, "{red:?}");
    }

    #[test]
    fn a_face_fills_its_tile() {
        let part = middle(vec2(640.0, 480.0));
        assert_eq!((part.min.x, part.max.x), (0.0, 1.0));
        assert!((part.height() - 0.75).abs() < 0.001);
    }
}
