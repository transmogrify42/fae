//! The time of a recording: which app was in front when, how much people did, where something was
//! found, and where the person is. The browser has the same in `timeline.ts`.

use crate::images;
use crate::player::Watched;
use crate::ui::{Colors, bold, button, card, ring};
use egui::{
    Align2, Area, Color32, ColorImage, Context, Id, Image, Order, Pos2, Rect, Response, RichText,
    Role, Sense, Stroke, StrokeKind, TextureHandle, TextureOptions, Ui, WidgetInfo, pos2, vec2,
};
use fae_protocol::{Busy, Stretch};
use std::borrow::Cow;
use std::collections::HashMap;

pub const HEIGHT: f32 = 48.0;

/// How narrow a bar can be.
const NARROW: f32 = 4.0;
/// How large the picture of an app is, and what it needs.
const BADGE: f32 = 18.0;
const ICON: f32 = 22.0;

/// How far apart the bars are that show how much people did, and how high the lowest one is.
const STEP: f32 = 2.0;
const LOWEST: f32 = 0.15;

/// How strong the color is where nobody did anything.
const PALE: f32 = 0.35;

/// So near to where the recording is, people get hold of that.
const NEAR: f32 = 9.0;

/// Someone who moves the mouse less than this has clicked.
const STILL: f32 = 5.0;

/// Nobody needs less than this over the whole width, in milliseconds.
const LEAST: f64 = 10_000.0;

/// How wide the small picture is.
const PICTURE: f32 = 232.0;

/// The apps in the order that they came, in the light and in the dark. Others are gray.
const COLORS: [[u32; 8]; 2] = [
    [
        0x257de0, 0xf47230, 0x00b894, 0xf2a600, 0xee7fac, 0x008a17, 0x6a4ce2, 0xec4647,
    ],
    [
        0x338ced, 0xe76624, 0x00a888, 0xd28e05, 0xe24d8b, 0x0aac23, 0x9887ef, 0xeb6263,
    ],
];
const GRAY: u32 = 0x7d7d7d;

/// From one time to another, in milliseconds.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Part {
    pub from: f64,
    pub to: f64,
}

impl Part {
    fn length(self) -> f64 {
        (self.to - self.from).max(1.0)
    }

    /// Moves this so that it is in the whole.
    fn inside(self, whole: Self) -> Self {
        let by = (whole.from - self.from).max((whole.to - self.to).min(0.0));
        Self {
            from: (self.from + by).max(whole.from),
            to: (self.to + by).min(whole.to),
        }
    }

    /// What shows after zooming around a time. More than 1 shows more.
    fn zoom(self, by: f64, around: f64, whole: Self) -> Self {
        let length = (self.length() * by).max(LEAST).min(whole.length());
        let share = (around - self.from) / self.length();
        let from = around - share * length;
        let to = from + length;
        Self { from, to }.inside(whole)
    }
}

#[derive(Debug, PartialEq)]
struct Bar<'a> {
    from: f64,
    to: f64,
    app: &'a str,
    /// Whether someone wants to see it.
    is_meant: bool,
}

/// What can be seen of the stretches in this part. Very short ones become one with others, and
/// the app that has the most of that time gives it its name.
fn bars<'a>(
    stretches: &'a [Stretch],
    end: f64,
    part: Part,
    least: f64,
    only: &Only,
) -> Vec<Bar<'a>> {
    let mut all: Vec<(Bar, f64)> = Vec::new();
    for (index, stretch) in stretches.iter().enumerate() {
        let until = (stretches.get(index + 1)).map_or(end, |next| next.at.into());
        let (from, to) = (part.from.max(stretch.at.into()), until.min(part.to));
        if to <= from {
            continue;
        }
        let (app, is_meant) = (&*stretch.app, only.has(stretch));
        match all.last_mut().filter(|(last, _)| last.to >= from) {
            Some((last, most)) if (last.app, last.is_meant) == (app, is_meant) => {
                *most += to - from;
                last.to = to;
            }
            Some((last, most)) if last.to - last.from < least => {
                if to - from > *most {
                    (last.app, last.is_meant, *most) = (app, is_meant, to - from);
                }
                last.to = to;
            }
            _ => {
                let bar = Bar {
                    from,
                    to,
                    app,
                    is_meant,
                };
                all.push((bar, to - from));
            }
        }
    }
    let bars = all.into_iter().map(|(bar, _)| bar);
    bars.filter(|bar| !bar.app.is_empty()).collect()
}

/// How much people did in each of `count` equal parts, from 0 to 1.
fn busyness(busy: &[Busy], part: Part, count: usize) -> Vec<f32> {
    let length = part.length() / count as f64;
    let mut all = vec![0.0; count];
    for one in busy {
        let (since, until) = (f64::from(one.since), f64::from(one.until));
        // Negative numbers become zero.
        let [first, last] = [since, until].map(|at| ((at - part.from) / length) as usize);
        for (index, all) in (all.iter_mut().enumerate().take(last + 1)).skip(first) {
            let start = part.from + index as f64 * length;
            let shared = until.min(start + length) - since.max(start);
            *all += (shared.max(0.0) / length) as f32 * f32::from(one.percent) / 100.0;
        }
    }
    all
}

/// What someone wants to see: one app, or all that are for something. Empty means all of them.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Only {
    pub app: String,
    pub kind: String,
}

impl Only {
    fn has(&self, stretch: &Stretch) -> bool {
        (self.app.is_empty() || self.app == stretch.app)
            && (self.kind.is_empty() || self.kind == stretch.kind)
    }
}

/// What this person can do with a recording, apart from watching it.
#[derive(Clone, Copy)]
pub struct Can {
    /// There is an agent to ask.
    pub ask: bool,
    /// As a video.
    pub export: bool,
}

/// What someone wants.
pub enum Wish {
    Seek(u32),
    /// A small picture of this time.
    Peek(u32),
    Ask,
    /// The part that is chosen, as a video.
    Export,
}

/// The mouse button is down.
struct Grip {
    x: f32,
    at: f64,
    moves: Option<Moves>,
}

#[derive(Clone, Copy, PartialEq)]
enum Moves {
    Time,
    Part,
}

#[derive(Default)]
pub struct Timeline {
    stretches: Vec<Stretch<'static>>,
    /// Those that were in front. Each keeps its color, whatever else there is.
    apps: Vec<String>,
    icons: HashMap<String, TextureHandle>,
    busy: Vec<Busy>,
    /// Those that are in color.
    pub only: Only,
    /// When something was found.
    pub found: Vec<u32>,
    /// What shows if that isn't all.
    shown: Option<Part>,
    chosen: Option<Part>,
    grip: Option<Grip>,
    /// The time under the mouse, and its picture.
    wanted: Option<u32>,
    peeked: Option<(u32, TextureHandle)>,
}

impl Timeline {
    /// `start` is when those that come now start.
    pub fn set_apps(
        &mut self,
        context: &Context,
        start: u32,
        stretches: Vec<Stretch>,
        icons: Vec<(Cow<str>, Cow<[u8]>)>,
        busy: Vec<Busy>,
    ) {
        self.busy.retain(|busy| busy.until <= start);
        self.busy.extend(busy);
        self.stretches.retain(|stretch| stretch.at < start);
        (self.stretches).extend(stretches.into_iter().map(Stretch::into_owned));
        for stretch in &self.stretches {
            if !stretch.app.is_empty() && !self.apps.iter().any(|app| *app == stretch.app) {
                self.apps.push(stretch.app.clone().into_owned());
            }
        }
        for (app, file) in icons {
            if !self.icons.contains_key(&*app)
                && let Some(image) = images::show(&file, 40)
            {
                let icon = context.load_texture("app", image, TextureOptions::LINEAR);
                self.icons.insert(app.into_owned(), icon);
            }
        }
    }

    pub fn set_picture(&mut self, context: &Context, at: u32, picture: ColorImage) {
        let picture = context.load_texture("then", picture, TextureOptions::LINEAR);
        self.peeked = Some((at, picture));
    }

    /// In the order of their colors.
    pub fn apps(&self) -> &[String] {
        &self.apps
    }

    /// What these are for, if they say so.
    pub fn kinds(&self) -> Vec<&str> {
        let kinds = self.stretches.iter().map(|stretch| &*stretch.kind);
        let mut kinds: Vec<_> = kinds.filter(|kind| !kind.is_empty()).collect();
        kinds.sort_unstable();
        kinds.dedup();
        kinds
    }

    /// What someone has chosen, if anything.
    pub fn chosen(&self) -> Option<Part> {
        self.chosen
    }

    fn color(&self, context: &Context, app: &str) -> Color32 {
        let colors = COLORS[usize::from(context.theme() == egui::Theme::Dark)];
        let place = self.apps.iter().position(|other| other == app);
        let color = place.and_then(|place| colors.get(place)).unwrap_or(&GRAY);
        crate::ui::opaque(*color)
    }

    /// The app's picture, or the first letter of its name.
    pub fn badge(&self, ui: &Ui, app: &str, place: Rect) {
        if let Some(icon) = self.icons.get(app) {
            Image::new(icon).paint_at(ui, place);
            return;
        }
        let color = self.color(ui.ctx(), app);
        ui.painter().rect_filled(place, 5.0, color);
        let letter: String = app.chars().take(1).flat_map(char::to_uppercase).collect();
        let ink = if color.intensity() > 0.5 {
            Color32::BLACK
        } else {
            Color32::WHITE
        };
        let middle = Align2::CENTER_CENTER;
        (ui.painter()).text(place.center(), middle, letter, bold(12.0), ink);
    }

    fn draw_badge(&self, ui: &mut Ui, app: &str) {
        let (place, _) = ui.allocate_exact_size(vec2(BADGE, BADGE), Sense::hover());
        self.badge(ui, app, place);
    }

    pub fn draw(
        &mut self,
        ui: &mut Ui,
        now: Watched,
        time: &dyn Fn(u32) -> String,
        can: Can,
    ) -> Option<Wish> {
        let size = vec2(ui.available_width(), HEIGHT);
        let (area, response) = ui.allocate_exact_size(size, Sense::click_and_drag());
        let whole = Part {
            from: now.start.into(),
            to: now.end.max(now.start + 1).into(),
        };
        if let Some(shown) = self.shown {
            let at = f64::from(now.at);
            // The part goes along like a page that turns.
            let is_gone = at > shown.to || at < shown.from;
            let from = if is_gone && now.is_playing {
                at
            } else {
                shown.from
            };
            let to = from + shown.length();
            self.shown = Some(Part { from, to }.inside(whole));
        }
        self.zoom(ui, area, &response, whole);
        let shown = self.shown.unwrap_or(whole);
        let place = |at: f64| {
            area.left()
                + ((at - shown.from) / shown.length()).clamp(-0.1, 1.1) as f32 * area.width()
        };
        let at = |x: f32| {
            let share = ((x - area.left()) / area.width()).clamp(0.0, 1.0);
            shown.from + f64::from(share) * shown.length()
        };
        let head = place(now.at.into());
        let mut wish = self.follow(ui, &response, head, at);
        self.paint(ui, area, shown, now, place);
        ring(ui, &response, 6.0);
        response.widget_info(|| {
            let mut info = WidgetInfo::labeled(Role::Slider, true, "Time");
            info.current_text_value = Some(time(now.at));
            info
        });
        let mut has_card = false;
        if let Some(chosen) = self.chosen.filter(|_| self.grip.is_none()) {
            let middle = place((chosen.from + chosen.to) / 2.0).clamp(area.left(), area.right());
            let above = pos2(middle, area.top() - 14.0);
            has_card = true;
            match draw_chosen(ui.ctx(), above, chosen, time, can) {
                Some(Answer::Zoom) => {
                    let middle = (chosen.from + chosen.to) / 2.0;
                    self.shown = Some(chosen.zoom(1.1, middle, whole));
                    self.chosen = None;
                }
                Some(Answer::Ask) => wish = Some(Wish::Ask),
                Some(Answer::Export) => wish = Some(Wish::Export),
                None => {}
            }
        }
        // Its buttons are where this would be.
        let pointer = response.hover_pos().filter(|_| !has_card);
        if let Some(pointer) = pointer {
            let there = at(pointer.x) as u32;
            self.draw_there(ui, pos2(pointer.x, area.top() - 14.0), there, time);
            if self.wanted != Some(there) && wish.is_none() {
                self.wanted = Some(there);
                wish = Some(Wish::Peek(there));
            }
        } else {
            self.wanted = None;
        }
        wish
    }

    fn zoom(&mut self, ui: &Ui, area: Rect, response: &Response, whole: Part) {
        let Some(pointer) = response.hover_pos() else {
            return;
        };
        let (by, pinch) = ui.input(|input| (input.smooth_scroll_delta, input.zoom_delta()));
        let shown = self.shown.unwrap_or(whole);
        if by.x.abs() > by.y.abs() {
            let by = -f64::from(by.x / area.width()) * shown.length();
            let (from, to) = (shown.from + by, shown.to + by);
            self.shown = self.shown.map(|_| Part { from, to }.inside(whole));
        } else if by.y != 0.0 || pinch != 1.0 {
            let share = f64::from((pointer.x - area.left()) / area.width());
            let around = shown.from + share * shown.length();
            let by = f64::from((-by.y / 300.0).exp() / pinch);
            let shown = shown.zoom(by, around, whole);
            let is_all = shown.from <= whole.from && shown.to >= whole.to;
            self.shown = (!is_all).then_some(shown);
        }
    }

    /// What the mouse or a finger does.
    fn follow(
        &mut self,
        ui: &Ui,
        response: &Response,
        head: f32,
        at: impl Fn(f32) -> f64,
    ) -> Option<Wish> {
        let is_down = response.is_pointer_button_down_on();
        if is_down
            && self.grip.is_none()
            && let Some(Pos2 { x, .. }) = ui.input(|input| input.pointer.press_origin())
        {
            // Fingers can't move over it without touching, so they always look around.
            let is_head = ui.input(|input| input.any_touches()) || (x - head).abs() <= NEAR;
            let moves = is_head.then_some(Moves::Time);
            self.grip = Some(Grip {
                x,
                at: at(x),
                moves,
            });
        }
        let grip = self.grip.as_mut()?;
        let x = (response.interact_pointer_pos()).map_or(grip.x, |pointer| pointer.x);
        if grip.moves.is_none() && (x - grip.x).abs() > STILL {
            grip.moves = Some(Moves::Part);
        }
        let (moves, from) = (grip.moves, grip.at);
        if !is_down {
            self.grip = None;
        }
        match moves {
            Some(Moves::Part) => {
                let to = at(x);
                self.chosen = Some(Part {
                    from: from.min(to),
                    to: from.max(to),
                });
                None
            }
            Some(Moves::Time) => Some(Wish::Seek(at(x) as u32)),
            None if !is_down => {
                self.chosen = None;
                Some(Wish::Seek(at(x) as u32))
            }
            None => None,
        }
    }

    fn paint(&self, ui: &Ui, area: Rect, shown: Part, now: Watched, place: impl Fn(f64) -> f32) {
        let colors = Colors::of(ui.ctx());
        let painter = ui.painter();
        let line = Rect::from_x_y_ranges(area.x_range(), area.top() + 28.0..=area.top() + 42.0);
        painter.rect_filled(line, 4.0, colors.fill);
        let least = f64::from(NARROW / area.width()) * shown.length();
        let mut colored = Vec::new();
        let mut free = area.left();
        for bar in bars(&self.stretches, now.end.into(), shown, least, &self.only) {
            let (left, right) = (place(bar.from), place(bar.to));
            let color = if bar.is_meant {
                self.color(ui.ctx(), bar.app)
            } else {
                colors.fill_more
            };
            let right_edge = (right - 2.0).max(left + 1.0);
            let bar_area = Rect::from_x_y_ranges(left..=right_edge, line.y_range());
            painter.rect_filled(bar_area, 2.0, color.gamma_multiply(PALE));
            colored.push((bar_area.x_range(), color));
            if bar.is_meant && left >= free && right - left >= ICON * 0.75 {
                let corner = pos2(left.min(area.right() - ICON), area.top() + 4.0);
                self.badge(ui, bar.app, Rect::from_min_size(corner, vec2(BADGE, BADGE)));
                free = left + ICON;
            }
        }
        // As high as how much people did.
        let count = (area.width() / STEP).ceil().max(1.0) as usize;
        let step = area.width() / count as f32;
        for (index, share) in busyness(&self.busy, shown, count).into_iter().enumerate() {
            if share == 0.0 {
                continue;
            }
            let left = area.left() + index as f32 * step;
            let top = line.bottom() - line.height() * (LOWEST + (1.0 - LOWEST) * share.min(1.0));
            let color = colored.iter().find(|(across, _)| across.contains(left));
            let color = color.map_or(colors.fill_more, |(_, color)| *color);
            let bar = Rect::from_x_y_ranges(left..=left + step, top..=line.bottom());
            painter.rect_filled(bar, 0.0, color);
        }
        let mark = |x: f32, wide: f32, edge: f32| {
            let mark = Rect::from_center_size(pos2(x, line.center().y), vec2(wide, 26.0));
            painter.rect_filled(mark.expand(edge), wide / 2.0 + edge, colors.panel);
            painter.rect_filled(mark, wide / 2.0, colors.text);
        };
        let is_shown = |at: f64| at >= shown.from && at <= shown.to;
        for at in self.found.iter().map(|at| f64::from(*at)) {
            if is_shown(at) {
                mark(place(at), 3.0, 1.0);
            }
        }
        if let Some(chosen) = self.chosen {
            let [left, right] =
                [chosen.from, chosen.to].map(|at| place(at).clamp(area.left(), area.right()));
            let chosen = Rect::from_x_y_ranges(left..=right, area.y_range());
            painter.rect_filled(chosen, 6.0, colors.text.gamma_multiply(0.12));
        }
        if is_shown(now.at.into()) {
            mark(place(now.at.into()), 6.0, 2.0);
        }
    }

    /// What was where the mouse is.
    fn draw_there(&self, ui: &Ui, above: Pos2, at: u32, time: &dyn Fn(u32) -> String) {
        let colors = Colors::of(ui.ctx());
        let later = self.stretches.partition_point(|stretch| stretch.at <= at);
        let stretch = later.checked_sub(1).map(|index| &self.stretches[index]);
        let there = Area::new(Id::unique("what was there"))
            .order(Order::Tooltip)
            .interactable(false)
            .pivot(Align2::CENTER_BOTTOM)
            .fixed_pos(above);
        let shown = there.show(ui.ctx(), |ui| {
            card(colors, 16).inner_margin(12).show(ui, |ui| {
                ui.set_max_width(PICTURE);
                ui.spacing_mut().item_spacing.y = 4.0;
                if let Some((_, picture)) = &self.peeked {
                    let high = picture.resolution_vec2().y / picture.resolution_vec2().x * PICTURE;
                    let image = Image::new(picture).fit_to_exact_size(vec2(PICTURE, high));
                    ui.add(image.corner_radius(8));
                }
                if let Some(stretch) = stretch.filter(|stretch| !stretch.app.is_empty()) {
                    ui.horizontal(|ui| {
                        self.draw_badge(ui, &stretch.app);
                        ui.label(RichText::new(&*stretch.app).font(bold(15.0)));
                        ui.label(RichText::new(&*stretch.kind).color(colors.dim));
                    });
                    if !stretch.title.is_empty() && stretch.title != stretch.app {
                        ui.add(egui::Label::new(&*stretch.title).truncate());
                    }
                }
                ui.label(RichText::new(time(at)).color(colors.dim));
            })
        });
        keep_above(ui.ctx(), &shown.inner.response, above);
    }
}

/// The place of something with its lower edge there depends on how high it was the last time.
fn keep_above(context: &Context, shown: &egui::Response, above: Pos2) {
    if (shown.rect.bottom() - above.y).abs() > 1.0 {
        context.request_discard("it has another height");
    }
}

enum Answer {
    Zoom,
    Ask,
    Export,
}

/// What to do with the part that someone has chosen.
fn draw_chosen(
    context: &Context,
    above: Pos2,
    chosen: Part,
    time: &dyn Fn(u32) -> String,
    can: Can,
) -> Option<Answer> {
    let there = Area::new(Id::unique("what is chosen"))
        .order(Order::Foreground)
        .pivot(Align2::CENTER_BOTTOM)
        .fixed_pos(above);
    let shown = there.show(context, |ui| {
        let margin = egui::Margin {
            left: 16,
            ..egui::Margin::same(6)
        };
        let frame = card(Colors::of(context), 24).inner_margin(margin);
        frame
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    let [from, to] = [chosen.from, chosen.to].map(|at| time(at as u32));
                    ui.label(format!("{from} to {to}"));
                    ui.add_space(8.0);
                    let mut answer = None;
                    if button(ui, "Zoom in", false, vec2(0.0, 36.0)).clicked() {
                        answer = Some(Answer::Zoom);
                    }
                    if can.ask && button(ui, "Ask an agent", false, vec2(0.0, 36.0)).clicked() {
                        answer = Some(Answer::Ask);
                    }
                    if can.export && button(ui, "Export video", false, vec2(0.0, 36.0)).clicked() {
                        answer = Some(Answer::Export);
                    }
                    answer
                })
                .inner
            })
            .inner
    });
    shown.inner
}

/// Shows where the words are that someone has looked for.
pub fn point_out(context: &Context, place: Rect) {
    let painter = context.layer_painter(egui::LayerId::background());
    for (width, color, far) in [
        (2.0, Color32::from_black_alpha(128), 5.0),
        (3.0, Color32::from_rgb(0xff, 0xd2, 0x3f), 3.0),
    ] {
        let kind = StrokeKind::Inside;
        let stroke = Stroke::new(width, color);
        painter.rect_stroke(place.expand(far), 4.0 + far, stroke, kind);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stretch(at: u32, app: &'static str) -> Stretch<'static> {
        let title = "".into();
        let app = app.into();
        Stretch {
            at,
            app,
            title,
            ..Stretch::default()
        }
    }

    #[test]
    fn how_much_people_did_is_spread_over_the_parts() {
        let busy = [(100, 200, 80), (200, 300, 40)].map(|(since, until, percent)| Busy {
            since,
            until,
            percent,
        });
        let part = Part {
            from: 50.0,
            to: 450.0,
        };
        let shares = busyness(&busy, part, 4);
        // Half of the first part is before anything has happened.
        let right = [0.4, 0.6, 0.2, 0.0];
        let is_near = |(share, right): (&f32, &f32)| (share - right).abs() < 0.001;
        assert!(shares.iter().zip(&right).all(is_near), "{shares:?}");
    }

    #[test]
    fn short_stretches_become_one() {
        let all = [
            stretch(0, "Editor"),
            stretch(10_000, "Chat"),
            stretch(10_100, "Mail"),
            stretch(10_900, ""),
            stretch(20_000, "Editor"),
        ];
        let part = Part {
            from: 5000.0,
            to: 25_000.0,
        };
        let seen: Vec<_> = (bars(&all, 30_000.0, part, 500.0, &Only::default()).into_iter())
            .map(|bar| (bar.from as u32, bar.to as u32, bar.app))
            .collect();
        assert_eq!(
            seen,
            [
                (5000, 10_000, "Editor"),
                (10_000, 10_900, "Mail"),
                (20_000, 25_000, "Editor"),
            ]
        );
    }

    #[test]
    fn zooming_keeps_what_is_under_the_mouse() {
        let whole = Part {
            from: 0.0,
            to: 100_000.0,
        };
        let half = whole.zoom(0.5, 80_000.0, whole);
        assert_eq!((half.from, half.to), (40_000.0, 90_000.0));
        assert_eq!(half.zoom(4.0, 50_000.0, whole), whole);
        assert_eq!(half.zoom(0.001, 60_000.0, whole).length(), LEAST);
    }
}
