//! Lets apps in the desktop hear this person: only while one records, and only after a yes.

use crate::session::Remote;
use crate::sound::{self, Recording};
use crate::ui::{Colors, Icon, bold, button, card, ring};
use crate::window::Loader;
use egui::{Area, Color32, Id, Pos2, RichText, Role, Sense, Stroke, Ui, Vec2, WidgetInfo, vec2};
use std::collections::HashMap;

/// How large its button is.
pub const SIZE: f32 = 36.0;

pub struct Microphone {
    remote: Remote,
    /// The app that records now. Empty if none does.
    app: String,
    /// What this person has said to each app. That is forgotten with the window.
    answers: HashMap<String, bool>,
    recording: Option<Recording>,
}

impl Microphone {
    pub fn new(remote: Remote) -> Self {
        Self {
            remote,
            app: String::new(),
            answers: HashMap::new(),
            recording: None,
        }
    }

    /// Empty once none records any more.
    pub fn set_app(&mut self, app: String, loader: &Loader) {
        self.app = app;
        self.update(loader);
    }

    /// It can't be used, or not any more.
    pub fn has_failed(&mut self) {
        self.answers.insert(self.app.clone(), false);
        self.recording = None;
    }

    /// Whether an app waits for an answer.
    pub fn asks(&self) -> bool {
        !self.app.is_empty() && !self.answers.contains_key(&self.app)
    }

    /// Whether to show that an app records.
    pub fn has_button(&self) -> bool {
        !self.app.is_empty() && !self.asks()
    }

    fn update(&mut self, loader: &Loader) {
        if self.answers.get(&self.app) != Some(&true) {
            self.recording = None;
        } else if self.recording.is_none() {
            let loader = loader.clone();
            let failed = move || loader.microphone_failed();
            self.recording = Some(sound::record(self.remote.clone(), failed));
        }
    }

    pub fn question(&mut self, ui: &mut Ui, loader: &Loader) {
        ui.spacing_mut().item_spacing.x = 0.0;
        ui.set_height(44.0);
        ui.add_space(14.0);
        ui.label(RichText::new(&self.app).font(bold(15.0)));
        ui.label(" wants to use your microphone");
        ui.spacing_mut().item_spacing.x = 6.0;
        ui.add_space(12.0);
        let answer = if button(ui, "Not now", false, vec2(0.0, 32.0)).clicked() {
            Some(false)
        } else if button(ui, "Allow", true, vec2(0.0, 32.0)).clicked() {
            Some(true)
        } else {
            None
        };
        ui.add_space(6.0);
        if let Some(answer) = answer {
            self.answers.insert(self.app.clone(), answer);
            self.update(loader);
        }
    }

    /// Next to the panel, because it matters in every shape that the panel has.
    pub fn draw(&mut self, context: &egui::Context, place: Pos2, loader: &Loader) {
        let area = Area::new(Id::unique("microphone")).fixed_pos(place);
        let is_clicked = area.show(context, |ui| {
            let is_on = self.recording.is_some();
            let colors = Colors::of(context);
            let mut frame = card(colors, (SIZE / 2.0) as u8);
            if is_on {
                frame.fill = ON;
            }
            frame.show(ui, |ui| {
                let (area, response) = ui.allocate_exact_size(Vec2::splat(SIZE), Sense::click());
                let label = if is_on {
                    "Turn off microphone"
                } else {
                    "Turn on microphone"
                };
                response.widget_info(|| WidgetInfo::selected(Role::Button, true, is_on, label));
                let color = if is_on { Color32::WHITE } else { colors.dim };
                let icon = if is_on {
                    Icon::Microphone
                } else {
                    Icon::MicrophoneOff
                };
                icon.paint(ui.painter(), area.center(), 20.0, Stroke::new(1.5, color));
                ring(ui, &response, SIZE / 2.0);
                response.on_hover_text(label).clicked()
            })
        });
        if is_clicked.inner.inner {
            let is_on = self.recording.is_some();
            self.answers.insert(self.app.clone(), !is_on);
            self.update(loader);
            context.request_repaint();
        }
    }
}

/// White has to be readable on it.
const ON: Color32 = Color32::from_rgb(0x1f, 0x8f, 0x4e);
