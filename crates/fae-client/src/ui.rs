//! What everything that egui draws has in common: its look, and how it gets events.

use crate::glass::Pane;
use egui::epaint::text::{
    FallbackRequest, FontInsert, FontPriority, FontProvider, FontTweak, InsertFontFamily,
    VariationCoords,
};
use egui::{
    Align, Align2, Color32, CornerRadius, EventFilter, FontFamily, FontId, Frame, LayerId, Layout,
    Margin, Order, Painter, Popup, Pos2, Rect, RectAlign, Response, Role, Sense, Shadow, Stroke,
    StrokeKind, Theme, Ui, Vec2, ViewportId, WidgetInfo, pos2, vec2,
};
use egui_system_font_provider::SystemFontProvider;
use egui_winit::accesskit_winit;
use fontique::{Collection, GenericFamily, QueryFamily, SourceCache};
use std::ops::RangeInclusive;
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, EventLoopProxy, OwnedDisplayHandle};
use winit::window::Window;

/// What a painter needs to draw it.
pub struct Layer {
    pub shapes: Vec<egui::ClippedPrimitive>,
    /// What is below them, over the desktop.
    pub panes: Vec<Pane>,
    pub textures: egui::TexturesDelta,
    pub pixels_per_point: f32,
}

/// Everything that egui knows about one window.
pub struct Screen {
    pub context: egui::Context,
    state: egui_winit::State,
    /// Which of the context's windows this is.
    id: ViewportId,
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
        context.options_mut(|options| {
            options.fallback_theme = Theme::Light;
            // A new shape of the panel needs one to find its width, and one for its place.
            options.max_passes = 3.try_into().expect("it isn't zero");
        });
        add_fonts(&context);
        context.style_mut_of(Theme::Light, |style| dress(style, &LIGHT));
        context.style_mut_of(Theme::Dark, |style| dress(style, &DARK));
        // Another window is really one, and not something in the first.
        context.set_embed_viewports(false);
        Self::with(context, ViewportId::ROOT, events, display, window, proxy)
    }

    /// For another window that shows the same images. While it is open, `keep_beside` has to run in each
    /// frame of this one.
    pub fn beside<T: From<accesskit_winit::Event> + Send>(
        &self,
        events: &ActiveEventLoop,
        display: &OwnedDisplayHandle,
        window: &Window,
        proxy: EventLoopProxy<T>,
    ) -> Self {
        let id = ViewportId::from_hash_of("beside");
        Self::with(self.context.clone(), id, events, display, window, proxy)
    }

    /// Otherwise egui forgets what it knows about the window beside this one.
    pub fn keep_beside(context: &egui::Context) {
        let id = ViewportId::from_hash_of("beside");
        context.show_viewport_deferred(id, egui::ViewportBuilder::default(), |_, _| {});
    }

    fn with<T: From<accesskit_winit::Event> + Send>(
        context: egui::Context,
        id: ViewportId,
        events: &ActiveEventLoop,
        display: &OwnedDisplayHandle,
        window: &Window,
        proxy: EventLoopProxy<T>,
    ) -> Self {
        let mut state = egui_winit::State::new(
            context.clone(),
            id,
            display,
            Some(window.scale_factor() as f32),
            window.theme(),
            None,
        );
        state.init_accesskit(events, window, proxy);
        Self {
            context,
            state,
            id,
            is_read: false,
            again: None,
        }
    }

    /// Returns whether to draw it again.
    pub fn hear(&mut self, window: &Window, event: &WindowEvent) -> bool {
        // egui says yes to this one too, and then it would never end.
        let is_drawing = *event == WindowEvent::RedrawRequested;
        self.state.on_window_event(window, event).repaint && !is_drawing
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
    pub fn finish(&mut self, window: &Window, mut output: egui::FullOutput) -> Layer {
        if let Some(update) = &mut output.platform_output.accesskit_update {
            // Otherwise the window has no name for screen readers. On Linux, winit can't say its title.
            let title = Some(window.title()).filter(|title| !title.is_empty());
            let title = title.unwrap_or_else(|| "Fae".into());
            let root = egui::accesskit_root_id().accesskit_id();
            for (_, node) in update.nodes.iter_mut().filter(|(id, _)| *id == root) {
                node.set_label(title.as_str());
            }
        }
        let again = output.viewport_output.get(&self.id);
        let delay = again.map_or(Duration::MAX, |again| again.repaint_delay);
        // It says a very long time if it doesn't need to.
        self.again = Instant::now()
            .checked_add(delay)
            .filter(|_| delay < Duration::from_secs(3600));
        let had_methods = self.state.allow_ime();
        self.state
            .handle_platform_output(window, output.platform_output);
        if had_methods && !self.state.allow_ime() {
            // The desktop needs input methods too.
            window.set_ime_allowed(true);
        }
        Layer {
            shapes: self
                .context
                .tessellate(output.shapes, output.pixels_per_point),
            panes: Vec::new(),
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

/// Those of the page for signing in, whatever the system's theme is.
pub const GREEN: Colors = Colors {
    panel: Color32::from_rgb(0x10, 0x23, 0x1b),
    text: Color32::WHITE,
    dim: Color32::from_rgb(0xbf, 0xd3, 0xc9),
    fill: Color32::from_rgb(0x1f, 0x3a, 0x2e),
    fill_more: Color32::from_rgb(0x2b, 0x4d, 0x3e),
    edge: Color32::from_rgb(0x6f, 0x96, 0x83),
    focus: Color32::from_rgb(0xdc, 0x9b, 0xea),
    ..DARK
};

impl Colors {
    /// Uses these in a window instead of the system's theme.
    pub fn wear(&'static self, context: &egui::Context) {
        context.data_mut(|data| data.insert_temp(egui::Id::NULL, self));
        context.all_styles_mut(|style| dress(style, self));
    }

    pub fn of(context: &egui::Context) -> &'static Self {
        if let Some(worn) = context.data(|data| data.get_temp(egui::Id::NULL)) {
            return worn;
        }
        match context.theme() {
            Theme::Light => &LIGHT,
            Theme::Dark => &DARK,
        }
    }
}

/// Everyone has one of these, by their number. The browser has the same.
pub const PEOPLE: [u32; 8] = [
    0xc2185b, 0x1565c0, 0xb35900, 0x1b7f5c, 0x7b3fc4, 0x8a6d00, 0x007a8a, 0xc0392b,
];

pub fn color_of(person: u64) -> u32 {
    PEOPLE[(person % PEOPLE.len() as u64) as usize]
}

pub fn opaque(color: u32) -> Color32 {
    let [_, r, g, b] = color.to_be_bytes();
    Color32::from_rgb(r, g, b)
}

pub fn bold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("bold".into()))
}

/// For what isn't shown in a window.
pub fn plain_context() -> egui::Context {
    let context = egui::Context::default();
    add_fonts(&context);
    context
}

fn add_fonts(context: &egui::Context) {
    context.set_fonts(egui::FontDefinitions::empty());
    let text = include_bytes!("../fonts/atkinson.ttf").as_slice();
    let code = include_bytes!("../fonts/atkinson-mono.ttf").as_slice();
    for (name, family, font, weight) in [
        ("regular", FontFamily::Proportional, text, 450.0),
        ("bold", FontFamily::Name("bold".into()), text, 680.0),
        ("code", FontFamily::Monospace, code, 450.0),
        (
            "code-bold",
            FontFamily::Name("code-bold".into()),
            code,
            680.0,
        ),
    ] {
        let data = egui::FontData::from_static(font);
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
    context.add_font_provider(Arc::new(Emoji::default()));
    // For other scripts.
    context.add_font_provider(Arc::new(SystemFontProvider::new()));
}

/// Takes a key from what has happened. egui's own way also finds it with Shift.
pub fn pressed(ui: &Ui, wanted: egui::Key) -> bool {
    let is_wanted = |event: &egui::Event| {
        matches!(event, egui::Event::Key { key, pressed: true, modifiers, .. }
            if *key == wanted && modifiers.is_none())
    };
    ui.input_mut(|input| {
        let place = input.events.iter().position(is_wanted);
        place.map(|place| input.events.remove(place)).is_some()
    })
}

/// Finds the system's font for emoji. Many others have some too, but without color.
#[derive(Default)]
struct Emoji(OnceLock<Option<egui::FontData>>);

impl FontProvider for Emoji {
    fn font_for(&self, request: &FallbackRequest) -> Option<FontInsert> {
        const FIRST: char = '\u{2600}';
        if request.cluster.chars().next()? < FIRST {
            return None;
        }
        let font = self.0.get_or_init(|| {
            let mut fonts = Collection::new(Default::default());
            let mut files = SourceCache::new(Default::default());
            let mut query = fonts.query(&mut files);
            query.set_families([QueryFamily::Generic(GenericFamily::Emoji)]);
            let font = query.first_available_font()?;
            let (bytes, _) = font.blob.into_raw_parts();
            Some(egui::FontData::from_blob(bytes, font.index))
        });
        let family = InsertFontFamily {
            family: request.family.clone(),
            priority: FontPriority::Lowest,
        };
        Some(FontInsert::new("emoji", font.clone()?, vec![family]))
    }
}

fn dress(style: &mut egui::Style, colors: &Colors) {
    // Otherwise longer lists of choices would scroll.
    style.spacing.default_area_size.y = 480.0;
    for font in style.text_styles.values_mut() {
        font.size = 15.0;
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
    visuals.text_cursor.stroke = Stroke::new(1.5, colors.text);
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
        let kind = StrokeKind::Middle;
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

/// Another one beside a cross, and as quiet.
pub fn small_button(ui: &mut Ui, icon: Icon, label: &str) -> Response {
    let color = Colors::of(ui.ctx()).dim;
    round(ui, icon, label, (28.0, 13.0), (None, color))
}

/// What floats over the desktop.
pub fn card(colors: &Colors, radius: u8) -> Frame {
    Frame::new()
        .fill(colors.panel)
        .corner_radius(radius)
        .stroke(Stroke::new(1.0, colors.edge))
        .shadow(Shadow {
            offset: [0, if radius < 20 { 6 } else { 12 }],
            // One that is wider than what is round leaves thin lines around small cards.
            blur: radius.min(20) * 2 - 8 * u8::from(radius < 20),
            spread: 0,
            color: Color32::from_black_alpha(56),
        })
}

/// A button as wide as its text, or as wide as this.
pub fn button(ui: &mut Ui, text: &str, is_main: bool, size: Vec2) -> Response {
    let colors = Colors::of(ui.ctx());
    let (fill, letters) = if is_main {
        (colors.text, colors.panel)
    } else {
        (colors.fill, colors.text)
    };
    filled_button(ui, text, fill, letters, size)
}

/// For what can't be undone.
pub fn danger_button(ui: &mut Ui, text: &str, size: Vec2) -> Response {
    let colors = Colors::of(ui.ctx());
    filled_button(ui, text, colors.problem, colors.panel, size)
}

fn filled_button(ui: &mut Ui, text: &str, fill: Color32, letters: Color32, size: Vec2) -> Response {
    let text_size = if size.y < 32.0 { 14.0 } else { 15.0 };
    let galley = (ui.painter()).layout_no_wrap(text.to_owned(), bold(text_size), letters);
    let size = vec2(size.x.max(galley.size().x + 28.0), size.y);
    let (area, response) = ui.allocate_exact_size(size, Sense::click());
    response.widget_info(|| WidgetInfo::labeled(Role::Button, true, text));
    let fill = if response.hovered() {
        fill.lerp_to_gamma(letters, 0.12)
    } else {
        fill
    };
    let radius = size.y / 2.0;
    ui.painter().rect_filled(area, radius, fill);
    let place = area.center() - galley.size() / 2.0;
    ui.painter().galley(place, galley, letters);
    ring(ui, &response, radius);
    response
}

/// Something to choose in a menu. `is_current` is for menus in which one always is chosen.
pub fn menu_item(ui: &mut Ui, icon: Icon, label: &str, is_current: Option<bool>) -> Response {
    let colors = Colors::of(ui.ctx());
    let (area, response) = ui.allocate_exact_size(vec2(180.0, 32.0), Sense::click());
    response.widget_info(|| match is_current {
        Some(is_current) => WidgetInfo::selected(Role::MenuItemRadio, true, is_current, label),
        None => WidgetInfo::labeled(Role::MenuItem, true, label),
    });
    if response.hovered() || is_current == Some(true) {
        let fill = if response.hovered() {
            colors.fill_more
        } else {
            colors.fill
        };
        ui.painter().rect_filled(area, 8.0, fill);
    }
    let middle = area.left_center() + vec2(20.0, 0.0);
    let stroke = Stroke::new(1.4, colors.text);
    icon.paint(ui.painter(), middle, 18.0, stroke);
    let start = area.left_center() + vec2(38.0, 0.0);
    let font = FontId::proportional(15.0);
    (ui.painter()).text(start, Align2::LEFT_CENTER, label, font, colors.text);
    ring(ui, &response, 8.0);
    response
}

/// Opens below this button.
pub fn menu(button: &Response) -> Popup<'_> {
    let colors = Colors::of(&button.ctx);
    Popup::menu(button)
        // The buttons that have one are at the right edge of what they are in.
        .align(RectAlign::BOTTOM_END)
        .gap(6.0)
        .frame(card(colors, 14).inner_margin(6))
}

/// Finishes a list to choose from.
pub fn list(ui: &Ui, response: &Response, label: &str, chosen: &str) {
    // A press and a release in one frame would open it behind its window, and the next click would
    // go to what is there.
    let opened = LayerId::new(Order::Foreground, response.id.with("popup"));
    if ui.layer_id().order == opened.order {
        ui.ctx().set_sublayer(ui.layer_id(), opened);
    }
    ring(ui, response, 12.0);
    response.widget_info(|| {
        let mut info = WidgetInfo::labeled(Role::ComboBox, true, label);
        info.current_text_value = Some(chosen.into());
        info
    });
}

pub fn field(ui: &mut Ui, text: &mut String, hint: &str, is_secret: bool) -> Response {
    let colors = Colors::of(ui.ctx());
    let frame = Frame::new()
        .fill(colors.fill)
        .corner_radius(12)
        .inner_margin(Margin::symmetric(14, 11));
    let shown = frame.show(ui, |ui| {
        // Otherwise it is higher than its text, which would be at the top.
        ui.spacing_mut().interact_size.y = 0.0;
        let edit = egui::TextEdit::singleline(text)
            .password(is_secret)
            .hint_text(egui::RichText::new(hint).color(colors.dim))
            .frame(Frame::NONE)
            .desired_width(f32::INFINITY);
        ui.add(edit)
    });
    let field = shown.inner;
    name_field(&field, if is_secret { "" } else { text.as_str() }, hint);
    if field.has_focus() {
        let area = shown.response.rect;
        let stroke = Stroke::new(2.0, colors.focus);
        let kind = StrokeKind::Inside;
        ui.painter().rect_stroke(area, 12.0, stroke, kind);
    }
    field
}

/// Tells screen readers what to write there. The hint is gone when there is text.
pub fn name_field(field: &Response, text: &str, name: &str) {
    field.widget_info(|| {
        let mut info = WidgetInfo::text_edit(true, text, text, name);
        info.label = Some(name.to_owned());
        info
    });
}

pub fn toggle(ui: &mut Ui, label: &str, is_on: &mut bool) {
    let colors = Colors::of(ui.ctx());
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
}

/// From left to right, in steps. The arrow keys move it too.
pub fn slider(
    ui: &mut Ui,
    label: &str,
    width: f32,
    value: &mut f32,
    range: RangeInclusive<f32>,
    step: f32,
) {
    const KNOB: f32 = 9.0;
    let colors = Colors::of(ui.ctx());
    let (area, response) = ui.allocate_exact_size(vec2(width, 28.0), Sense::click_and_drag());
    let track = area.x_range().shrink(KNOB);
    if let Some(place) = response.interact_pointer_pos() {
        *value = egui::remap_clamp(place.x, track, range.clone());
    }
    if response.has_focus() {
        let arrows = EventFilter {
            horizontal_arrows: true,
            ..Default::default()
        };
        ui.memory_mut(|memory| memory.set_focus_lock_filter(response.id, arrows));
        let keys = [(egui::Key::ArrowLeft, -step), (egui::Key::ArrowRight, step)];
        for (key, by) in keys {
            if pressed(ui, key) {
                *value += by;
            }
        }
    }
    *value = ((*value / step).round() * step).clamp(*range.start(), *range.end());
    response.widget_info(|| WidgetInfo::slider(true, f64::from(*value), label));
    let middle = area.center().y;
    let knob = pos2(egui::remap(*value, range, track), middle);
    let line =
        |from: f32, to: f32| Rect::from_min_max(pos2(from, middle - 3.0), pos2(to, middle + 3.0));
    let painter = ui.painter();
    painter.rect_filled(line(area.left(), area.right()), 3.0, colors.fill_more);
    painter.rect_filled(line(area.left(), knob.x), 3.0, colors.on);
    painter.circle_filled(knob, KNOB, colors.on);
    ring(ui, &response, 13.0);
}

/// Someone, as others see them.
#[derive(Clone, Copy)]
pub struct Face<'a> {
    pub number: u64,
    pub name: &'a str,
    pub picture: Option<&'a egui::TextureHandle>,
    /// Not a person, and nobody should need a color to see that.
    pub is_agent: bool,
}

impl Face<'_> {
    /// Their picture, or their initials.
    pub fn paint(&self, painter: &Painter, area: Rect) {
        let share = if self.is_agent { 0.28 } else { 0.5 };
        let radius = area.width() * share;
        if let Some(picture) = self.picture {
            let all = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
            let shape = egui::epaint::RectShape::filled(area, radius, Color32::WHITE);
            painter.add(shape.with_texture(picture.id(), all));
            return;
        }
        painter.rect_filled(area, radius, opaque(color_of(self.number)));
        let font = bold(area.width() * 0.38);
        let middle = Align2::CENTER_CENTER;
        painter.text(
            area.center(),
            middle,
            initials(self.name),
            font,
            Color32::WHITE,
        );
    }
}

/// The first letters of the first name and the last.
fn initials(name: &str) -> String {
    let is_between = |letter: char| letter.is_whitespace() || ".-_@".contains(letter);
    let mut words = name.split(is_between).filter(|word| !word.is_empty());
    let first = words.next();
    let picked = first.into_iter().chain(words.next_back());
    let letters = picked.filter_map(|word| word.chars().next());
    letters.flat_map(char::to_uppercase).collect()
}

/// The outline of a telephone's handset.
const PHONE: [(f32, f32); 39] = [
    (4.2, 3.2),
    (6.3, 2.5),
    (6.8, 2.5),
    (7.2, 2.7),
    (7.5, 3.1),
    (8.6, 5.8),
    (8.7, 6.2),
    (8.5, 6.6),
    (8.3, 6.9),
    (7.1, 8.0),
    (7.6, 9.1),
    (8.3, 10.0),
    (9.1, 10.9),
    (10.0, 11.7),
    (10.9, 12.4),
    (12.0, 12.9),
    (13.1, 11.7),
    (13.4, 11.5),
    (13.8, 11.3),
    (14.2, 11.4),
    (16.9, 12.5),
    (17.3, 12.8),
    (17.5, 13.2),
    (17.5, 13.7),
    (16.8, 15.8),
    (16.4, 16.4),
    (15.8, 16.8),
    (15.1, 16.9),
    (12.8, 16.4),
    (10.6, 15.6),
    (8.7, 14.5),
    (7.0, 13.0),
    (5.5, 11.3),
    (4.4, 9.4),
    (3.6, 7.2),
    (3.1, 4.9),
    (3.2, 4.2),
    (3.6, 3.6),
    (4.2, 3.2),
];

#[derive(Clone, Copy)]
pub enum Icon {
    Gear,
    Connection,
    React,
    Reply,
    Edit,
    Delete,
    Add,
    Send,
    Marker,
    Arrow,
    Rectangle,
    Oval,
    Text,
    Eraser,
    Light,
    Undo,
    Save,
    Board,
    Chat,
    Folder,
    File,
    Microphone,
    MicrophoneOff,
    Camera,
    CameraOff,
    Card,
    CardOff,
    Key,
    KeyOff,
    Phone,
    HangUp,
    /// A mark for something that goes on now.
    Record,
    Recording,
    Past,
    Play,
    Pause,
    Search,
    Clipboard,
    Clock,
    Cross,
    Check,
    Server,
    Computer,
    Monitor,
    /// Something larger and something smaller.
    Devices,
    Mouse,
    Sound,
    DockLeft,
    DockRight,
    DockBottom,
    Window,
}

impl Icon {
    /// Twenty units wide.
    pub fn paint(self, painter: &Painter, middle: Pos2, size: f32, stroke: Stroke) {
        let scale = size / 20.0;
        let at = |x: f32, y: f32| middle + scale * vec2(x - 10.0, y - 10.0);
        let line = |points: &[(f32, f32)]| {
            let points = points.iter().map(|&(x, y)| at(x, y)).collect();
            painter.line(points, stroke);
        };
        // From one angle to another, in parts of a full turn.
        let arc = |x: f32, y: f32, radius: f32, from: f32, to: f32| {
            let points = (0..=12).map(|step| {
                let turn = egui::lerp(from..=to, step as f32 / 12.0) * std::f32::consts::TAU;
                at(x, y) + scale * radius * Vec2::angled(turn)
            });
            painter.line(points.collect(), stroke);
        };
        let rectangle = |from: (f32, f32), to: (f32, f32), radius: f32| {
            let area = Rect::from_min_max(at(from.0, from.1), at(to.0, to.1));
            let kind = StrokeKind::Middle;
            painter.rect_stroke(area, radius * scale, stroke, kind);
        };
        match self {
            Self::Gear => {
                let tooth = [(-0.27, 5.7), (-0.17, 7.9), (0.17, 7.9), (0.27, 5.7)];
                let points = (0..8).flat_map(|number| {
                    let turn = number as f32 * std::f32::consts::TAU / 8.0;
                    tooth.map(|(angle, far)| middle + scale * far * Vec2::angled(turn + angle))
                });
                let outline = egui::Shape::closed_line(points.collect(), stroke);
                painter.add(outline);
                painter.circle_stroke(middle, 2.4 * scale, stroke);
            }
            Self::Connection => {
                for radius in [4.0, 8.0, 12.0] {
                    arc(10.0, 15.0, radius, 0.625, 0.875);
                }
                painter.circle_filled(at(10.0, 15.0), 1.2 * scale, stroke.color);
            }
            Self::React => {
                painter.circle_stroke(middle, 7.5 * scale, stroke);
                arc(10.0, 10.4, 3.4, 0.07, 0.43);
                for x in [7.5, 12.5] {
                    painter.circle_filled(at(x, 8.0), 1.1 * scale, stroke.color);
                }
            }
            Self::Camera | Self::CameraOff => {
                rectangle((2.5, 5.5), (12.5, 14.5), 2.0);
                line(&[(12.5, 9.0), (17.5, 6.0), (17.5, 14.0), (12.5, 11.0)]);
                if matches!(self, Self::CameraOff) {
                    line(&[(3.5, 3.5), (16.5, 16.5)]);
                }
            }
            Self::Card | Self::CardOff => {
                rectangle((2.5, 4.5), (17.5, 15.5), 2.0);
                rectangle((5.5, 8.0), (9.5, 11.5), 0.8);
                if matches!(self, Self::CardOff) {
                    line(&[(3.5, 2.5), (16.5, 17.5)]);
                }
            }
            Self::Key | Self::KeyOff => {
                arc(6.0, 10.0, 3.5, 0.0, 1.0);
                line(&[(9.5, 10.0), (17.5, 10.0), (17.5, 13.0)]);
                line(&[(14.0, 10.0), (14.0, 12.5)]);
                if matches!(self, Self::KeyOff) {
                    line(&[(3.5, 3.0), (16.5, 17.0)]);
                }
            }
            Self::Microphone | Self::MicrophoneOff => {
                rectangle((7.5, 2.5), (12.5, 12.0), 2.5);
                arc(10.0, 9.5, 5.5, 0.0, 0.5);
                line(&[(10.0, 15.0), (10.0, 17.5)]);
                if matches!(self, Self::MicrophoneOff) {
                    line(&[(3.5, 3.5), (16.5, 16.5)]);
                }
            }
            Self::Phone => line(&PHONE),
            Self::HangUp => {
                // It lies flat, with both ends down.
                let turn = egui::emath::Rot2::from_angle(0.75 * std::f32::consts::PI);
                let points = PHONE.map(|(x, y)| middle + turn * (at(x, y) - middle));
                painter.line(points.to_vec(), stroke);
            }
            Self::Record => {
                painter.circle_filled(middle, 4.5 * scale, stroke.color);
            }
            Self::Recording => {
                painter.circle_stroke(middle, 7.0 * scale, stroke);
                painter.circle_filled(middle, 3.5 * scale, stroke.color);
            }
            Self::Past => {
                arc(10.0, 10.0, 7.0, 0.55, 1.4);
                line(&[(3.5, 3.5), (3.5, 7.5), (7.5, 7.5)]);
                line(&[(10.0, 6.5), (10.0, 10.0), (12.5, 12.0)]);
            }
            Self::Play => {
                let points = [(6.5, 4.0), (16.0, 10.0), (6.5, 16.0)].map(|(x, y)| at(x, y));
                painter.add(egui::Shape::convex_polygon(
                    points.to_vec(),
                    stroke.color,
                    stroke,
                ));
            }
            Self::Pause => {
                let stroke = Stroke::new(2.5 * scale, stroke.color);
                for x in [6.5, 13.5] {
                    painter.line_segment([at(x, 4.5), at(x, 15.5)], stroke);
                }
            }
            Self::Reply => {
                line(&[(8.0, 5.0), (3.5, 9.5), (8.0, 14.0)]);
                line(&[(4.0, 9.5), (11.5, 9.5)]);
                arc(11.5, 14.5, 5.0, -0.25, 0.0);
                line(&[(16.5, 14.5), (16.5, 16.0)]);
            }
            Self::Edit => {
                let outline = [
                    (3.5, 16.5),
                    (4.4, 12.9),
                    (13.6, 3.7),
                    (15.9, 3.7),
                    (16.3, 4.1),
                    (16.3, 6.4),
                    (7.1, 15.6),
                    (3.5, 16.5),
                ];
                line(&outline);
            }
            Self::Delete => {
                line(&[(4.0, 6.0), (16.0, 6.0)]);
                line(&[(8.0, 6.0), (8.0, 4.0), (12.0, 4.0), (12.0, 6.0)]);
                line(&[(5.5, 6.0), (6.2, 16.5), (13.8, 16.5), (14.5, 6.0)]);
            }
            Self::Add => {
                line(&[(10.0, 4.0), (10.0, 16.0)]);
                line(&[(4.0, 10.0), (16.0, 10.0)]);
            }
            Self::Send => {
                line(&[(10.0, 16.0), (10.0, 4.5)]);
                line(&[(5.0, 9.0), (10.0, 4.0), (15.0, 9.0)]);
            }
            Self::Marker => {
                let tip = [
                    (6.0, 9.5),
                    (12.6, 3.5),
                    (16.6, 7.5),
                    (10.6, 13.5),
                    (7.8, 13.5),
                ];
                line(&tip);
                line(&[(6.0, 9.5), (6.0, 12.3), (7.8, 13.5)]);
                line(&[(6.3, 13.0), (4.5, 15.2), (7.4, 15.2)]);
                let below = Stroke::new(2.5 * scale, stroke.color.gamma_multiply(0.5));
                painter.line_segment([at(3.0, 18.0), at(17.0, 18.0)], below);
            }
            Self::Arrow => {
                line(&[(4.0, 16.0), (16.0, 4.0)]);
                line(&[(8.0, 4.0), (16.0, 4.0), (16.0, 12.0)]);
            }
            Self::Rectangle => rectangle((3.0, 4.5), (17.0, 15.5), 1.5),
            Self::Oval => {
                let size = scale * vec2(7.5, 5.8);
                painter.add(egui::Shape::ellipse_stroke(middle, size, stroke));
            }
            Self::Text => {
                line(&[(4.0, 6.0), (4.0, 4.0), (16.0, 4.0), (16.0, 6.0)]);
                line(&[(10.0, 4.0), (10.0, 16.5)]);
                line(&[(7.5, 16.5), (12.5, 16.5)]);
            }
            Self::Eraser => {
                let body = [
                    (7.5, 16.5),
                    (2.7, 11.1),
                    (11.1, 2.7),
                    (17.0, 8.6),
                    (9.1, 16.5),
                ];
                line(&body);
                line(&[(6.8, 6.8), (13.0, 12.8)]);
                line(&[(7.5, 16.5), (16.5, 16.5)]);
            }
            Self::Light => {
                painter.circle_filled(middle, 3.2 * scale, stroke.color);
                for number in 0..8 {
                    let way = Vec2::angled(number as f32 * std::f32::consts::TAU / 8.0);
                    let ray = [middle + 6.0 * scale * way, middle + 8.0 * scale * way];
                    painter.line_segment(ray, stroke);
                }
            }
            Self::Undo => {
                line(&[(7.0, 4.0), (3.5, 7.5), (7.0, 11.0)]);
                line(&[(3.5, 7.5), (11.5, 7.5)]);
                arc(11.5, 12.5, 5.0, -0.25, 0.25);
                line(&[(11.5, 17.5), (8.0, 17.5)]);
            }
            Self::Save => {
                line(&[(10.0, 3.0), (10.0, 12.5)]);
                line(&[(6.0, 9.0), (10.0, 13.0), (14.0, 9.0)]);
                line(&[(4.0, 16.5), (16.0, 16.5)]);
            }
            Self::Board => {
                rectangle((2.5, 3.5), (17.5, 14.0), 1.5);
                line(&[(7.0, 17.0), (8.0, 14.0)]);
                line(&[(13.0, 17.0), (12.0, 14.0)]);
                arc(8.0, 10.4, 2.0, 0.5, 1.0);
                arc(12.0, 7.2, 2.0, 0.5, 0.0);
            }
            Self::Folder => {
                let outline = [
                    (2.5, 5.0),
                    (3.5, 4.0),
                    (7.6, 4.0),
                    (9.5, 6.0),
                    (16.5, 6.0),
                    (17.5, 7.0),
                    (17.5, 15.0),
                    (16.5, 16.0),
                    (3.5, 16.0),
                    (2.5, 15.0),
                    (2.5, 5.0),
                ];
                line(&outline);
            }
            Self::File => {
                let outline = [
                    (11.5, 2.5),
                    (5.5, 2.5),
                    (4.5, 3.5),
                    (4.5, 16.5),
                    (5.5, 17.5),
                    (14.5, 17.5),
                    (15.5, 16.5),
                    (15.5, 6.5),
                    (11.5, 2.5),
                    (11.5, 6.5),
                    (15.5, 6.5),
                ];
                line(&outline);
            }
            Self::Clipboard => {
                let sheet = [
                    (7.5, 4.0),
                    (5.0, 4.0),
                    (4.5, 4.5),
                    (4.5, 16.5),
                    (5.0, 17.0),
                    (15.0, 17.0),
                    (15.5, 16.5),
                    (15.5, 4.5),
                    (15.0, 4.0),
                    (12.5, 4.0),
                ];
                line(&sheet);
                rectangle((7.5, 2.5), (12.5, 5.5), 1.0);
            }
            Self::Clock => {
                painter.circle_stroke(middle, 6.5 * scale, stroke);
                line(&[(10.0, 6.5), (10.0, 10.0), (12.5, 11.5)]);
            }
            Self::Cross => {
                line(&[(5.0, 5.0), (15.0, 15.0)]);
                line(&[(15.0, 5.0), (5.0, 15.0)]);
            }
            Self::Check => line(&[(4.0, 10.5), (8.0, 14.5), (16.0, 5.5)]),
            Self::Server => {
                for top in [3.0, 11.0] {
                    rectangle((2.5, top), (17.5, top + 6.0), 1.7);
                    painter.circle_filled(at(6.0, top + 3.0), scale, stroke.color);
                    line(&[(9.5, top + 3.0), (14.5, top + 3.0)]);
                }
            }
            Self::Computer => {
                rectangle((3.5, 3.5), (16.5, 13.0), 1.5);
                line(&[(1.5, 16.0), (18.5, 16.0)]);
            }
            Self::Monitor => {
                rectangle((2.5, 3.5), (17.5, 13.5), 1.5);
                line(&[(10.0, 13.5), (10.0, 17.0)]);
                line(&[(7.0, 17.0), (13.0, 17.0)]);
            }
            Self::Devices => {
                line(&[
                    (10.5, 11.0),
                    (2.5, 11.0),
                    (2.5, 3.0),
                    (13.0, 3.0),
                    (13.0, 6.0),
                ]);
                line(&[(5.0, 14.0), (9.5, 14.0)]);
                rectangle((12.0, 8.0), (17.5, 17.0), 1.5);
            }
            Self::Mouse => {
                rectangle((5.5, 2.5), (14.5, 17.5), 4.5);
                line(&[(10.0, 5.5), (10.0, 8.5)]);
            }
            Self::Sound => {
                line(&[
                    (3.0, 8.0),
                    (3.0, 12.0),
                    (6.0, 12.0),
                    (10.0, 15.5),
                    (10.0, 4.5),
                    (6.0, 8.0),
                    (3.0, 8.0),
                ]);
                arc(10.0, 10.0, 4.0, -0.12, 0.12);
                arc(10.0, 10.0, 7.5, -0.12, 0.12);
            }
            Self::Search => {
                painter.circle_stroke(at(8.5, 8.5), 5.5 * scale, stroke);
                line(&[(12.5, 12.5), (17.0, 17.0)]);
            }
            Self::DockLeft | Self::DockRight | Self::DockBottom => {
                rectangle((2.5, 3.5), (17.5, 16.5), 2.0);
                let (from, to) = match self {
                    Self::DockLeft => (at(4.5, 5.5), at(8.0, 14.5)),
                    Self::DockRight => (at(12.0, 5.5), at(15.5, 14.5)),
                    _ => (at(4.5, 11.5), at(15.5, 14.5)),
                };
                painter.rect_filled(Rect::from_min_max(from, to), scale, stroke.color);
            }
            Self::Window => {
                line(&[
                    (10.0, 5.0),
                    (4.5, 5.0),
                    (3.5, 6.0),
                    (3.5, 15.5),
                    (4.5, 16.5),
                ]);
                line(&[(4.5, 16.5), (14.0, 16.5), (15.0, 15.5), (15.0, 10.0)]);
                line(&[(12.5, 3.0), (17.0, 3.0), (17.0, 7.5)]);
                line(&[(17.0, 3.0), (10.0, 10.0)]);
            }
            Self::Chat => {
                rectangle((2.5, 3.5), (17.5, 14.0), 2.5);
                let tail = [at(6.0, 14.0), at(6.0, 17.0), at(9.5, 14.0)];
                painter.line(tail.to_vec(), stroke);
            }
        }
    }
}

/// A round button with only an icon.
pub fn icon_button(ui: &mut Ui, icon: Icon, label: &str, size: f32) -> Response {
    let colors = Colors::of(ui.ctx());
    round(ui, icon, label, (size, 18.0), (None, colors.dim))
}

/// For what most people want to do there.
pub fn main_icon_button(ui: &mut Ui, icon: Icon, label: &str, size: f32) -> Response {
    let colors = Colors::of(ui.ctx());
    round(
        ui,
        icon,
        label,
        (size, 18.0),
        (Some(colors.text), colors.panel),
    )
}

fn round(
    ui: &mut Ui,
    icon: Icon,
    label: &str,
    (size, of_icon): (f32, f32),
    (fill, color): (Option<Color32>, Color32),
) -> Response {
    let (area, response) = ui.allocate_exact_size(Vec2::splat(size), Sense::click());
    response.widget_info(|| WidgetInfo::labeled(Role::Button, true, label));
    let hovered = response.hovered().then_some(Colors::of(ui.ctx()).fill_more);
    if let Some(fill) = fill.or(hovered) {
        (ui.painter()).circle_filled(area.center(), size / 2.0, fill);
    }
    let stroke = Stroke::new(1.4, color);
    icon.paint(ui.painter(), area.center(), of_icon, stroke);
    ring(ui, &response, size / 2.0);
    response.on_hover_text(label)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn initials_come_from_the_first_name_and_the_last() {
        assert_eq!(initials("zoë van der Müller"), "ZM");
        assert_eq!(initials("tester"), "T");
        assert_eq!(initials("kim.lee@example"), "KE");
        assert_eq!(initials(""), "");
    }

    #[test]
    fn a_list_opens_above_its_window_however_quick_the_click_is() {
        let context = egui::Context::default();
        let mut time = 0.0;
        // Shows a window with a list. Returns where both are.
        let mut show = |events: Vec<egui::Event>| {
            time += 1.0;
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(800.0, 600.0))),
                time: Some(time),
                events,
                ..Default::default()
            };
            let mut found = None;
            let mut output = |ui: &mut Ui| {
                egui::Modal::new(egui::Id::unique("window")).show(ui.ctx(), |ui| {
                    ui.set_min_size(vec2(400.0, 300.0));
                    let shown = egui::ComboBox::from_id_salt("list")
                        .show_ui(ui, |ui| ui.label("One").rect.center());
                    list(ui, &shown.response, "List", "One");
                    found = Some((shown.response.rect.center(), shown.inner));
                });
            };
            context.run_ui(input, &mut output).textures_delta.clear();
            found.unwrap()
        };
        let click = |pos: Pos2| {
            let press = |pressed| egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: Default::default(),
            };
            vec![egui::Event::PointerMoved(pos), press(true), press(false)]
        };
        show(vec![]);
        let (button, _) = show(vec![]);
        // Open it, close it with a click beside it, and open it again.
        for pos in [button, button + vec2(0.0, 200.0), button] {
            show(click(pos));
            show(vec![]);
        }
        let choice = show(vec![]).1.expect("the list is open");
        let on_top = context.layer_id_at(choice).unwrap();
        assert_ne!(on_top.id, egui::Id::unique("window"));
    }
}
