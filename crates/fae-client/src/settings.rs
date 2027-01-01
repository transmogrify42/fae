//! The settings, drawn over the desktop.

use crate::another_device::AnotherDevice;
use crate::clipboard_settings::ClipboardSettings;
use crate::connecting::Connecting;
use crate::numbers::{Metric, Metrics, Numbers};
use crate::recordings::Recordings;
use crate::strip::Strip;
use crate::ui::{self, Colors, Icon, bold, card, cross, ring, row, slider, toggle};
use egui::scroll_area::ScrollBarVisibility;
use egui::text::LayoutJob;
use egui::{
    Align, Align2, Color32, ComboBox, CornerRadius, FontId, Frame, Id, Layout, Modal, Rect,
    RichText, Role, ScrollArea, Sense, Stroke, StrokeKind, Ui, Vec2, WidgetInfo, pos2, vec2,
};
use fae_load::Load;
use fae_protocol::{Limit, Look, Quality, VideoRate};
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
/// For video, the usual and the highest.
const IDEALS: [u32; 7] = [30, 20, 15, 10, 8, 5, 2];
const MOSTS: [u32; 7] = [50, 35, 20, 14, 10, 5, 2];

/// How often to look how the picture arrives, while someone sees it.
const LOOK: Duration = Duration::from_secs(1);

const FULL_SCREEN_KEYS: &str = if cfg!(target_os = "macos") {
    "⌃⌘F"
} else {
    "Ctrl+Alt+Enter"
};
const ONE_MONITOR_KEYS: &str = if cfg!(target_os = "macos") {
    "⌃⇧⌘F"
} else {
    "Ctrl+Alt+Shift+Enter"
};

/// How wide the names of the pages are, and what is on one.
const SIDE: f32 = 240.0;
const CONTENT: f32 = 456.0;
/// The same for all pages, so that nothing jumps.
const HEIGHT: f32 = 560.0;
/// The space inside, and around the window.
const INSIDE: f32 = 24.0;
const AROUND: f32 = 16.0;
/// How far the bar for scrolling is outside of what scrolls.
const BESIDE: f32 = 14.0;
const RADIUS: u8 = 28;
/// How high the name of a page is, and the bar with all of them in narrow windows.
const ENTRY: f32 = 40.0;
const TOP: f32 = 60.0;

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
    pub video: VideoRate,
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

/// How fast the desktop scrolls: from -100 to 100, where zero is as fast as this computer does.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Scrolling(i8);

impl Scrolling {
    const MOST: i8 = 100;
    const STEP: f32 = 10.0;

    pub fn new(speed: i8) -> Self {
        Self(speed.clamp(-Self::MOST, Self::MOST))
    }

    pub fn speed(self) -> i8 {
        self.0
    }

    /// From a quarter to four times.
    pub fn factor(self) -> f64 {
        (f64::from(self.0) / 50.0).exp2()
    }

    fn name(self) -> String {
        match self.0 {
            0 => "Normal".into(),
            1.. => format!("{:.1} times normal", self.factor()),
            _ => format!("{:.2} times normal", self.factor()),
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
    Display,
    Mouse,
    Sound,
    Connection,
    Clipboard,
    Recording,
    /// At the bottom, because it does something instead of keeping a choice.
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
            Self::Display => "Display",
            Self::Mouse => "Mouse and trackpad",
            Self::Sound => "Sound and devices",
            Self::Connection => "Connection",
            Self::Clipboard => "Clipboard",
            Self::Recording => "Screen recording",
            Self::AnotherDevice => "Open on another device",
        }
    }

    fn icon(self) -> Icon {
        match self {
            Self::Display => Icon::Monitor,
            Self::Mouse => Icon::Mouse,
            Self::Sound => Icon::Sound,
            Self::Connection => Icon::Connection,
            Self::Clipboard => Icon::Clipboard,
            Self::Recording => Icon::Recording,
            Self::AnotherDevice => Icon::Devices,
        }
    }
}

#[derive(Default)]
pub struct Settings {
    page: Page,
    /// The one that was there last time.
    drawn: Option<Page>,
    /// How far the list for trying the scroll speed is.
    tried: f32,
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
    state_now: [String; 9],
    pub numbers: Numbers,
}

impl Settings {
    /// Begins to look how the picture arrives.
    pub fn open(&mut self) {
        self.asked = None;
        self.count = Count::default();
        self.drawn = None;
        if self.page == Page::AnotherDevice {
            self.page = Page::Display;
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
            format!("{} per second", (f64::from(shown) / seconds).round() as u32),
            dropped(shown, count.dropped + quality.missed),
            format!("{:.1} Mbit/s", count.bytes as f64 * 8e-6 / seconds),
            // Not every way to a desktop says it.
            round_trip.map_or(String::new(), |time| format!("{} ms", time.as_millis())),
            if quality.on_gpu { "GPU" } else { "CPU" }.into(),
            decoder(count.frames, count.decoding, seconds),
            shares(quality.processor, quality.graphics),
            shares(own.processor, own.graphics),
        ];
    }

    /// Those that are of use in this desktop.
    pub fn pages(
        &self,
        connecting: &Connecting,
        strip: &Strip,
        recordings: &Recordings,
        is_owner: bool,
    ) -> Vec<Page> {
        let all = [
            (true, Page::Display),
            (true, Page::Mouse),
            (self.may_listen || connecting.may_connect(), Page::Sound),
            (true, Page::Connection),
            (strip.state.is_useful(), Page::Clipboard),
            (recordings.is_useful(), Page::Recording),
            (is_owner, Page::AnotherDevice),
        ];
        let all = all.into_iter().filter(|(is_there, _)| *is_there);
        all.map(|(_, page)| page).collect()
    }

    /// Returns whether it stays open.
    pub fn draw(&mut self, context: &egui::Context, mut parts: Parts) -> bool {
        let colors = Colors::of(context);
        self.less_data = parts.choices.less_data;
        let (strip, recordings) = (&*parts.strip, &*parts.recordings);
        let pages = self.pages(parts.connecting, strip, recordings, parts.is_owner);
        if !pages.contains(&self.page) {
            self.page = Page::Display;
        }
        let is_recording = recordings.is_on();
        let room = context.content_rect().size() - Vec2::splat(2.0 * AROUND);
        let is_wide = room.x >= SIDE + CONTENT + 2.0 * INSIDE;
        let height = room.y.min(HEIGHT);
        let shown = Modal::new(Id::unique("settings"))
            // The desktop stays as it is, so that a choice shows what it does.
            .backdrop_color(Color32::TRANSPARENT)
            .frame(card(colors, RADIUS))
            .show(context, |ui| {
                ui.spacing_mut().item_spacing = Vec2::ZERO;
                if is_wide {
                    let content = |ui: &mut Ui| {
                        self.side(ui, &pages, height, is_recording);
                        self.content(ui, vec2(CONTENT, height - 2.0 * INSIDE), &mut parts)
                    };
                    ui.horizontal_top(content).inner
                } else {
                    let width = room.x.min(CONTENT + 2.0 * INSIDE);
                    self.top(ui, &pages, width, is_recording);
                    let size = vec2(width - 2.0 * INSIDE, height - TOP - 2.0 * INSIDE);
                    self.content(ui, size, &mut parts)
                }
            });
        !(shown.inner || shown.should_close())
    }

    /// Returns whether to close the settings.
    fn content(&mut self, ui: &mut Ui, size: Vec2, parts: &mut Parts) -> bool {
        if self.drawn.replace(self.page) != Some(self.page) && self.page == Page::AnotherDevice {
            parts.another_device.ask();
        }
        // The bar for scrolling is in the space around it, and makes nothing wider.
        let (area, _) = ui.allocate_exact_size(size + Vec2::splat(2.0 * INSIDE), Sense::hover());
        let inside = egui::UiBuilder::new().max_rect(area.shrink(INSIDE));
        let ui = &mut ui.new_child(inside.layout(Layout::top_down(Align::Min)));
        let closes = heading(ui, self.page.name());
        ui.add_space(12.0);
        self.page(ui, parts);
        closes
    }

    /// The names of all pages, on the left.
    fn side(&mut self, ui: &mut Ui, pages: &[Page], height: f32, is_recording: bool) {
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
                ui.spacing_mut().item_spacing.y = 2.0;
                row(ui, 56.0, |ui| {
                    ui.add_space(12.0);
                    ui.label(RichText::new("Settings").font(bold(22.0)));
                });
                for page in pages {
                    if *page == Page::AnotherDevice {
                        ui.add_space((ui.available_height() - ENTRY).max(0.0));
                    }
                    self.entry(ui, *page, Some(size.x), is_recording);
                }
            });
        });
    }

    /// The same above the page, in windows that are too narrow for both.
    fn top(&mut self, ui: &mut Ui, pages: &[Page], width: f32, is_recording: bool) {
        let corners = CornerRadius {
            nw: RADIUS,
            ne: RADIUS,
            ..CornerRadius::ZERO
        };
        let frame = Frame::new().fill(Colors::of(ui.ctx()).fill);
        frame.corner_radius(corners).show(ui, |ui| {
            ui.set_width(width);
            // It would cover the round corners.
            ui.spacing_mut().scroll.fade.strength = 0.0;
            let bar = ScrollArea::horizontal().id_salt("pages");
            let bar = bar.scroll_bar_visibility(ScrollBarVisibility::AlwaysHidden);
            bar.show(ui, |ui| {
                Frame::new()
                    .inner_margin((TOP - ENTRY) / 2.0)
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 4.0;
                            for page in pages {
                                self.entry(ui, *page, None, is_recording);
                            }
                        });
                    });
            });
        });
    }

    /// As wide as its name without a width.
    fn entry(&mut self, ui: &mut Ui, page: Page, width: Option<f32>, is_recording: bool) {
        let colors = Colors::of(ui.ctx());
        let was_chosen = self.page == page;
        let font = if was_chosen {
            bold(15.0)
        } else {
            FontId::proportional(15.0)
        };
        let name = page.name().to_owned();
        let name = ui.painter().layout_no_wrap(name, font, colors.text);
        let has_mark = is_recording && page == Page::Recording;
        let needed = 40.0 + name.size().x + if has_mark { 28.0 } else { 14.0 };
        let size = vec2(width.unwrap_or(needed), ENTRY);
        let (area, response) = ui.allocate_exact_size(size, Sense::click());
        if response.clicked() {
            self.page = page;
        }
        if was_chosen && self.drawn != Some(page) {
            response.scroll_to_me(Some(Align::Center));
        }
        response.widget_info(|| WidgetInfo::selected(Role::Tab, true, was_chosen, page.name()));
        let painter = ui.painter();
        if was_chosen {
            painter.rect_filled(area, 12.0, colors.panel);
        } else if response.hovered() {
            painter.rect_filled(area, 12.0, colors.fill_more);
        }
        let middle = area.center().y;
        let stroke = Stroke::new(1.5, colors.text);
        page.icon()
            .paint(painter, pos2(area.left() + 22.0, middle), 20.0, stroke);
        let place = pos2(area.left() + 40.0, middle - name.size().y / 2.0);
        painter.galley(place, name, colors.text);
        if has_mark {
            painter.circle_filled(pos2(area.right() - 14.0, middle), 4.0, colors.problem);
        }
        ring(ui, &response, 12.0);
    }

    /// What is on the page that this person has chosen.
    fn page(&mut self, ui: &mut Ui, parts: &mut Parts) {
        let page = self.page;
        let mut content = |ui: &mut Ui| {
            ui.spacing_mut().item_spacing = vec2(8.0, 4.0);
            match page {
                Page::Display => self.display(ui, parts),
                Page::Mouse => self.mouse(ui, &mut parts.choices.scrolling),
                Page::Sound => self.sound(ui, parts),
                Page::Connection => self.connection(ui, parts.choices),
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

    fn display(&mut self, ui: &mut Ui, parts: &mut Parts) {
        let choices = &mut *parts.choices;
        self.ways(ui, choices);
        if !parts.can_resize {
            return;
        }
        ui.add_space(8.0);
        let name = |size: Option<(u16, u16)>| match size {
            None => "Fit to window".to_owned(),
            Some((width, height)) => format!("{width} × {height}"),
        };
        let all = std::iter::once(None).chain(SIZES.map(Some));
        choice(ui, "Resolution", "", &mut choices.size, all, name);
        // On several, the desktop would become too large for encoders on GPUs.
        let is_on_all = self.has_several && !choices.one_monitor && choices.full_screen;
        if choices.size.is_none() && self.scale > 1.0 && !is_on_all {
            let about =
                "Makes text less blurry on high-resolution screens, such as Retina displays";
            switch(ui, "Sharpen text", about, &mut choices.all_pixels);
        }
    }

    /// Where the desktop is: in the window, or on the whole screen.
    fn ways(&self, ui: &mut Ui, choices: &mut Choices) {
        let mut ways = vec![("In a window", "", (false, choices.one_monitor))];
        if self.has_several {
            ways.push((
                "Full screen on\none monitor",
                ONE_MONITOR_KEYS,
                (true, true),
            ));
            ways.push((
                "Full screen on\nall monitors",
                FULL_SCREEN_KEYS,
                (true, false),
            ));
        } else {
            ways.push(("Full screen", FULL_SCREEN_KEYS, (true, choices.one_monitor)));
        }
        let gap = 12.0;
        let width = (ui.available_width() + gap) / ways.len() as f32 - gap;
        let monitors = if self.has_several { 2 } else { 1 };
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            for (name, keys, (is_full, one_monitor)) in ways {
                let is_this = choices.full_screen == is_full && choices.one_monitor == one_monitor;
                let covers = match (is_full, one_monitor) {
                    (false, _) => 0,
                    (true, true) => 1,
                    (true, false) => monitors,
                };
                let covers = (monitors, covers);
                if way(ui, width, name, keys, covers, is_this) {
                    choices.full_screen = is_full;
                    choices.one_monitor = one_monitor;
                }
            }
        });
    }

    fn mouse(&mut self, ui: &mut Ui, scrolling: &mut Scrolling) {
        let colors = Colors::of(ui.ctx());
        ui.label("Scroll speed");
        row(ui, 32.0, |ui| {
            ui.spacing_mut().item_spacing.x = 12.0;
            ui.label("Slow");
            let most = f32::from(Scrolling::MOST);
            let mut speed = f32::from(scrolling.speed());
            let width = ui.available_width() - 44.0;
            slider(
                ui,
                "Scroll speed",
                width,
                &mut speed,
                -most..=most,
                Scrolling::STEP,
            );
            *scrolling = Scrolling::new(speed as i8);
            ui.label("Fast");
        });
        let small = |text: &str| RichText::new(text).size(13.0).color(colors.dim);
        ui.vertical_centered(|ui| ui.label(small(&scrolling.name())));
        ui.add_space(16.0);
        ui.label(small("Scroll here to try it"));
        ui.add_space(2.0);
        self.try_scrolling(ui, scrolling.factor() as f32);
    }

    /// Something to scroll that moves as fast as the desktop would.
    fn try_scrolling(&mut self, ui: &mut Ui, factor: f32) {
        const LINES: usize = 60;
        const LINE: f32 = 36.0;
        let colors = Colors::of(ui.ctx());
        let size = vec2(ui.available_width(), 5.0 * LINE);
        let (area, response) = ui.allocate_exact_size(size, Sense::hover());
        if response.contains_pointer() {
            // The page itself stays where it is.
            let by = ui.input_mut(|input| std::mem::take(&mut input.smooth_scroll_delta.y));
            let last = LINES as f32 * LINE - size.y;
            self.tried = (self.tried - by * factor).clamp(0.0, last);
        }
        let painter = ui.painter().with_clip_rect(area);
        painter.rect_filled(area, 14.0, colors.fill);
        let first = (self.tried / LINE) as usize;
        for line in first..(first + 7).min(LINES) {
            let down = (line as f32 + 0.5) * LINE - self.tried;
            let place = pos2(area.left() + 16.0, area.top() + down);
            let text = format!("Line {}", line + 1);
            let font = FontId::proportional(15.0);
            painter.text(place, Align2::LEFT_CENTER, text, font, colors.text);
        }
    }

    fn sound(&self, ui: &mut Ui, parts: &mut Parts) {
        if self.may_listen {
            title(ui, "Sound");
            let mut plays = !parts.choices.is_muted;
            let label = "Forward remote desktops sound";
            row(ui, 44.0, |ui| {
                ui.label(label);
                let right = Layout::right_to_left(Align::Center);
                ui.with_layout(right, |ui| toggle(ui, label, &mut plays));
            });
            parts.choices.is_muted = !plays;
        }
        if parts.connecting.may_connect() {
            if self.may_listen {
                ui.add_space(16.0);
            }
            title(ui, "Devices");
            devices(ui, parts.connecting);
        }
    }

    fn connection(&self, ui: &mut Ui, choices: &mut Choices) {
        title(ui, "Data use");
        let name = |limit: u32| match limit {
            0 => "No limit".to_owned(),
            limit => format!("{} Mbit/s", limit / 1000),
        };
        let limit = &mut choices.limit;
        let all = std::iter::once(0).chain(LIMITS.map(|limit| limit * 1000));
        let about = "Sets the most data Fae may use per second";
        choice(ui, "Connection speed limit", about, limit, all, name);
        let name = |rate: u32| match rate {
            0 => "Automatic".to_owned(),
            rate => format!("{} Mbit/s", rate / 1000),
        };
        let VideoRate { ideal, most } = &mut choices.video;
        let all = std::iter::once(0).chain(IDEALS.map(|rate| rate * 1000));
        let about = "Sets how much data video uses if your connection allows it";
        choice(ui, "Video bitrate", about, ideal, all, name);
        if *most < *ideal {
            *most = 0;
        }
        let all = std::iter::once(0).chain(MOSTS.map(|rate| rate * 1000));
        let all = all.filter(|rate| *rate == 0 || rate >= ideal);
        let about = "Sets the most data video may use when a lot is moving";
        choice(ui, "Highest video bitrate", about, most, all, name);
        let about = "Reduces network bandwidth by lowering the image quality";
        switch(ui, "Use less data", about, &mut choices.less_data);
        ui.add_space(12.0);
        title(ui, "Performance");
        let about = "Displays a statistics monitor in the lower right part of the screen";
        let label = "Show performance monitor";
        switch(ui, label, about, &mut choices.shows_numbers);
        self.quality(ui, Colors::of(ui.ctx()));
    }

    /// How the desktop arrives now.
    fn quality(&self, ui: &mut Ui, colors: &Colors) {
        row(ui, 28.0, |ui| {
            ui.label(RichText::new("Delay in the last minute").color(colors.dim));
            let now = self.numbers.now(Metric::Delay);
            let now = now.map_or(String::new(), |delay| format!("{delay:.0} ms"));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.label(RichText::new(now).font(bold(15.0)));
            });
        });
        self.numbers.draw_delay(ui, 76.0);
        ui.add_space(8.0);
        let left = ui.max_rect().left();
        let top = ui.cursor().top();
        let names = [
            "Picture quality",
            "Frame rate",
            "Dropped frames",
            "Data rate",
            "Network delay",
            "Video encoding",
            "Video decoding",
            "Server load",
            "This computer",
        ];
        let all = names.into_iter().zip(&self.state_now);
        // Not every way to a desktop says all of them.
        let all = all.filter(|(_, value)| !value.is_empty());
        let columns = if ui.available_width() < 400.0 { 2 } else { 3 };
        let size = vec2(ui.available_width() / columns as f32, 38.0);
        // They stay where they are, however long the numbers get.
        for (index, (name, value)) in all.enumerate() {
            let (row, column) = (index / columns, index % columns);
            let place = vec2(column as f32 * size.x, row as f32 * (size.y + 6.0));
            let area = Rect::from_min_size(pos2(left, top) + place, size);
            ui.scope_builder(egui::UiBuilder::new().max_rect(area), |ui| {
                ui.spacing_mut().item_spacing.y = 1.0;
                ui.label(RichText::new(name).size(13.0).color(colors.dim));
                ui.label(RichText::new(value).size(13.0));
            });
        }
    }
}

/// One of the ways to show the desktop, with a picture of the monitors. The first number is how
/// many there are, and the second how many of them the desktop covers. Returns whether someone
/// has chosen it.
fn way(
    ui: &mut Ui,
    width: f32,
    name: &str,
    keys: &str,
    (monitors, covers): (usize, usize),
    is_chosen: bool,
) -> bool {
    const PICTURE: f32 = 84.0;
    const MONITOR: Vec2 = vec2(54.0, 36.0);
    let colors = Colors::of(ui.ctx());
    let font = if is_chosen {
        bold(15.0)
    } else {
        FontId::proportional(15.0)
    };
    let center = |text: &str, font, color| {
        let mut text = LayoutJob::simple(text.to_owned(), font, color, width);
        text.halign = Align::Center;
        ui.painter().layout_job(text)
    };
    let below = center(name, font, colors.text);
    let keys = center(keys, FontId::proportional(13.0), colors.dim);
    let height = PICTURE + 6.0 + below.size().y + 2.0 + keys.size().y;
    let (area, response) = ui.allocate_exact_size(vec2(width, height), Sense::click());
    let name = name.replace('\n', " ");
    response.widget_info(|| WidgetInfo::selected(Role::RadioButton, true, is_chosen, &name));
    let picture = area.with_max_y(area.top() + PICTURE);
    let painter = ui.painter();
    let fill = if response.hovered() {
        colors.fill_more
    } else {
        colors.fill
    };
    painter.rect_filled(picture, 14.0, fill);
    if is_chosen {
        let stroke = Stroke::new(2.0, colors.on);
        painter.rect_stroke(picture, 14.0, stroke, StrokeKind::Inside);
    }
    let color = if is_chosen { colors.on } else { colors.switch };
    let gap = 6.0;
    let all = (MONITOR.x + gap) * monitors as f32 - gap;
    // They become smaller where there is little room.
    let scale = ((width - 20.0) / all).min(1.0);
    let start = picture.center() - vec2(all / 2.0, 22.0) * scale;
    for number in 0..monitors {
        let corner = start + vec2((MONITOR.x + gap) * number as f32, 0.0) * scale;
        let monitor = Rect::from_min_size(corner, MONITOR * scale);
        let stroke = Stroke::new(1.5, colors.switch);
        painter.rect_stroke(monitor, 4.0, stroke, StrokeKind::Middle);
        let foot = monitor.center_bottom();
        let end = foot + vec2(0.0, 7.0) * scale;
        painter.line_segment([foot, end], stroke);
        let half = vec2(7.0, 0.0) * scale;
        painter.line_segment([end - half, end + half], stroke);
        if number < covers {
            painter.rect_filled(monitor.shrink(4.0 * scale), 1.5, color);
        } else if number == 0 {
            let window = Rect::from_center_size(monitor.center(), vec2(26.0, 17.0) * scale);
            painter.rect_filled(window, 2.0, color);
        }
    }
    let place = pos2(area.center().x, picture.bottom() + 6.0);
    let next = place + vec2(0.0, below.size().y + 2.0);
    painter.galley(place, below, colors.text);
    painter.galley(next, keys, colors.dim);
    ring(ui, &response, 14.0);
    response.clicked()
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
        "Plug in a USB or serial device to forward it to the remote desktop."
    } else {
        "Choose which devices to forward to the remote desktop. Programs on this computer can’t use \
         a device while it’s forwarded."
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

/// The first thing to say about the picture.
fn describe(limit: Limit, less_data: bool, full_color: bool) -> &'static str {
    match limit {
        Limit::Person => "Lowered by your limit",
        Limit::Connection => "Slow connection",
        Limit::Nothing if less_data => "Using less data",
        Limit::Nothing if !full_color => "Reduced color",
        Limit::Nothing => "Full",
    }
}

/// Above settings that belong together.
fn title(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text).font(bold(17.0)));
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
    fn the_scroll_speed_goes_from_a_quarter_to_four_times() {
        let factors = [-128, -50, 0, 50, 127].map(|speed| Scrolling::new(speed).factor());
        assert_eq!(factors, [0.25, 0.5, 1.0, 2.0, 4.0]);
        assert_eq!(Scrolling::new(50).name(), "2.0 times normal");
    }

    #[test]
    fn it_says_what_lowers_the_quality() {
        assert_eq!(describe(Limit::Nothing, false, true), "Full");
        assert_eq!(describe(Limit::Nothing, false, false), "Reduced color");
        assert_eq!(describe(Limit::Nothing, true, false), "Using less data");
        let limited = "Lowered by your limit";
        assert_eq!(describe(Limit::Person, true, false), limited);
    }
}
