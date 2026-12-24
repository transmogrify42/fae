//! The settings, drawn over the desktop.

use crate::ui::{Colors, bold, card, cross, ring, row, toggle};
use egui::{
    Align, Color32, ComboBox, Frame, Id, Layout, Margin, Modal, Rect, RichText, Role, Ui,
    WidgetInfo, pos2, vec2,
};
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

/// What this person has chosen.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Choices {
    /// None follows the window.
    pub size: Option<(u16, u16)>,
    /// In kilobits per second. Zero for none.
    pub limit: u32,
    pub less_data: bool,
    /// Doesn't want to hear the desktop.
    pub is_muted: bool,
    pub full_screen: bool,
    pub place: Place,
    /// How far the panel is from the middle, from -1 at the left to 1 at the right.
    pub side: f32,
    /// How others see this person's pointer.
    pub look: Look,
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
    bytes: usize,
}

#[derive(Default)]
pub struct Settings {
    pub full_color: bool,
    pub may_listen: bool,
    less_data: bool,
    asked: Option<Instant>,
    count: Count,
    /// What it says about the picture.
    state_now: [String; 5],
}

impl Settings {
    /// Begins to look how the picture arrives.
    pub fn open(&mut self) {
        self.asked = None;
        self.count = Count::default();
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
        let state = describe(quality.limit, self.less_data, self.full_color);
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

    /// Returns whether it stays open.
    pub fn draw(
        &mut self,
        context: &egui::Context,
        choices: &mut Choices,
        can_resize: bool,
    ) -> bool {
        let colors = Colors::of(context);
        self.less_data = choices.less_data;
        let shown = Modal::new(Id::unique("settings"))
            // The desktop stays as it is, so that a choice shows what it does.
            .backdrop_color(Color32::TRANSPARENT)
            .frame(card(colors, 28).inner_margin(24))
            .show(context, |ui| {
                ui.set_width(384.0);
                ui.spacing_mut().item_spacing = vec2(8.0, 4.0);
                let closes = row(ui, 32.0, |ui| {
                    ui.label(RichText::new("Settings").font(bold(26.0)));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        cross(ui, "Close", true)
                    })
                    .inner
                    .clicked()
                });
                ui.add_space(20.0);
                if can_resize {
                    let name = |size: Option<(u16, u16)>| match size {
                        None => "Automatic".to_owned(),
                        Some((width, height)) => format!("{width} × {height}"),
                    };
                    let all = std::iter::once(None).chain(SIZES.map(Some));
                    choice(ui, "Resolution", &mut choices.size, all, name);
                }
                let full = &mut choices.full_screen;
                switch(ui, "Full screen", FULL_SCREEN_KEYS, full);
                if self.may_listen {
                    let mut plays = !choices.is_muted;
                    let about = "Hear what the desktop plays";
                    switch(ui, "Sound", about, &mut plays);
                    choices.is_muted = !plays;
                }
                ui.add_space(20.0);
                let name = |limit: u32| match limit {
                    0 => "None".to_owned(),
                    limit => format!("{} Mbit/s", limit / 1000),
                };
                let limit = &mut choices.limit;
                let all = std::iter::once(0).chain(LIMITS.map(|limit| limit * 1000));
                choice(ui, "Speed limit", limit, all, name);
                let about = "Colored text and fine lines look softer";
                switch(ui, "Use less data", about, &mut choices.less_data);
                ui.add_space(8.0);
                self.quality(ui, colors);
                closes
            });
        !(shown.inner || shown.should_close())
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
            toggle(ui, label, is_on);
        });
    });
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
