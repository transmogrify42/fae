//! The numbers in the lower right corner, each with a graph of the last minute.

use crate::glass::Pane;
use crate::ui::{Colors, bold};
use egui::epaint::{Mesh, Vertex, WHITE_UV};
use egui::{
    Align2, Area, Color32, Context, CornerRadius, FontId, Id, Order, Painter, Pos2, Rect, Role,
    Sense, Shape, Stroke, StrokeKind, Theme, Ui, UiBuilder, Vec2, WidgetInfo, pos2, vec2,
};
use std::collections::VecDeque;

/// In the order of the menu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Metric {
    Frames,
    Dropped,
    Delay,
    Data,
    ServerProcessor,
    ServerGraphics,
    Processor,
    Graphics,
    Decoding,
}

use Metric::*;

const ALL: [Metric; 9] = [
    Frames,
    Dropped,
    Delay,
    Data,
    ServerProcessor,
    ServerGraphics,
    Processor,
    Graphics,
    Decoding,
];

const GROUPS: [(&str, &[Metric]); 3] = [
    ("Picture", &[Frames, Dropped, Delay, Data]),
    ("Server", &[ServerProcessor, ServerGraphics]),
    ("This computer", &[Processor, Graphics, Decoding]),
];

impl Metric {
    /// Below the name of its group.
    fn name(self) -> &'static str {
        match self {
            Frames => "Frames per second",
            Dropped => "Dropped frames",
            Delay => "Delay",
            Data => "Data",
            ServerProcessor | Processor => "CPU",
            ServerGraphics | Graphics => "GPU",
            Decoding => "Decoding",
        }
    }

    /// Without its group.
    fn short_name(self) -> &'static str {
        match self {
            Frames => "Frames",
            Dropped => "Dropped",
            ServerProcessor => "Server CPU",
            ServerGraphics => "Server GPU",
            _ => self.name(),
        }
    }

    fn unit(self) -> &'static str {
        match self {
            Frames => "fps",
            Delay => "ms",
            Data => "Mbit/s",
            _ => "%",
        }
    }

    /// In the file with the choices.
    fn word(self) -> &'static str {
        match self {
            Frames => "frames",
            Dropped => "dropped",
            Delay => "delay",
            Data => "data",
            ServerProcessor => "server-cpu",
            ServerGraphics => "server-gpu",
            Processor => "cpu",
            Graphics => "gpu",
            Decoding => "decoding",
        }
    }

    fn print(self, value: f32) -> String {
        match self {
            Data => format!("{value:.1}"),
            _ => format!("{value:.0}"),
        }
    }

    /// What the top of its graph means, if its largest value is this.
    fn top(self, largest: f32) -> f32 {
        let usual = match self {
            Frames => 60.0,
            Delay => 50.0,
            Data => 5.0,
            _ => 100.0,
        };
        largest.max(usual) * 1.08
    }
}

/// Which ones someone wants to see. Never none.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Metrics(u16);

impl Default for Metrics {
    fn default() -> Self {
        Self(1 << Frames as u16)
    }
}

impl Metrics {
    fn has(self, metric: Metric) -> bool {
        self.0 & (1 << metric as u16) != 0
    }

    fn switch(&mut self, metric: Metric) {
        let next = self.0 ^ (1 << metric as u16);
        if next != 0 {
            self.0 = next;
        }
    }

    pub fn parse(text: &str) -> Self {
        let chosen = ALL.into_iter().filter(|metric| {
            let mut words = text.split(',');
            words.any(|word| word == metric.word())
        });
        let bits = chosen.fold(0, |bits, metric| bits | 1 << metric as u16);
        if bits == 0 {
            Self::default()
        } else {
            Self(bits)
        }
    }

    pub fn print(self) -> String {
        let chosen = ALL.into_iter().filter(|metric| self.has(*metric));
        chosen.map(Metric::word).collect::<Vec<_>>().join(",")
    }
}

/// One value for each metric. None if it isn't known.
pub type Sample = [Option<f32>; ALL.len()];

#[derive(Default)]
pub struct Numbers {
    /// One for each second, the oldest first.
    history: VecDeque<Sample>,
    /// How many there have been.
    added: usize,
    has_menu: bool,
    /// Without a GPU, blurring what is behind would take longer than all the rest.
    pub has_glass: bool,
    /// What to draw behind them.
    pub panes: Vec<Pane>,
}

/// How many samples a graph shows.
const KEPT: usize = 60;
const ROW: f32 = 20.0;
const GRAPH: Vec2 = vec2(52.0, 15.0);
const GAP: f32 = 7.0;
const ITEM: f32 = 22.0;
const MENU: f32 = 186.0;

impl Numbers {
    pub fn add(&mut self, sample: Sample) {
        if self.history.len() == KEPT {
            self.history.pop_front();
        }
        self.history.push_back(sample);
        self.added += 1;
    }

    pub fn now(&self, metric: Metric) -> Option<f32> {
        self.history.back()?[metric as usize]
    }

    /// The delay in the last minute, for the settings.
    pub fn draw_delay(&self, ui: &mut Ui, height: f32) {
        let colors = Colors::of(ui.ctx());
        let size = vec2(ui.available_width(), height);
        let (area, response) = ui.allocate_exact_size(size, Sense::hover());
        response.widget_info(|| WidgetInfo::labeled(Role::Image, true, "Delay in the last minute"));
        ui.painter().rect_filled(area, 14.0, colors.fill);
        let look = Look {
            line: colors.on,
            ..Look::of(ui.ctx())
        };
        let inside = area.shrink2(vec2(12.0, 10.0));
        self.graph(ui.painter(), inside, Delay, &look);
    }

    /// In this corner. A click opens the menu, or closes it.
    pub fn draw(&mut self, context: &Context, free: Rect, chosen: &mut Metrics) {
        self.panes.clear();
        let known = |metric: &Metric| self.now(*metric).is_some();
        let rows = ALL.into_iter().filter(|metric| chosen.has(*metric));
        let rows: Vec<_> = rows.filter(known).collect();
        if rows.is_empty() {
            return;
        }
        let look = Look::of(context);
        let has_names = rows.len() > 1 || rows != [Frames];
        let names = if has_names {
            let widths = rows.iter().map(|metric| name_width(context, *metric));
            widths.fold(0.0, f32::max).ceil() + GAP
        } else {
            0.0
        };
        let values = if rows.contains(&Data) { 66.0 } else { 42.0 };
        let around = vec2(9.0, 4.0);
        let width = names + GRAPH.x + GAP + values;
        let size = vec2(width, ROW * rows.len() as f32) + around * 2.0;
        let corner = free.right_bottom() - Vec2::splat(12.0);
        let area = Rect::from_min_max(corner - size, corner);
        let was_open = self.has_menu;
        let shown = Area::new(Id::unique("numbers")).order(Order::Middle);
        let shown = shown.fixed_pos(area.min).constrain(false);
        shown.show(context, |ui| {
            let button = ui.allocate_rect(area, Sense::click());
            button.widget_info(|| {
                WidgetInfo::selected(Role::Button, true, was_open, "Choose what to show")
            });
            if button.clicked() {
                self.has_menu ^= true;
            }
            self.back(ui, area, if rows.len() > 1 { 11.0 } else { 14.0 }, &look);
            for (index, metric) in rows.iter().enumerate() {
                let start = area.min + around + vec2(0.0, ROW * index as f32);
                let row = Rect::from_min_size(start, vec2(width, ROW));
                self.row(ui, row, *metric, names, &look);
            }
        });
        if self.has_menu {
            self.menu(context, area, chosen, &look);
            context.request_repaint();
        } else if was_open {
            context.request_repaint();
        }
    }

    /// What is behind one of them.
    fn back(&mut self, ui: &Ui, area: Rect, radius: f32, look: &Look) {
        let corners = CornerRadius::same(radius as u8);
        if self.has_glass {
            self.panes.push(Pane {
                area,
                radius,
                tint: look.glass,
                shadow: (22.0, 0.12),
            });
        } else {
            ui.painter().rect_filled(area, corners, look.solid);
        }
        let rim = Stroke::new(0.75, look.rim);
        ui.painter()
            .rect_stroke(area, corners, rim, StrokeKind::Inside);
    }

    fn row(&self, ui: &Ui, row: Rect, metric: Metric, names: f32, look: &Look) {
        let painter = ui.painter();
        let middle = row.center().y;
        let small = FontId::proportional(11.5);
        if names > 0.0 {
            let place = pos2(row.left(), middle);
            let name = metric.short_name();
            painter.text(place, Align2::LEFT_CENTER, name, name_font(), look.dim);
        }
        let start = pos2(row.left() + names, middle - GRAPH.y / 2.0);
        self.graph(painter, Rect::from_min_size(start, GRAPH), metric, look);
        let unit = painter.text(
            pos2(row.right(), middle),
            Align2::RIGHT_CENTER,
            metric.unit(),
            small,
            look.dim,
        );
        let value = self.now(metric).unwrap_or_default();
        let place = pos2(unit.left() - 3.0, middle);
        let text = metric.print(value);
        painter.text(place, Align2::RIGHT_CENTER, text, bold(13.0), look.text);
    }

    /// The newest is on the right. It is empty on the left until there are enough.
    fn graph(&self, painter: &Painter, area: Rect, metric: Metric, look: &Look) {
        let values = || self.history.iter().map(|sample| sample[metric as usize]);
        let largest = values().flatten().fold(0.0, f32::max);
        let top = metric.top(largest);
        let step = (area.width() - 2.0) / (KEPT - 1) as f32;
        let across = |index: usize| {
            let age = self.history.len() - 1 - index;
            area.right() - 2.0 - age as f32 * step
        };
        let points: Vec<Pos2> = values()
            .enumerate()
            .filter_map(|(index, value)| {
                let down = area.bottom() - 1.0 - value? / top * (area.height() - 2.0);
                Some(pos2(across(index), down))
            })
            .collect();
        // Shows how far it goes until there is a minute to draw.
        let ground = [area.left_bottom(), area.right_bottom()].map(|end| end - vec2(0.0, 1.0));
        painter.line_segment(ground, Stroke::new(1.0, look.fill));
        let mut below = Mesh::default();
        for point in &points {
            for (pos, strength) in [(*point, 0.34), (pos2(point.x, area.bottom()), 0.0)] {
                below.vertices.push(Vertex {
                    pos,
                    uv: WHITE_UV,
                    color: look.line.gamma_multiply(strength),
                });
            }
        }
        for left in (0..points.len().saturating_sub(1) as u32).map(|index| index * 2) {
            below.add_triangle(left, left + 1, left + 2);
            below.add_triangle(left + 1, left + 2, left + 3);
        }
        painter.add(Shape::mesh(below));
        if metric == Frames {
            // Where some are missing. Two seconds share a mark, so that there is room between them.
            let dropped = |index: usize| self.history.get(index)?[Dropped as usize];
            // Counted from the first one of all, so that marks don't jump.
            let first = self.added % 2;
            for start in (first..self.history.len()).step_by(2) {
                let most = dropped(start).unwrap_or_default();
                let most = most.max(dropped(start + 1).unwrap_or_default());
                if most > 0.0 {
                    let height = (most * 0.25).clamp(2.0, area.height() * 0.55);
                    let from = pos2(across(start), area.bottom());
                    let line = [from, from - vec2(0.0, height)];
                    painter.line_segment(line, Stroke::new(0.8, look.dropped));
                }
            }
        }
        let last = points.last().copied();
        painter.add(Shape::line(points, Stroke::new(1.25, look.line)));
        if let Some(last) = last {
            painter.circle_filled(last, 1.7, look.line);
        }
    }

    /// Beside the numbers.
    fn menu(&mut self, context: &Context, beside: Rect, chosen: &mut Metrics, look: &Look) {
        let groups = GROUPS.map(|(name, metrics)| {
            let known = metrics.iter().filter(|metric| self.now(**metric).is_some());
            (name, known.copied().collect::<Vec<_>>())
        });
        let groups: Vec<_> = groups
            .into_iter()
            .filter(|(_, all)| !all.is_empty())
            .collect();
        let items: usize = groups.iter().map(|(_, all)| all.len() + 1).sum();
        let size = vec2(MENU, items as f32 * ITEM + 8.0);
        let corner = beside.left_bottom() - vec2(8.0, 0.0);
        let area = Rect::from_min_max(corner - size, corner);
        let is_outside = context.input(|input| {
            let place = input.pointer.interact_pos();
            let is_on = |place| area.contains(place) || beside.contains(place);
            input.pointer.any_pressed() && !place.is_some_and(is_on)
        });
        if is_outside {
            self.has_menu = false;
        }
        let shown = Area::new(Id::unique("menu of the numbers")).order(Order::Foreground);
        let shown = shown.fixed_pos(area.min).constrain(false);
        shown.show(context, |ui| {
            // Nothing behind it hears the mouse.
            ui.allocate_rect(area, Sense::click());
            self.back(ui, area, 11.0, look);
            let mut top = area.top() + 4.0;
            let mut next = || {
                let start = pos2(area.left() + 4.0, top);
                top += ITEM;
                Rect::from_min_size(start, vec2(MENU - 8.0, ITEM))
            };
            for (name, metrics) in groups {
                let place = pos2(area.left() + 12.0, next().center().y + 2.0);
                let font = bold(11.5);
                ui.painter()
                    .text(place, Align2::LEFT_CENTER, name, font, look.dim);
                for metric in metrics {
                    self.item(ui, next(), name, metric, chosen, look);
                }
            }
        });
    }

    fn item(
        &self,
        ui: &mut Ui,
        area: Rect,
        group: &str,
        metric: Metric,
        chosen: &mut Metrics,
        look: &Look,
    ) {
        let is_on = chosen.has(metric);
        let name = metric.name();
        let ui = &mut ui.new_child(UiBuilder::new().max_rect(area));
        let item = ui.interact(area, Id::unique(("numbers", metric as u8)), Sense::click());
        let label = format!("{group}: {name}");
        item.widget_info(|| WidgetInfo::selected(Role::CheckBox, true, is_on, &label));
        if item.clicked() {
            chosen.switch(metric);
        }
        let painter = ui.painter();
        if item.hovered() || item.has_focus() {
            painter.rect_filled(area, 7.0, look.fill);
        }
        let middle = area.center().y;
        if is_on {
            let start = pos2(area.left() + 6.0, middle - 5.0);
            let check = [vec2(1.0, 5.4), vec2(3.8, 8.2), vec2(9.0, 2.4)];
            let check = check.map(|place| start + place).to_vec();
            painter.add(Shape::line(check, Stroke::new(1.8, look.line)));
        }
        let place = pos2(area.left() + 22.0, middle);
        let font = FontId::proportional(12.5);
        painter.text(place, Align2::LEFT_CENTER, name, font, look.text);
        let value = metric.print(self.now(metric).unwrap_or_default());
        let value = format!("{value} {}", metric.unit());
        let place = pos2(area.right() - 8.0, middle);
        let font = FontId::proportional(11.5);
        painter.text(place, Align2::RIGHT_CENTER, value, font, look.dim);
    }
}

fn name_font() -> FontId {
    FontId::proportional(12.0)
}

fn name_width(context: &Context, metric: Metric) -> f32 {
    let name = metric.short_name().to_owned();
    let text = |fonts: &mut egui::epaint::text::FontsView<'_>| {
        fonts.layout_no_wrap(name, name_font(), Color32::WHITE)
    };
    context.fonts_mut(text).size().x
}

/// The colors on glass.
struct Look {
    text: Color32,
    dim: Color32,
    line: Color32,
    dropped: Color32,
    fill: Color32,
    rim: Color32,
    glass: Color32,
    solid: Color32,
}

impl Look {
    fn of(context: &Context) -> Self {
        let is_light = context.theme() == Theme::Light;
        let either = |light, dark| if is_light { light } else { dark };
        let colors = Colors::of(context);
        let clear = Color32::from_rgba_unmultiplied;
        Self {
            text: colors.text,
            dim: either(
                Color32::from_rgb(0x3c, 0x3c, 0x42),
                clear(255, 255, 255, 220),
            ),
            line: colors.focus,
            dropped: either(
                Color32::from_rgb(0xc2, 0x3a, 0x12),
                Color32::from_rgb(0xff, 0x9a, 0x70),
            ),
            fill: either(Color32::from_black_alpha(23), Color32::from_white_alpha(36)),
            rim: either(clear(255, 255, 255, 165), clear(255, 255, 255, 70)),
            // Light enough or dark enough for the text, whatever is behind it.
            glass: either(clear(252, 252, 254, 150), clear(20, 20, 26, 150)),
            solid: colors.panel,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn choices_are_kept_and_never_empty() {
        let mut chosen = Metrics::default();
        assert_eq!(chosen.print(), "frames");
        chosen.switch(Frames);
        assert_eq!(chosen, Metrics::default());
        chosen.switch(ServerGraphics);
        chosen.switch(Frames);
        assert_eq!(chosen.print(), "server-gpu");
        assert_eq!(Metrics::parse("server-gpu"), chosen);
        assert_eq!(Metrics::parse("something newer"), Metrics::default());
    }

    #[test]
    fn a_minute_is_kept() {
        let mut numbers = Numbers::default();
        assert_eq!(numbers.now(Frames), None);
        for frames in 0..100 {
            let mut sample = Sample::default();
            sample[Frames as usize] = Some(frames as f32);
            numbers.add(sample);
        }
        assert_eq!(numbers.history.len(), KEPT);
        assert_eq!(numbers.now(Frames), Some(99.0));
        assert_eq!(numbers.now(Graphics), None);
    }
}
