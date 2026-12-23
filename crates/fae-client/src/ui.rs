//! What everything that egui draws has in common: its look, and how it gets events.

use egui::epaint::text::{FontInsert, FontPriority, FontTweak, InsertFontFamily, VariationCoords};
use egui::{
    Align, Color32, CornerRadius, FontFamily, FontId, Layout, Margin, Response, Role, Sense,
    Stroke, Theme, Ui, Vec2, WidgetInfo, vec2,
};
use egui_winit::accesskit_winit;
use std::time::{Duration, Instant};
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, EventLoopProxy, OwnedDisplayHandle};
use winit::window::Window;

/// What a painter needs to draw it.
pub struct Layer {
    pub shapes: Vec<egui::ClippedPrimitive>,
    pub textures: egui::TexturesDelta,
    pub pixels_per_point: f32,
}

/// Everything that egui knows about one window.
pub struct Screen {
    pub context: egui::Context,
    state: egui_winit::State,
    /// Someone uses a screen reader, which has to know what is here.
    pub is_read: bool,
    /// When it wants to be drawn again.
    again: Option<Instant>,
}

impl Screen {
    /// `window` must not be visible yet.
    pub fn new<T: From<accesskit_winit::Event> + Send>(
        events: &ActiveEventLoop,
        display: &OwnedDisplayHandle,
        window: &Window,
        proxy: EventLoopProxy<T>,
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
            is_read: false,
            again: None,
        }
    }

    /// Returns whether to draw it again.
    pub fn hear(&mut self, window: &Window, event: &WindowEvent) -> bool {
        self.state.on_window_event(window, event).repaint
    }

    /// Forgets what it has heard, because nothing is there to use it.
    pub fn ignore(&mut self) {
        self.state.egui_input_mut().events.clear();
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

    /// What has happened since the last time, for drawing with `context`.
    pub fn start(&mut self, window: &Window) -> egui::RawInput {
        self.state.take_egui_input(window)
    }

    /// Does what egui wants after that.
    pub fn finish(&mut self, window: &Window, output: egui::FullOutput) -> Layer {
        let again = output.viewport_output.get(&egui::ViewportId::ROOT);
        let delay = again.map_or(Duration::MAX, |again| again.repaint_delay);
        // It says a very long time if it doesn't need to.
        self.again = Instant::now()
            .checked_add(delay)
            .filter(|_| delay < Duration::from_secs(3600));
        self.state
            .handle_platform_output(window, output.platform_output);
        Layer {
            shapes: self
                .context
                .tessellate(output.shapes, output.pixels_per_point),
            textures: output.textures_delta,
            pixels_per_point: output.pixels_per_point,
        }
    }

    /// Whether it is time to draw it again.
    pub fn is_due(&mut self) -> bool {
        let now = Instant::now();
        self.again.take_if(|time| *time <= now).is_some()
    }

    pub fn next(&self) -> Option<Instant> {
        self.again
    }
}

/// The same as in the browser.
pub struct Colors {
    pub panel: Color32,
    pub text: Color32,
    pub dim: Color32,
    pub fill: Color32,
    pub fill_more: Color32,
    pub edge: Color32,
    pub switch: Color32,
    pub on: Color32,
    pub focus: Color32,
    pub problem: Color32,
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
    problem: Color32::from_rgb(0xb4, 0x23, 0x18),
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
    problem: Color32::from_rgb(0xff, 0x9a, 0x8f),
};

impl Colors {
    pub fn of(context: &egui::Context) -> &'static Self {
        match context.theme() {
            Theme::Light => &LIGHT,
            Theme::Dark => &DARK,
        }
    }
}

pub fn bold(size: f32) -> FontId {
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
pub fn row<T>(ui: &mut Ui, height: f32, content: impl FnOnce(&mut Ui) -> T) -> T {
    let size = vec2(ui.available_width(), height);
    let layout = Layout::left_to_right(Align::Center);
    ui.allocate_ui_with_layout(size, layout, |ui| {
        ui.set_min_size(size);
        content(ui)
    })
    .inner
}

/// Shows where the keyboard is.
pub fn ring(ui: &Ui, response: &Response, radius: f32) {
    if response.has_focus() {
        let stroke = Stroke::new(2.0, Colors::of(ui.ctx()).focus);
        let area = response.rect.expand(3.0);
        let kind = egui::StrokeKind::Middle;
        ui.painter().rect_stroke(area, radius + 3.0, stroke, kind);
    }
}

/// A button that closes or removes something. If it isn't visible, the keyboard and screen
/// readers still find it.
pub fn cross(ui: &mut Ui, label: &str, is_visible: bool) -> Response {
    let colors = Colors::of(ui.ctx());
    let (area, response) = ui.allocate_exact_size(Vec2::splat(28.0), Sense::click());
    response.widget_info(|| WidgetInfo::labeled(Role::Button, true, label));
    if response.hovered() {
        ui.painter()
            .circle_filled(area.center(), 14.0, colors.fill_more);
    }
    if is_visible || response.has_focus() {
        let stroke = Stroke::new(1.5, colors.dim);
        for down in [-4.0, 4.0] {
            let arm = vec2(4.0, down);
            let line = [area.center() - arm, area.center() + arm];
            ui.painter().line_segment(line, stroke);
        }
    }
    ring(ui, &response, 14.0);
    response
}
