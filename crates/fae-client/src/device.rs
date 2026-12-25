//! Lets apps in the desktop use this person's microphone, camera, smart cards and security
//! keys: only while one needs it, and only after a yes.

use crate::ui::{Colors, Icon, bold, button, card, ring};
use egui::{Area, Color32, Id, Pos2, RichText, Role, Sense, Stroke, Ui, Vec2, WidgetInfo, vec2};
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

/// Between two of these buttons, and between them and the panel.
pub const GAP: f32 = 6.0;

/// How large such a button is.
pub const SIZE: f32 = 36.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Kind {
    Microphone,
    Camera,
    Card,
    Key,
}

impl Kind {
    pub fn name(self) -> &'static str {
        match self {
            Self::Microphone => "microphone",
            Self::Camera => "camera",
            Self::Card => "smart card",
            Self::Key => "security key",
        }
    }

    fn icon(self, is_on: bool) -> Icon {
        match (self, is_on) {
            (Self::Microphone, true) => Icon::Microphone,
            (Self::Microphone, false) => Icon::MicrophoneOff,
            (Self::Camera, true) => Icon::Camera,
            (Self::Camera, false) => Icon::CameraOff,
            (Self::Card, true) => Icon::Card,
            (Self::Card, false) => Icon::CardOff,
            (Self::Key, true) => Icon::Key,
            (Self::Key, false) => Icon::KeyOff,
        }
    }
}

/// Something is on until this is dropped.
pub struct Using(Arc<AtomicBool>);

/// The other side of [`Using`].
#[derive(Clone)]
pub struct Wanted(Arc<AtomicBool>);

impl Using {
    /// For something that does its work elsewhere.
    pub fn nothing() -> Self {
        Self(Arc::new(AtomicBool::new(true)))
    }

    /// Calls `work` in a thread, and `on_problem` if that ends too early.
    pub fn start(
        work: impl FnOnce(&Wanted) -> Result<(), Box<dyn std::error::Error>> + Send + 'static,
        on_problem: impl FnOnce() + Send + 'static,
    ) -> Self {
        let using = Self(Arc::new(AtomicBool::new(true)));
        let wanted = Wanted(Arc::clone(&using.0));
        std::thread::spawn(move || {
            if let Err(reason) = work(&wanted)
                && wanted.is_wanted()
            {
                eprintln!("{reason}");
                on_problem();
            }
        });
        using
    }
}

impl Drop for Using {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Relaxed);
    }
}

impl Wanted {
    pub fn is_wanted(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }
}

pub struct Device {
    pub kind: Kind,
    /// The app that needs it now. Empty if none does.
    app: String,
    /// What this person has said to each app. That is forgotten with the window.
    answers: HashMap<String, bool>,
    start: Box<dyn Fn() -> Using>,
    using: Option<Using>,
}

impl Device {
    pub fn new(kind: Kind, start: impl Fn() -> Using + 'static) -> Self {
        Self {
            kind,
            app: String::new(),
            answers: HashMap::new(),
            start: Box::new(start),
            using: None,
        }
    }

    /// Empty once none needs it any more.
    pub fn set_app(&mut self, app: String) {
        self.app = app;
        self.update();
    }

    /// None before this person has said.
    pub fn answer_for(&self, app: &str) -> Option<bool> {
        self.answers.get(app).copied()
    }

    /// No app needs it any more. Those that may not use it can ask again later.
    pub fn forget(&mut self) {
        self.answers.retain(|_, answer| *answer);
        self.set_app(String::new());
    }

    /// Something about how to use it has changed.
    pub fn restart(&mut self) {
        self.using = None;
        self.update();
    }

    /// It can't be used, or not any more.
    pub fn has_failed(&mut self) {
        self.answers.insert(self.app.clone(), false);
        self.using = None;
    }

    /// Whether an app waits for an answer.
    pub fn asks(&self) -> bool {
        !self.app.is_empty() && !self.answers.contains_key(&self.app)
    }

    /// Whether to show that an app uses it.
    pub fn has_button(&self) -> bool {
        !self.app.is_empty() && !self.asks()
    }

    fn update(&mut self) {
        if self.answers.get(&self.app) != Some(&true) {
            self.using = None;
        } else if self.using.is_none() {
            self.using = Some((self.start)());
        }
    }

    fn answer(&mut self, answer: bool) {
        self.answers.insert(self.app.clone(), answer);
        self.update();
    }

    pub fn question(&mut self, ui: &mut Ui) {
        ui.spacing_mut().item_spacing.x = 0.0;
        ui.set_height(44.0);
        ui.add_space(14.0);
        ui.label(RichText::new(&self.app).font(bold(15.0)));
        ui.label(format!(" wants to use your {}", self.kind.name()));
        ui.spacing_mut().item_spacing.x = 6.0;
        ui.add_space(12.0);
        if button(ui, "Not now", false, vec2(0.0, 32.0)).clicked() {
            self.answer(false);
        } else if button(ui, "Allow", true, vec2(0.0, 32.0)).clicked() {
            self.answer(true);
        }
        ui.add_space(6.0);
    }

    /// Next to the panel, because it matters in every shape that the panel has.
    pub fn draw(&mut self, context: &egui::Context, place: Pos2) {
        let name = self.kind.name();
        let is_on = self.using.is_some();
        let label = format!("Turn {} {name}", if is_on { "off" } else { "on" });
        let icon = self.kind.icon(is_on);
        let color = Colors::of(context).dim;
        if round_button(context, name, place, icon, &label, color, Some(is_on)) {
            self.answer(!is_on);
            context.request_repaint();
        }
    }
}

/// A button that floats over the desktop. Green if it is for something that `is_on`.
pub fn round_button(
    context: &egui::Context,
    name: &str,
    place: Pos2,
    icon: Icon,
    label: &str,
    color: Color32,
    is_on: Option<bool>,
) -> bool {
    let area = Area::new(Id::unique(name)).fixed_pos(place);
    let is_clicked = area.show(context, |ui| {
        let mut frame = card(Colors::of(context), (SIZE / 2.0) as u8);
        if is_on == Some(true) {
            frame.fill = ON;
        }
        frame.show(ui, |ui| {
            let (area, response) = ui.allocate_exact_size(Vec2::splat(SIZE), Sense::click());
            response.widget_info(|| match is_on {
                Some(is_on) => WidgetInfo::selected(Role::Button, true, is_on, label),
                None => WidgetInfo::labeled(Role::Button, true, label),
            });
            let color = if is_on == Some(true) {
                Color32::WHITE
            } else {
                color
            };
            icon.paint(ui.painter(), area.center(), 20.0, Stroke::new(1.5, color));
            ring(ui, &response, SIZE / 2.0);
            response.on_hover_text(label).clicked()
        })
    });
    is_clicked.inner.inner
}

/// White has to be readable on it.
pub const ON: Color32 = Color32::from_rgb(0x1f, 0x8f, 0x4e);
