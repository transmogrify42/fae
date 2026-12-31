//! The settings, drawn over the desktop.

use crate::another_device::AnotherDevice;
use crate::clipboard_settings::ClipboardSettings;
use crate::connecting::Connecting;
use crate::numbers::{Metric, Metrics, Numbers};
use crate::recordings::Recordings;
use crate::strip::Strip;
use crate::ui::{self, Colors, Icon, bold, button, card, cross, ring, row, toggle};
use egui::{
    Align, Align2, Color32, ComboBox, CornerRadius, FontId, Frame, Id, Layout, Margin, Modal, Rect,
    RichText, Role, ScrollArea, Sense, Stroke, Ui, Vec2, WidgetInfo, pos2, vec2,
};
use fae_load::Load;
use fae_protocol::{Limit, Look, Quality};
use std::time::{Duration, Instant};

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

/// How often to look how the picture arrives, while someone sees it.
const LOOK: Duration = Duration::from_secs(1);

const FULL_SCREEN_KEYS: &str = if cfg!(target_os = "macos") {
    "Control-Command-F"
} else {
    "Ctrl+Alt+Enter"
};
const ONE_MONITOR_KEYS: &str = if cfg!(target_os = "macos") {
    "Control-Shift-Command-F"
} else {
    "Ctrl+Alt+Shift+Enter"
};

/// How wide the names of the pages are, and what is on one.
const SIDE: f32 = 184.0;
const CONTENT: f32 = 384.0;
/// The same for most pages, so that nothing jumps. Only a list of recordings and the clipboard need
/// more.
const HEIGHT: f32 = 364.0;
const WITH_LIST: f32 = 540.0;
/// The space inside, and around the window.
const INSIDE: f32 = 24.0;
const AROUND: f32 = 16.0;
/// How wide the name of a page and its icon need to be. In small windows, only the name fits.
const WITH_ICON: f32 = 124.0;
/// How far the bar for scrolling is outside of what scrolls.
const BESIDE: f32 = 14.0;
const RADIUS: u8 = 28;

/// What this person has chosen.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Choices {
    /// None follows the window.
    pub size: Option<(u16, u16)>,
    /// Without a size, the desktop gets all of the window's pixels, also where the system draws
    /// everything larger. The desktop's own settings can then make its text as large as before.
    pub all_pixels: bool,
    /// In kilobits per second. Zero for none.
    pub limit: u32,
    pub less_data: bool,
    /// Keeps the frame rate and the like in view.
    pub shows_numbers: bool,
    pub metrics: Metrics,
    pub scrolling: Scrolling,
    /// Doesn't want to hear the desktop.
    pub is_muted: bool,
    pub full_screen: bool,
    /// Leaves the other monitors to this computer. Otherwise, full screen covers all of them.
    pub one_monitor: bool,
    pub place: Place,
    pub chat: ChatPlace,
    /// How far the panel is from the middle, from -1 at the left to 1 at the right.
    pub side: f32,
    /// Where the cameras of a call are.
    pub corner: Corner,
    /// How others see this person's pointer.
    pub look: Look,
}

/// How fast the desktop scrolls.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Scrolling {
    Slowest,
    Slow,
    #[default]
    Normal,
    Fast,
    Fastest,
}

impl Scrolling {
    pub const ALL: [Self; 5] = [
        Self::Slowest,
        Self::Slow,
        Self::Normal,
        Self::Fast,
        Self::Fastest,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::Slowest => "Slowest",
            Self::Slow => "Slow",
            Self::Normal => "Normal",
            Self::Fast => "Fast",
            Self::Fastest => "Fastest",
        }
    }

    pub fn factor(self) -> f64 {
        match self {
            Self::Slowest => 0.25,
            Self::Slow => 0.5,
            Self::Normal => 1.0,
            Self::Fast => 2.0,
            Self::Fastest => 4.0,
        }
    }
}

/// Which corner of the window.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Corner {
    pub is_left: bool,
    pub is_bottom: bool,
}

/// Where the chat is.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ChatPlace {
    #[default]
    Right,
    Left,
    Bottom,
    /// In a window of its own.
    Window,
}

/// Where the panel with the people is.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Place {
    /// Over the desktop.
    #[default]
    Float,
    /// In a strip above it.
    Dock,
    /// Only a line is left until someone looks for it. Nobody is watched without a sign.
    Hide,
}

/// How pictures have arrived since the last answer.
#[derive(Debug, Default)]
struct Count {
    since: Option<Instant>,
    frames: u32,
    /// Those of them that came too fast to be shown.
    dropped: u32,
    bytes: usize,
    /// How long the CPU decoded them. None if a GPU did.
    decoding: Option<Duration>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum Page {
    #[default]
    General,
    Connection,
    Devices,
    Clipboard,
    Recording,
    /// It opens from the general one.
    AnotherDevice,
}

/// What the pages show and change.
pub struct Parts<'a> {
    pub choices: &'a mut Choices,
    /// Not everyone may change the desktop's size.
    pub can_resize: bool,
    pub is_owner: bool,
    pub connecting: &'a mut Connecting,
    pub another_device: &'a mut AnotherDevice,
    pub recordings: &'a mut Recordings,
    pub strip: &'a mut Strip,
}

impl Page {
    pub fn name(self) -> &'static str {
        match self {
            Self::General => "General",
            Self::Connection => "Connection",
            Self::Devices => "Devices",
            Self::Clipboard => "Clipboard",
            Self::Recording => "Recording",
            Self::AnotherDevice => "Open on another device",
        }
    }

    fn icon(self) -> Icon {
        match self {
            Self::General | Self::AnotherDevice => Icon::Gear,
            Self::Connection => Icon::Connection,
            Self::Devices => Icon::Plug,
            Self::Clipboard => Icon::Clipboard,
            Self::Recording => Icon::Recording,
        }
    }
}

#[derive(Default)]
pub struct Settings {
    page: Page,
    pub full_color: bool,
    pub may_listen: bool,
    /// Whether this computer has several monitors.
    pub has_several: bool,
    /// How much larger the system draws everything on this screen.
    pub scale: f64,
    less_data: bool,
    asked: Option<Instant>,
    count: Count,
    clipboard: ClipboardSettings,
    /// Someone wants to watch a recording.
    watches: bool,
    /// What it says about the picture.
    state_now: [String; 10],
    pub numbers: Numbers,
}

impl Settings {
    /// Begins to look how the picture arrives.
    pub fn open(&mut self) {
        self.asked = None;
        self.count = Count::default();
        if self.page == Page::AnotherDevice {
            self.page = Page::General;
        }
    }

    pub fn turn_to(&mut self, page: Page) {
        self.page = page;
    }

    /// Whether someone has just chosen a recording to watch.
    pub fn watches(&mut self) -> bool {
        std::mem::take(&mut self.watches)
    }

    /// Whether to ask the desktop for that now.
    pub fn asks(&mut self) -> bool {
        let is_due = self.next().is_none_or(|time| time <= Instant::now());
        if is_due {
            self.asked = Some(Instant::now());
        }
        is_due
    }

    pub fn next(&self) -> Option<Instant> {
        self.asked.map(|asked| asked + LOOK)
    }

    pub fn count(&mut self, bytes: usize, decoding: Option<Duration>) {
        self.count.frames += 1;
        self.count.bytes += bytes;
        self.count.decoding = decoding.map(|time| time + self.count.decoding.unwrap_or_default());
    }

    pub fn count_dropped(&mut self) {
        self.count.dropped += 1;
    }

    pub fn set_quality(&mut self, quality: Quality, round_trip: Option<Duration>, own: Load) {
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
        let shown = count.frames.saturating_sub(count.dropped);
        let percent = |share: f32| share * 100.0;
        let all = (shown + count.dropped + quality.missed).max(1);
        let decoding = count.decoding.map(|time| time.as_secs_f64() / seconds);
        // In the order of `Metric`.
        self.numbers.add([
            Some((f64::from(shown) / seconds) as f32),
            Some(percent(
                (count.dropped + quality.missed) as f32 / all as f32,
            )),
            Some(delay.as_secs_f32() * 1000.0),
            Some((count.bytes as f64 * 8e-6 / seconds) as f32),
            quality.processor.map(percent),
            quality.graphics.map(percent),
            own.processor.map(percent),
            own.graphics.map(percent),
            match decoding {
                // Its line stays in the menu while nothing moves.
                None if count.frames == 0 => self.numbers.now(Metric::Decoding).map(|_| 0.0),
                share => share.map(|share| percent(share as f32)),
            },
        ]);
        let state = describe(quality.limit, self.less_data, self.full_color);
        self.state_now = [
            state.into(),
            format!("{} ms", delay.as_millis()),
            // Not every way to a desktop says it.
            round_trip.map_or(String::new(), |time| format!("{} ms", time.as_millis())),
            format!("{} per second", (f64::from(shown) / seconds).round() as u32),
            dropped(shown, count.dropped + quality.missed),
            format!("{:.1} Mbit/s", count.bytes as f64 * 8e-6 / seconds),
            if quality.on_gpu { "GPU" } else { "CPU" }.into(),
            decoder(count.frames, count.decoding, seconds),
            shares(quality.processor, quality.graphics),
            shares(own.processor, own.graphics),
        ];
    }

    /// Returns whether it stays open.
    pub fn draw(&mut self, context: &egui::Context, mut parts: Parts) -> bool {
        let colors = Colors::of(context);
        self.less_data = parts.choices.less_data;
        let pages = pages(parts.connecting, parts.strip, parts.recordings);
        if self.page != Page::AnotherDevice && !pages.contains(&self.page) {
            self.page = Page::General;
        }
        let pages = &pages[..];
        let room = context.content_rect().size() - Vec2::splat(2.0 * AROUND);
        let is_wide = room.x >= SIDE + CONTENT + 2.0 * INSIDE;
        let shown = Modal::new(Id::unique("settings"))
            // The desktop stays as it is, so that a choice shows what it does.
            .backdrop_color(Color32::TRANSPARENT)
            .frame(card(colors, RADIUS))
            .show(context, |ui| {
                ui.spacing_mut().item_spacing = Vec2::ZERO;
                let has_list = self.page == Page::Recording && parts.recordings.has_some();
                let is_long = has_list || self.page == Page::Clipboard;
                let height = room.y.min(if is_long { WITH_LIST } else { HEIGHT });
                if is_wide {
                    ui.horizontal_top(|ui| {
                        self.side(ui, pages, height);
                        let content = Frame::new().inner_margin(INSIDE);
                        content
                            .show(ui, |ui| {
                                let size = vec2(CONTENT, height - 2.0 * INSIDE);
                                ui.allocate_ui_with_layout(
                                    size,
                                    Layout::top_down(Align::Min),
                                    |ui| {
                                        ui.set_min_size(size);
                                        let closes = heading(ui, self.page.name());
                                        ui.add_space(16.0);
                                        self.page(ui, &mut parts);
                                        closes
                                    },
                                )
                                .inner
                            })
                            .inner
                    })
                    .inner
                } else {
                    let content = Frame::new().inner_margin(16);
                    content
                        .show(ui, |ui| {
                            ui.set_width((room.x - 32.0).min(CONTENT));
                            ui.set_max_height(room.y - 32.0);
                            ui.set_min_height(height - 32.0);
                            let closes = heading(ui, "Settings");
                            ui.add_space(12.0);
                            let width = ui.available_width() / pages.len() as f32;
                            ui.horizontal(|ui| {
                                for page in pages {
                                    self.entry(ui, *page, width, colors.fill);
                                }
                            });
                            ui.add_space(12.0);
                            self.page(ui, &mut parts);
                            closes
                        })
                        .inner
                }
            });
        !(shown.inner || shown.should_close())
    }

    /// The names of all pages, on the left.
    fn side(&mut self, ui: &mut Ui, pages: &[Page], height: f32) {
        let colors = Colors::of(ui.ctx());
        let corners = CornerRadius {
            nw: RADIUS,
            sw: RADIUS,
            ..CornerRadius::ZERO
        };
        let frame = Frame::new().fill(colors.fill).corner_radius(corners);
        frame.inner_margin(12).show(ui, |ui| {
            let size = vec2(SIDE - 24.0, height - 24.0);
            ui.allocate_ui_with_layout(size, Layout::top_down(Align::Min), |ui| {
                ui.set_min_size(size);
                ui.spacing_mut().item_spacing.y = 4.0;
                row(ui, 56.0, |ui| {
                    ui.add_space(12.0);
                    ui.label(RichText::new("Settings").font(bold(22.0)));
                });
                for page in pages {
                    self.entry(ui, *page, size.x, colors.panel);
                }
            });
        });
    }

    fn entry(&mut self, ui: &mut Ui, page: Page, width: f32, chosen: Color32) {
        let colors = Colors::of(ui.ctx());
        let (area, response) = ui.allocate_exact_size(vec2(width, 40.0), Sense::click());
        if response.clicked() {
            self.page = page;
        }
        let is_chosen =
            self.page == page || (self.page, page) == (Page::AnotherDevice, Page::General);
        response.widget_info(|| WidgetInfo::selected(Role::Tab, true, is_chosen, page.name()));
        let painter = ui.painter();
        if is_chosen {
            painter.rect_filled(area, 12.0, chosen);
        } else if response.hovered() {
            painter.rect_filled(area, 12.0, colors.fill_more);
        }
        let color = if is_chosen { colors.text } else { colors.dim };
        let font = if is_chosen {
            bold(15.0)
        } else {
            FontId::proportional(15.0)
        };
        if width < WITH_ICON {
            let place = area.center();
            painter.text(place, Align2::CENTER_CENTER, page.name(), font, colors.text);
        } else {
            let middle = pos2(area.left() + 22.0, area.center().y);
            let stroke = Stroke::new(1.5, color);
            page.icon().paint(painter, middle, 20.0, stroke);
            let place = pos2(area.left() + 40.0, area.center().y);
            painter.text(place, Align2::LEFT_CENTER, page.name(), font, colors.text);
        }
        ring(ui, &response, 12.0);
    }

    /// What is on the page that this person has chosen.
    fn page(&mut self, ui: &mut Ui, parts: &mut Parts) {
        let page = self.page;
        let mut content = |ui: &mut Ui| {
            ui.spacing_mut().item_spacing = vec2(8.0, 4.0);
            match page {
                Page::General => self.general(ui, parts),
                Page::Connection => self.connection(ui, parts.choices),
                Page::Devices => devices(ui, parts.connecting),
                Page::Clipboard => {
                    let wish = self.clipboard.draw(ui, &parts.strip.state);
                    parts.strip.wishes.extend(wish);
                }
                Page::Recording => self.watches |= parts.recordings.page(ui),
                Page::AnotherDevice => parts.another_device.draw(ui),
            }
        };
        // Only in small windows, or with many devices.
        let room = ui.available_rect_before_wrap();
        // The bar is beside what someone clicks.
        let wide = room.with_max_x(room.right() + BESIDE);
        ui.scope_builder(egui::UiBuilder::new().max_rect(wide), |ui| {
            let area = ScrollArea::vertical().id_salt(page);
            let area = area.auto_shrink([false, true]);
            area.show(ui, |ui| {
                ui.set_max_width(room.width());
                content(ui);
            });
        });
    }

    fn general(&mut self, ui: &mut Ui, parts: &mut Parts) {
        let choices = &mut *parts.choices;
        if parts.can_resize {
            let name = |size: Option<(u16, u16)>| match size {
                None => "Automatic".to_owned(),
                Some((width, height)) => format!("{width} × {height}"),
            };
            let all = std::iter::once(None).chain(SIZES.map(Some));
            choice(ui, "Resolution", "", &mut choices.size, all, name);
            // On several, the desktop would become too large for encoders on GPUs.
            let is_on_all = self.has_several && !choices.one_monitor && choices.full_screen;
            if choices.size.is_none() && self.scale > 1.0 && !is_on_all {
                let percent = (self.scale * 100.0).round();
                let about = format!(
                    "Uses every pixel of your screen. Some desktops then need {percent}% scaling"
                );
                switch(ui, "Sharper text", &about, &mut choices.all_pixels);
            }
        }
        let mut ways = vec![("Full screen", FULL_SCREEN_KEYS, false)];
        if self.has_several {
            ways.push(("Full screen on one monitor", ONE_MONITOR_KEYS, true));
        }
        for (name, keys, one_monitor) in ways {
            let is_this = !self.has_several || choices.one_monitor == one_monitor;
            let was_on = choices.full_screen && is_this;
            let mut is_on = was_on;
            switch(ui, name, keys, &mut is_on);
            if is_on != was_on {
                choices.full_screen = is_on;
                choices.one_monitor = one_monitor;
            }
        }
        let all = Scrolling::ALL.into_iter();
        let name = |speed: Scrolling| speed.name().to_owned();
        choice(ui, "Scroll speed", "", &mut choices.scrolling, all, name);
        if self.may_listen {
            let mut plays = !choices.is_muted;
            let about = "Plays the desktop’s sound on this device";
            switch(ui, "Sound", about, &mut plays);
            choices.is_muted = !plays;
        }
        if parts.is_owner {
            let about = "Shows a QR code to scan and a link to copy";
            let shows = setting(ui, "Open on another device", about, |ui| {
                button(ui, "Show QR code", false, vec2(0.0, 32.0)).clicked()
            });
            if shows {
                parts.another_device.ask();
                self.page = Page::AnotherDevice;
            }
        }
    }

    fn connection(&self, ui: &mut Ui, choices: &mut Choices) {
        let name = |limit: u32| match limit {
            0 => "None".to_owned(),
            limit => format!("{} Mbit/s", limit / 1000),
        };
        let limit = &mut choices.limit;
        let all = std::iter::once(0).chain(LIMITS.map(|limit| limit * 1000));
        choice(ui, "Speed limit", "", limit, all, name);
        let about = "Softens colored text and fine lines to save data";
        switch(ui, "Use less data", about, &mut choices.less_data);
        let about = "Displays a statistics monitor in the lower right part of the screen";
        switch(ui, "Show performance", about, &mut choices.shows_numbers);
        ui.add_space(8.0);
        self.quality(ui, Colors::of(ui.ctx()));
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
            let names = [
                "Delay",
                "Network",
                "Frames",
                "Dropped",
                "Data",
                "Encoder",
                "Decoder",
                "Server",
                "This computer",
            ];
            let all = names.into_iter().zip(values);
            // Not every way to a desktop says all of them.
            let all: Vec<_> = all.filter(|(_, value)| !value.is_empty()).collect();
            let size = vec2(ui.available_width() / 3.0, 38.0);
            // They stay where they are, however long the numbers get.
            for (index, (name, value)) in all.into_iter().enumerate() {
                let (row, column) = (index / 3, index % 3);
                let place = vec2(column as f32 * size.x, row as f32 * (size.y + 8.0));
                let area = Rect::from_min_size(pos2(left, top) + place, size);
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

/// How busy a computer is.
fn shares(processor: Option<f32>, graphics: Option<f32>) -> String {
    let percent = |share: f32, name| format!("{name} {:.0}%", share * 100.0);
    let shares = [
        processor.map(|share| percent(share, "CPU")),
        graphics.map(|share| percent(share, "GPU")),
    ];
    let shares: Vec<_> = shares.into_iter().flatten().collect();
    shares.join(", ")
}

/// What decodes the video, and how much of one of the CPU's cores that takes.
fn decoder(frames: u32, decoding: Option<Duration>, seconds: f64) -> String {
    match decoding {
        None if frames > 0 => "GPU".into(),
        time => {
            let share = time.unwrap_or_default().as_secs_f64() / seconds;
            format!("CPU {:.0}%", share * 100.0)
        }
    }
}

/// How many of the desktop's pictures this person hasn't seen.
fn dropped(shown: u32, dropped: u32) -> String {
    let all = (shown + dropped).max(1);
    format!("{}%", (dropped * 100).div_ceil(all))
}

/// Returns whether to close the settings.
fn heading(ui: &mut Ui, text: &str) -> bool {
    row(ui, 32.0, |ui| {
        ui.label(RichText::new(text).font(bold(22.0)));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            cross(ui, "Close", true)
        })
        .inner
        .clicked()
    })
}

fn devices(ui: &mut Ui, connecting: &mut Connecting) {
    let colors = Colors::of(ui.ctx());
    let devices = connecting.devices();
    let about = if devices.is_empty() {
        "Plug in a USB or serial device, and turn it on here to use it in the desktop."
    } else {
        "Turn on what the desktop can use. Other programs on your computer can’t use it then."
    };
    ui.label(RichText::new(about).color(colors.dim));
    ui.add_space(8.0);
    for (index, device) in devices.iter().enumerate() {
        let mut wants = device.is_connected;
        ui.push_id(index, |ui| {
            switch(ui, &device.name, device.kind, &mut wants)
        });
        if wants != device.is_connected {
            connecting.switch(index);
        }
    }
}

/// Those that are of use in this desktop.
pub fn pages(connecting: &Connecting, strip: &Strip, recordings: &Recordings) -> Vec<Page> {
    let mut pages = vec![Page::General, Page::Connection];
    if connecting.may_connect() {
        pages.push(Page::Devices);
    }
    if strip.state.is_useful() {
        pages.push(Page::Clipboard);
    }
    if recordings.is_useful() {
        pages.push(Page::Recording);
    }
    pages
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

/// `about` can be empty.
pub fn choice<T: Copy + PartialEq>(
    ui: &mut Ui,
    label: &str,
    about: &str,
    chosen: &mut T,
    all: impl Iterator<Item = T>,
    name: impl Fn(T) -> String,
) {
    let list = |ui: &mut Ui| {
        let list = ComboBox::from_id_salt(label)
            .width(152.0)
            .height(460.0)
            .selected_text(name(*chosen))
            .show_ui(ui, |ui| {
                for one in all {
                    ui.selectable_value(chosen, one, name(one));
                }
            });
        ui::list(ui, &list.response, label, &name(*chosen));
    };
    if about.is_empty() {
        row(ui, 44.0, |ui| {
            ui.label(label);
            ui.with_layout(Layout::right_to_left(Align::Center), list);
        });
    } else {
        setting(ui, label, about, list);
    }
}

pub fn switch(ui: &mut Ui, label: &str, about: &str, is_on: &mut bool) {
    setting(ui, label, about, |ui| toggle(ui, label, is_on));
}

/// What this is about, and what changes it on the right.
pub fn setting<T>(ui: &mut Ui, label: &str, about: &str, what: impl FnOnce(&mut Ui) -> T) -> T {
    let colors = Colors::of(ui.ctx());
    let small = |text: &str| RichText::new(text).size(13.0).color(colors.dim);
    row(ui, 48.0, |ui| {
        let all = ui.max_rect();
        // What is on the right comes first, so that the text knows where to end.
        let right = ui.with_layout(Layout::right_to_left(Align::Center), what);
        let room = all.with_max_x(right.response.rect.left() - 12.0);
        ui.scope_builder(egui::UiBuilder::new().max_rect(room), |ui| {
            ui.vertical(|ui| {
                ui.add_space(4.0);
                ui.spacing_mut().item_spacing.y = 1.0;
                ui.label(label);
                ui.label(small(about));
            });
        });
        right.inner
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn even_one_dropped_frame_shows() {
        assert_eq!(dropped(60, 0), "0%");
        assert_eq!(dropped(119, 1), "1%");
        assert_eq!(dropped(45, 15), "25%");
        assert_eq!(dropped(0, 0), "0%");
    }

    #[test]
    fn it_says_what_lowers_the_quality() {
        assert_eq!(describe(Limit::Nothing, false, true), "Full quality");
        assert_eq!(describe(Limit::Nothing, false, false), "Reduced color");
        assert_eq!(describe(Limit::Nothing, true, false), "Using less data");
        let limited = "Your speed limit is lowering the quality";
        assert_eq!(describe(Limit::Person, true, false), limited);
    }
}
