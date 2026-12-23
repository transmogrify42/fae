//! The settings, drawn over the desktop, and the button that opens them.

use egui::epaint::text::{FontInsert, FontPriority, FontTweak, InsertFontFamily, VariationCoords};
use egui::{
    Align, Align2, Area, Color32, ComboBox, CornerRadius, FontFamily, FontId, Frame, Id, Layout,
    Margin, Modal, Pos2, Rect, Response, RichText, Role, Sense, Shadow, Shape, Stroke, Theme, Ui,
    Vec2, WidgetInfo, pos2, vec2,
};
use egui_winit::accesskit_winit;
use fae_protocol::{Limit, Quality};
use std::time::{Duration, Instant};
use winit::dpi::PhysicalPosition;
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, EventLoopProxy, OwnedDisplayHandle};
use winit::window::{CursorIcon, Window};

/// What most monitors have.
const SIZES: [(u16, u16); 9] = [
    (1280, 720),
    (1366, 768),
    (1440, 900),
    (1600, 900),
    (1920, 1080),
    (1920, 1200),
    (2560, 1440),
    (2560, 1600),
    (3840, 2160),
];

/// In megabits per second.
const LIMITS: [u32; 5] = [50, 20, 10, 5, 2];

/// How long the button stays after connecting, so that people know where it is.
const HELLO: Duration = Duration::from_secs(4);

/// How long the mouse has to rest at the top edge before the button comes out, so that it isn't
/// in the way of someone who only passes.
const REST: Duration = Duration::from_millis(400);

/// How far from the middle that can be, and how far down the mouse is gone again.
const REACH: f32 = 170.0;
const GONE: f32 = 90.0;

/// How often to look how the picture arrives, while someone sees it.
const LOOK: Duration = Duration::from_secs(1);

const FULL_SCREEN_KEYS: &str = if cfg!(target_os = "macos") {
    "Control-Command-F"
} else {
    "Ctrl+Alt+Enter"
};

/// What this person has chosen.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Choices {
    /// None follows the window.
    pub size: Option<(u16, u16)>,
    /// In kilobits per second. Zero for none.
    pub limit: u32,
    pub less_data: bool,
    pub full_screen: bool,
}

/// How pictures have arrived since the last answer.
#[derive(Debug, Default)]
struct Count {
    since: Option<Instant>,
    frames: u32,
    bytes: usize,
}

/// What a painter needs to draw it.
pub struct Layer {
    pub shapes: Vec<egui::ClippedPrimitive>,
    pub textures: egui::TexturesDelta,
    pub pixels_per_point: f32,
}

pub struct Panel {
    context: egui::Context,
    state: egui_winit::State,
    pub is_open: bool,
    /// Someone uses a screen reader, which has to know what is here.
    is_read: bool,
    pub choices: Choices,
    /// Not everyone may change the desktop's size.
    pub can_resize: bool,
    pub full_color: bool,
    /// The button shows until then.
    until: Option<Instant>,
    is_near: bool,
    resting: Option<Instant>,
    pointer: Pos2,
    button: Rect,
    /// When it wants to be drawn again.
    again: Option<Instant>,
    asked: Option<Instant>,
    count: Count,
    /// What it says about the picture.
    state_now: [String; 5],
}

impl Panel {
    /// `window` must not be visible yet.
    pub fn new<T: From<accesskit_winit::Event> + Send>(
        events: &ActiveEventLoop,
        display: &OwnedDisplayHandle,
        window: &Window,
        proxy: EventLoopProxy<T>,
        choices: Choices,
    ) -> Self {
        let context = egui::Context::default();
        context.options_mut(|options| options.fallback_theme = Theme::Light);
        add_fonts(&context);
        context.style_mut_of(Theme::Light, |style| dress(style, &LIGHT));
        context.style_mut_of(Theme::Dark, |style| dress(style, &DARK));
        let mut state = egui_winit::State::new(
            context.clone(),
            egui::ViewportId::ROOT,
            display,
            Some(window.scale_factor() as f32),
            window.theme(),
            None,
        );
        state.init_accesskit(events, window, proxy);
        Self {
            context,
            state,
            is_open: false,
            is_read: false,
            choices,
            can_resize: true,
            full_color: true,
            until: Some(Instant::now() + HELLO),
            is_near: false,
            resting: None,
            pointer: Pos2::ZERO,
            button: Rect::NOTHING,
            again: None,
            asked: None,
            count: Count::default(),
            state_now: Default::default(),
        }
    }

    pub fn open(&mut self, window: &Window) {
        self.is_open = true;
        self.choices.full_screen = window.fullscreen().is_some();
        self.asked = None;
        self.count = Count::default();
        window.set_cursor_visible(true);
        window.set_cursor(CursorIcon::Default);
    }

    fn shows_button(&self) -> bool {
        self.is_near || self.until.is_some() || self.is_read
    }

    /// Whether there is anything to draw.
    pub fn is_visible(&self) -> bool {
        self.is_open || self.shows_button()
    }

    /// Whether the mouse is on it, and not on the desktop.
    pub fn has_pointer(&self) -> bool {
        self.is_open || self.shows_button() && self.button.contains(self.pointer)
    }

    /// Returns whether to draw it again.
    pub fn hear(&mut self, window: &Window, event: &WindowEvent) -> bool {
        let was_visible = self.is_visible();
        if let WindowEvent::CursorMoved { position, .. } = event {
            self.moved(window, *position);
        } else if matches!(event, WindowEvent::CursorLeft { .. }) {
            (self.is_near, self.resting) = (false, None);
        }
        let wants_more = self.state.on_window_event(window, event).repaint;
        if !self.is_visible() {
            // Nobody else looks at them.
            self.state.egui_input_mut().events.clear();
        }
        was_visible != self.is_visible() || self.is_visible() && wants_more
    }

    fn moved(&mut self, window: &Window, position: PhysicalPosition<f64>) {
        let scale = window.scale_factor();
        let place = position.to_logical::<f32>(scale);
        let middle = window.inner_size().to_logical::<f32>(scale).width / 2.0;
        self.pointer = pos2(place.x, place.y);
        let is_there = (place.x - middle).abs() < REACH;
        if place.y > 1.0 || !is_there {
            self.resting = None;
        } else if !self.is_near {
            self.resting.get_or_insert_with(|| Instant::now() + REST);
        }
        self.is_near &= is_there && place.y < GONE;
    }

    /// Does what is due. Returns whether to draw it again, and whether to ask the desktop how
    /// the picture arrives.
    pub fn wait(&mut self) -> (bool, bool) {
        let now = Instant::now();
        let is_due = |time: &mut Option<Instant>| time.take_if(|time| *time <= now).is_some();
        let is_near = is_due(&mut self.resting);
        self.is_near |= is_near;
        let mut draws = is_near | is_due(&mut self.until) | is_due(&mut self.again);
        let asks = self.is_open && self.asked.is_none_or(|asked| asked + LOOK <= now);
        if asks {
            self.asked = Some(now);
        }
        draws |= asks;
        (draws, asks)
    }

    /// When to call `wait` again.
    pub fn next(&self) -> Option<Instant> {
        let ask = self.asked.filter(|_| self.is_open).map(|at| at + LOOK);
        let times = [self.resting, self.until, self.again, ask];
        times.into_iter().flatten().min()
    }

    pub fn read(&mut self, event: accesskit_winit::WindowEvent) {
        match event {
            accesskit_winit::WindowEvent::InitialTreeRequested => {
                self.context.enable_accesskit();
                self.is_read = true;
            }
            accesskit_winit::WindowEvent::ActionRequested(request) => {
                self.state.on_accesskit_action_request(request);
            }
            accesskit_winit::WindowEvent::AccessibilityDeactivated => {
                self.context.disable_accesskit();
                self.is_read = false;
            }
        }
    }

    pub fn count(&mut self, bytes: usize) {
        self.count.frames += 1;
        self.count.bytes += bytes;
    }

    pub fn set_quality(&mut self, quality: Quality) {
        let now = Instant::now();
        let count = std::mem::replace(
            &mut self.count,
            Count {
                since: Some(now),
                ..Count::default()
            },
        );
        let delay = self.asked.map_or(Duration::ZERO, |asked| now - asked);
        let seconds = count
            .since
            .map_or(LOOK, |since| now - since)
            .as_secs_f64()
            .max(0.001);
        let state = describe(quality.limit, self.choices.less_data, self.full_color);
        self.state_now = [
            state.into(),
            format!("{} ms", delay.as_millis()),
            format!(
                "{} per second",
                (f64::from(count.frames) / seconds).round() as u32
            ),
            format!("{:.1} Mbit/s", count.bytes as f64 * 8e-6 / seconds),
            if quality.on_gpu { "GPU" } else { "CPU" }.into(),
        ];
    }

    /// Lays everything out, and changes the choices to what this person does with it.
    pub fn draw(&mut self, window: &Window) -> Layer {
        let input = self.state.take_egui_input(window);
        let context = self.context.clone();
        let mut opens = false;
        let output = context.run_ui(input, |ui| {
            if self.is_open {
                self.settings(ui.ctx());
            } else if self.shows_button() {
                let shown = Area::new(Id::unique("button"))
                    .anchor(Align2::CENTER_TOP, vec2(0.0, 8.0))
                    .show(ui.ctx(), settings_button);
                self.button = shown.response.rect;
                opens |= shown.inner.clicked();
            }
        });
        if opens {
            self.open(window);
        }
        let again = output.viewport_output.get(&egui::ViewportId::ROOT);
        let delay = again.map_or(Duration::MAX, |again| again.repaint_delay);
        // It says a very long time if it doesn't need to.
        self.again = Instant::now()
            .checked_add(if opens { Duration::ZERO } else { delay })
            .filter(|_| delay < Duration::from_secs(3600) || opens);
        self.state
            .handle_platform_output(window, output.platform_output);
        Layer {
            shapes: context.tessellate(output.shapes, output.pixels_per_point),
            textures: output.textures_delta,
            pixels_per_point: output.pixels_per_point,
        }
    }

    fn settings(&mut self, context: &egui::Context) {
        let colors = Colors::of(context);
        let frame = Frame::new()
            .fill(colors.panel)
            .corner_radius(28)
            .inner_margin(24)
            .stroke(Stroke::new(1.0, colors.edge))
            .shadow(Shadow {
                offset: [0, 14],
                blur: 60,
                spread: 0,
                color: Color32::from_black_alpha(90),
            });
        let shown = Modal::new(Id::unique("settings"))
            // The desktop stays as it is, so that a choice shows what it does.
            .backdrop_color(Color32::TRANSPARENT)
            .frame(frame)
            .show(context, |ui| {
                ui.set_width(384.0);
                ui.spacing_mut().item_spacing = vec2(8.0, 4.0);
                let closes = row(ui, 32.0, |ui| {
                    ui.label(RichText::new("Settings").font(bold(26.0)));
                    ui.with_layout(Layout::right_to_left(Align::Center), close_button)
                        .inner
                        .clicked()
                });
                ui.add_space(20.0);
                if self.can_resize {
                    let name = |size: Option<(u16, u16)>| match size {
                        None => "Automatic".to_owned(),
                        Some((width, height)) => format!("{width} × {height}"),
                    };
                    let all = std::iter::once(None).chain(SIZES.map(Some));
                    choice(ui, "Resolution", &mut self.choices.size, all, name);
                }
                let full = &mut self.choices.full_screen;
                switch(ui, "Full screen", FULL_SCREEN_KEYS, full);
                ui.add_space(20.0);
                let name = |limit: u32| match limit {
                    0 => "None".to_owned(),
                    limit => format!("{} Mbit/s", limit / 1000),
                };
                let limit = &mut self.choices.limit;
                let all = std::iter::once(0).chain(LIMITS.map(|limit| limit * 1000));
                choice(ui, "Speed limit", limit, all, name);
                let about = "Colored text and fine lines look softer";
                switch(ui, "Use less data", about, &mut self.choices.less_data);
                ui.add_space(8.0);
                self.quality(ui, colors);
                closes
            });
        if shown.inner || shown.should_close() {
            self.is_open = false;
            self.context.request_repaint();
        }
    }

    fn quality(&self, ui: &mut Ui, colors: &Colors) {
        let [state, values @ ..] = &self.state_now;
        let frame = Frame::new()
            .fill(colors.fill)
            .corner_radius(14)
            .inner_margin(Margin::symmetric(16, 14));
        frame.show(ui, |ui| {
            ui.label(RichText::new(state).font(bold(15.0)));
            ui.add_space(6.0);
            let left = ui.max_rect().left();
            let top = ui.cursor().top();
            let places = [0.0, 78.0, 203.0, 305.0];
            let names = ["Delay", "Frames", "Data", "Encoder"];
            // They stay where they are, however long the numbers get.
            for ((x, name), value) in places.into_iter().zip(names).zip(values) {
                let area = Rect::from_min_size(pos2(left + x, top), vec2(124.0, 38.0));
                ui.scope_builder(egui::UiBuilder::new().max_rect(area), |ui| {
                    ui.spacing_mut().item_spacing.y = 1.0;
                    ui.label(RichText::new(name).size(13.0).color(colors.dim));
                    ui.label(RichText::new(value).size(13.0));
                });
            }
            ui.allocate_space(vec2(ui.available_width(), 0.0));
        });
    }
}

/// The first thing to say about the picture.
fn describe(limit: Limit, less_data: bool, full_color: bool) -> &'static str {
    match limit {
        Limit::Person => "Your speed limit is lowering the quality",
        Limit::Connection => "Your connection is lowering the quality",
        Limit::Nothing if less_data => "Using less data",
        Limit::Nothing if !full_color => "Reduced color",
        Limit::Nothing => "Full quality",
    }
}

/// The same as in the browser.
struct Colors {
    panel: Color32,
    text: Color32,
    dim: Color32,
    fill: Color32,
    fill_more: Color32,
    edge: Color32,
    switch: Color32,
    on: Color32,
    focus: Color32,
}

const LIGHT: Colors = Colors {
    panel: Color32::from_rgb(0xfb, 0xfb, 0xfd),
    text: Color32::from_rgb(0x1d, 0x1d, 0x1f),
    dim: Color32::from_rgb(0x5f, 0x5f, 0x66),
    fill: Color32::from_rgb(0xec, 0xec, 0xee),
    fill_more: Color32::from_rgb(0xdf, 0xdf, 0xe1),
    edge: Color32::from_rgb(0xc4, 0xc4, 0xc8),
    switch: Color32::from_rgb(0x85, 0x85, 0x8c),
    on: Color32::from_rgb(0x1f, 0x8f, 0x4e),
    focus: Color32::from_rgb(0x00, 0x5f, 0xd6),
};

const DARK: Colors = Colors {
    panel: Color32::from_rgb(0x1f, 0x1f, 0x23),
    text: Color32::from_rgb(0xf5, 0xf5, 0xf7),
    dim: Color32::from_rgb(0xb6, 0xb6, 0xbf),
    fill: Color32::from_rgb(0x3a, 0x3a, 0x3d),
    fill_more: Color32::from_rgb(0x4c, 0x4c, 0x50),
    edge: Color32::from_rgb(0x46, 0x46, 0x4b),
    switch: Color32::from_rgb(0x7b, 0x7b, 0x84),
    on: Color32::from_rgb(0x35, 0xb8, 0x6a),
    focus: Color32::from_rgb(0x7a, 0xb4, 0xff),
};

impl Colors {
    fn of(context: &egui::Context) -> &'static Self {
        match context.theme() {
            Theme::Light => &LIGHT,
            Theme::Dark => &DARK,
        }
    }
}

fn bold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("bold".into()))
}

fn add_fonts(context: &egui::Context) {
    context.set_fonts(egui::FontDefinitions::empty());
    for (name, family, weight) in [
        ("regular", FontFamily::Proportional, 450.0),
        ("bold", FontFamily::Name("bold".into()), 680.0),
        // Nothing uses it, but egui wants one.
        ("fixed", FontFamily::Monospace, 450.0),
    ] {
        let data = egui::FontData::from_static(include_bytes!("../fonts/atkinson.ttf"));
        let data = data.tweak(FontTweak {
            coords: VariationCoords::new([(b"wght", weight)]),
            ..Default::default()
        });
        let family = InsertFontFamily {
            family,
            priority: FontPriority::Highest,
        };
        context.add_font(FontInsert::new(name, data, vec![family]));
    }
}

fn dress(style: &mut egui::Style, colors: &Colors) {
    for font in style.text_styles.values_mut() {
        *font = FontId::proportional(15.0);
    }
    style.spacing.interact_size.y = 36.0;
    style.spacing.button_padding = vec2(12.0, 6.0);
    style.spacing.menu_margin = Margin::same(6);
    style.interaction.selectable_labels = false;
    let visuals = &mut style.visuals;
    visuals.override_text_color = Some(colors.text);
    visuals.window_fill = colors.panel;
    visuals.window_stroke = Stroke::new(1.0, colors.edge);
    visuals.menu_corner_radius = CornerRadius::same(14);
    visuals.selection.bg_fill = colors.fill_more;
    visuals.selection.stroke = Stroke::new(1.0, colors.text);
    let widgets = &mut visuals.widgets;
    for (widget, fill) in [
        (&mut widgets.inactive, colors.fill),
        (&mut widgets.hovered, colors.fill_more),
        (&mut widgets.active, colors.fill_more),
        (&mut widgets.open, colors.fill_more),
    ] {
        widget.bg_fill = fill;
        widget.weak_bg_fill = fill;
        widget.bg_stroke = Stroke::NONE;
        widget.fg_stroke = Stroke::new(1.5, colors.text);
        widget.corner_radius = CornerRadius::same(12);
        widget.expansion = 0.0;
    }
}

/// One line of the settings, with `content` from the left.
fn row<T>(ui: &mut Ui, height: f32, content: impl FnOnce(&mut Ui) -> T) -> T {
    let size = vec2(ui.available_width(), height);
    let layout = Layout::left_to_right(Align::Center);
    ui.allocate_ui_with_layout(size, layout, |ui| {
        ui.set_min_size(size);
        content(ui)
    })
    .inner
}

fn choice<T: Copy + PartialEq>(
    ui: &mut Ui,
    label: &str,
    chosen: &mut T,
    all: impl Iterator<Item = T>,
    name: impl Fn(T) -> String,
) {
    row(ui, 44.0, |ui| {
        ui.label(label);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let list = ComboBox::from_id_salt(label)
                .width(152.0)
                .height(460.0)
                .selected_text(name(*chosen))
                .show_ui(ui, |ui| {
                    for one in all {
                        ui.selectable_value(chosen, one, name(one));
                    }
                });
            ring(ui, &list.response, 12.0);
            list.response.widget_info(|| {
                let mut info = WidgetInfo::labeled(Role::ComboBox, true, label);
                info.current_text_value = Some(name(*chosen));
                info
            });
        });
    });
}

fn switch(ui: &mut Ui, label: &str, about: &str, is_on: &mut bool) {
    let colors = Colors::of(ui.ctx());
    row(ui, 48.0, |ui| {
        ui.vertical(|ui| {
            ui.add_space(4.0);
            ui.spacing_mut().item_spacing.y = 1.0;
            ui.label(label);
            ui.label(RichText::new(about).size(13.0).color(colors.dim));
        });
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let (area, mut response) = ui.allocate_exact_size(vec2(44.0, 26.0), Sense::click());
            if response.clicked() {
                *is_on = !*is_on;
                response.mark_changed();
            }
            response.widget_info(|| WidgetInfo::selected(Role::Switch, true, *is_on, label));
            let on = ui.ctx().animate_bool(response.id, *is_on);
            let color = colors.switch.lerp_to_gamma(colors.on, on);
            ui.painter().rect_filled(area, 13.0, color);
            let x = egui::lerp(area.left() + 13.0..=area.right() - 13.0, on);
            let knob = pos2(x, area.center().y);
            ui.painter().circle_filled(knob, 11.0, Color32::WHITE);
            ring(ui, &response, 13.0);
        });
    });
}

/// Shows where the keyboard is.
fn ring(ui: &Ui, response: &Response, radius: f32) {
    if response.has_focus() {
        let stroke = Stroke::new(2.0, Colors::of(ui.ctx()).focus);
        let area = response.rect.expand(3.0);
        let kind = egui::StrokeKind::Middle;
        ui.painter().rect_stroke(area, radius + 3.0, stroke, kind);
    }
}

fn close_button(ui: &mut Ui) -> Response {
    let colors = Colors::of(ui.ctx());
    let (area, response) = ui.allocate_exact_size(Vec2::splat(28.0), Sense::click());
    response.widget_info(|| WidgetInfo::labeled(Role::Button, true, "Close"));
    if response.hovered() {
        ui.painter().circle_filled(area.center(), 14.0, colors.fill);
    }
    let stroke = Stroke::new(1.5, colors.dim);
    for down in [-4.0, 4.0] {
        let arm = vec2(4.0, down);
        let line = [area.center() - arm, area.center() + arm];
        ui.painter().line_segment(line, stroke);
    }
    ring(ui, &response, 14.0);
    response
}

fn settings_button(ui: &mut Ui) -> Response {
    let colors = Colors::of(ui.ctx());
    let (area, response) = ui.allocate_exact_size(vec2(110.0, 36.0), Sense::click());
    response.widget_info(|| WidgetInfo::labeled(Role::Button, true, "Settings"));
    let shadow = Shadow {
        offset: [0, 6],
        blur: 24,
        spread: 0,
        color: Color32::from_black_alpha(60),
    };
    let fill = if response.hovered() {
        colors.fill
    } else {
        colors.panel
    };
    let painter = ui.painter();
    painter.add(shadow.as_shape(area, 18));
    let edge = Stroke::new(1.0, colors.edge);
    painter.rect(area, 18.0, fill, edge, egui::StrokeKind::Inside);
    let stroke = Stroke::new(1.5, colors.text);
    let middle = pos2(area.left() + 23.0, area.center().y);
    painter.add(Shape::closed_line(gear(middle), stroke));
    painter.circle_stroke(middle, 2.4, stroke);
    painter.text(
        pos2(area.left() + 40.0, area.center().y),
        Align2::LEFT_CENTER,
        "Settings",
        FontId::proportional(15.0),
        colors.text,
    );
    ring(ui, &response, 18.0);
    response
}

/// The outline of one with eight teeth.
fn gear(middle: Pos2) -> Vec<Pos2> {
    let tooth = [(-0.27, 5.7), (-0.17, 7.9), (0.17, 7.9), (0.27, 5.7)];
    (0..8)
        .flat_map(|number| {
            let turn = number as f32 * std::f32::consts::TAU / 8.0;
            tooth.map(|(angle, far)| middle + far * Vec2::angled(turn + angle))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_says_what_lowers_the_quality() {
        assert_eq!(describe(Limit::Nothing, false, true), "Full quality");
        assert_eq!(describe(Limit::Nothing, false, false), "Reduced color");
        assert_eq!(describe(Limit::Nothing, true, false), "Using less data");
        let limited = "Your speed limit is lowering the quality";
        assert_eq!(describe(Limit::Person, true, false), limited);
    }
}
