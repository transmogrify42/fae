//! The call between the people in the desktop. Nobody's microphone or camera is on before they
//! choose that.

use crate::camera::{self, Filming};
use crate::device::{Kind, SIZE, Using};
use crate::faces::Faces;
use crate::people::People;
use crate::session::Remote;
use crate::settings::Corner;
use crate::sound::{self, For, Speakers};
use crate::ui::{Colors, Icon, bold, button, card, ring};
use crate::window::Loader;
use egui::{
    Area, Color32, ColorImage, CornerRadius, Id, Pos2, Response, RichText, Role, Sense, Stroke, Ui,
    Vec2, WidgetInfo, vec2,
};
use fae_protocol::{Caller, InCall, MayCall, ToServer};
use std::sync::Arc;

/// Faces are small. With more cameras than this, they are half as large.
const FACE: (u16, u16) = (640, 360);
const FEW: usize = 2;

pub struct Call {
    remote: Remote,
    loader: Loader,
    speakers: Speakers,
    may: MayCall,
    callers: Vec<Caller>,
    is_in: bool,
    /// Whether to ask this person, and whether they said no to the call that goes on.
    asks: bool,
    has_refused: bool,
    has_others: bool,
    /// That it is recorded, if it is. People should know before they say something.
    pub warning: Option<&'static str>,
    /// What the others can hear or see of this person.
    microphone: Option<Using>,
    camera: Option<Using>,
    filming: Arc<Filming>,
    faces: Faces,
}

/// "Ana", "Ana and Bo" or "Ana, Bo and 3 others".
fn together(names: &[&str]) -> String {
    match names {
        [] => String::new(),
        [one] => (*one).to_owned(),
        [one, two] => format!("{one} and {two}"),
        [one, two, three] => format!("{one}, {two} and {three}"),
        [one, two, others @ ..] => format!("{one}, {two} and {} others", others.len()),
    }
}

impl Call {
    pub fn new(remote: Remote, speakers: Speakers, loader: Loader) -> Self {
        Self {
            remote,
            loader,
            speakers,
            may: MayCall::default(),
            callers: Vec::new(),
            is_in: false,
            asks: false,
            has_refused: false,
            has_others: false,
            warning: None,
            microphone: None,
            camera: None,
            filming: Arc::default(),
            faces: Faces::default(),
        }
    }

    // What the desktop tells.

    pub fn set_may(&mut self, may: MayCall) {
        self.may = may;
        if !may.joins {
            self.end();
        } else if !may.shows_camera && self.camera.is_some() {
            self.switch_camera();
        }
        self.asks &= may.joins;
        // After the connection was lost, the desktop doesn't know about this person any more.
        if self.is_in {
            self.filming.start_over();
            self.say();
        }
    }

    /// Without others, there is nobody to call.
    pub fn set_has_others(&mut self, has_others: bool) {
        self.has_others = has_others;
        self.asks &= has_others;
        if !has_others {
            self.leave();
        }
    }

    pub fn set_callers(&mut self, callers: Vec<Caller>) {
        let was_on = self.is_on();
        self.callers = callers;
        if !self.is_on() {
            self.has_refused = false;
            // The call that this was about is over.
            self.asks &= !was_on;
        } else if !was_on && !self.is_in && !self.has_refused {
            self.asks = self.may.joins && self.has_others;
        }
        let cameras = self.callers.iter().filter(|caller| caller.has_camera);
        self.filming.set_small(cameras.count() > FEW);
        self.faces.keep(|person| {
            let mut callers = self.callers.iter();
            callers.any(|caller| caller.person == person && caller.has_camera)
        });
    }

    pub fn has_arrived(&self, number: u64) {
        self.filming.has_arrived(number);
    }

    pub fn send_whole(&self) {
        self.filming.start_over();
    }

    /// A picture from someone's camera. None for this person's own.
    pub fn see(&mut self, context: &egui::Context, person: Option<u64>, picture: ColorImage) {
        let is_wanted = match person {
            Some(_) => self.is_in,
            None => self.camera.is_some(),
        };
        if is_wanted {
            self.faces.see(context, person, picture);
        }
    }

    /// It can't be used, or not any more.
    pub fn has_failed(&mut self, kind: Kind) {
        if kind == Kind::Camera {
            self.camera = None;
            self.faces.forget_own();
        } else {
            self.microphone = None;
        }
        self.say();
    }

    // What the person does.

    pub fn callers(&self) -> &[Caller] {
        &self.callers
    }

    fn is_on(&self) -> bool {
        !self.callers.is_empty()
    }

    pub fn is_in(&self) -> bool {
        self.is_in
    }

    pub fn may_join(&self) -> bool {
        self.may.joins && self.has_others
    }

    pub fn may_show_camera(&self) -> bool {
        self.is_in && self.may.shows_camera
    }

    pub fn is_muted(&self) -> bool {
        self.microphone.is_none()
    }

    pub fn shows_camera(&self) -> bool {
        self.camera.is_some()
    }

    /// Whether this person has to choose how to join.
    pub fn asks(&self) -> bool {
        self.asks
    }

    /// What the button in the panel does. None if this person may not join.
    pub fn label(&self) -> Option<&'static str> {
        self.may_join().then_some(if self.is_in {
            "Leave call"
        } else if self.is_on() {
            "Join call"
        } else {
            "Call"
        })
    }

    pub fn press(&mut self) {
        if self.is_in {
            self.leave();
        } else {
            self.asks = self.may_join();
        }
    }

    pub fn leave(&mut self) {
        if self.is_in {
            self.end();
            self.has_refused = true;
            self.say();
        }
    }

    /// Without telling the desktop.
    fn end(&mut self) {
        self.is_in = false;
        self.microphone = None;
        self.camera = None;
        self.faces = Faces::default();
    }

    fn join(&mut self, talks: bool) {
        self.asks = false;
        self.is_in = true;
        if talks {
            self.switch_microphone();
        } else {
            self.say();
        }
    }

    fn say(&self) {
        self.remote.send(ToServer::Call(InCall {
            is_in: self.is_in,
            is_muted: self.is_muted(),
            has_camera: self.shows_camera(),
        }));
    }

    pub fn switch_microphone(&mut self) {
        self.microphone = match self.microphone.take() {
            Some(_) => None,
            None => {
                let loader = self.loader.clone();
                let failed = move || loader.call_failed(Kind::Microphone);
                let remote = self.remote.clone();
                Some(sound::record(For::Call, remote, &self.speakers, failed))
            }
        };
        self.say();
    }

    pub fn switch_camera(&mut self) {
        self.camera = match self.camera.take() {
            Some(_) => {
                self.faces.forget_own();
                None
            }
            None => {
                self.filming.start_over();
                let loader = self.loader.clone();
                let failed = move || loader.call_failed(Kind::Camera);
                let loader = self.loader.clone();
                let see = move |picture: &_| loader.see_own(crate::faces::color(picture));
                let (remote, filming) = (self.remote.clone(), Arc::clone(&self.filming));
                Some(camera::film(For::Call, remote, FACE, filming, see, failed))
            }
        };
        self.say();
    }

    // What it looks like.

    /// Asks how to join, or whether to start one.
    pub fn question(&mut self, ui: &mut Ui, people: &People) {
        let colors = Colors::of(ui.ctx());
        ui.set_height(if self.warning.is_some() { 60.0 } else { 44.0 });
        ui.add_space(14.0);
        let names: Vec<&str> = (self.callers.iter())
            .map(|caller| people.name_of(caller.person).unwrap_or("Someone"))
            .collect();
        let text = match names.len() {
            0 => "Start a call with everyone here?".to_owned(),
            1 => format!("{} is in a call", together(&names)),
            _ => format!("{} are in a call", together(&names)),
        };
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            ui.add_space(if self.warning.is_some() { 11.0 } else { 12.0 });
            ui.label(RichText::new(text).font(bold(15.0)));
            if let Some(warning) = self.warning {
                ui.label(RichText::new(warning).size(13.0).color(colors.dim));
            }
        });
        ui.spacing_mut().item_spacing.x = 6.0;
        ui.add_space(12.0);
        if button(ui, "Not now", false, vec2(0.0, 32.0)).clicked() {
            self.asks = false;
            self.has_refused = true;
        }
        // There is nothing to listen to yet.
        if self.is_on() && button(ui, "Just listen", false, vec2(0.0, 32.0)).clicked() {
            self.join(false);
        }
        let talk = if self.is_on() {
            "Join with microphone"
        } else {
            "Start with microphone"
        };
        if button(ui, talk, true, vec2(0.0, 32.0)).clicked() {
            self.join(true);
        }
        ui.add_space(6.0);
    }

    /// How wide the buttons are.
    pub fn width(&self) -> f32 {
        let count = 2 + usize::from(self.may_show_camera());
        if self.is_in { count as f32 * SIZE } else { 0.0 }
    }

    /// All that someone needs during a call, next to the panel.
    pub fn draw_buttons(&mut self, context: &egui::Context, place: Pos2) {
        if !self.is_in {
            return;
        }
        let colors = Colors::of(context);
        let area = Area::new(Id::unique("in call")).fixed_pos(place);
        area.show(context, |ui| {
            card(colors, (SIZE / 2.0) as u8).show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    let (icon, label) = if self.is_muted() {
                        (Icon::MicrophoneOff, "Unmute")
                    } else {
                        (Icon::Microphone, "Mute")
                    };
                    if switch(ui, icon, label, Some(!self.is_muted())).clicked() {
                        self.switch_microphone();
                    }
                    let (icon, label) = if self.shows_camera() {
                        (Icon::Camera, "Stop showing your camera")
                    } else {
                        (Icon::CameraOff, "Show your camera")
                    };
                    if self.may_show_camera()
                        && switch(ui, icon, label, Some(self.shows_camera())).clicked()
                    {
                        self.switch_camera();
                    }
                    if switch(ui, Icon::HangUp, "Leave the call", None).clicked() {
                        self.leave();
                    }
                });
            });
        });
    }

    /// The cameras. They go into another corner when someone drags them there.
    pub fn draw_faces(
        &mut self,
        context: &egui::Context,
        people: &People,
        room: egui::Rect,
        corner: &mut Corner,
    ) {
        if self.is_in {
            (self.faces).draw(context, &self.callers, people, room, corner);
        }
    }
}

/// Green while it is on. Without that, it is red.
fn switch(ui: &mut Ui, icon: Icon, label: &str, is_on: Option<bool>) -> Response {
    let colors = Colors::of(ui.ctx());
    let (area, response) = ui.allocate_exact_size(Vec2::splat(SIZE), Sense::click());
    response.widget_info(|| match is_on {
        Some(is_on) => WidgetInfo::selected(Role::Button, true, is_on, label),
        None => WidgetInfo::labeled(Role::Button, true, label),
    });
    let color = match is_on {
        Some(true) => {
            let radius = CornerRadius::same((SIZE / 2.0) as u8);
            let painter = ui.painter();
            painter.rect_filled(area, radius, crate::device::ON);
            Color32::WHITE
        }
        Some(false) => colors.dim,
        None => colors.problem,
    };
    icon.paint(ui.painter(), area.center(), 20.0, Stroke::new(1.5, color));
    ring(ui, &response, SIZE / 2.0);
    response.on_hover_text(label)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn many_names_become_a_number() {
        let names = ["Ana", "Bo", "Cy", "Di", "Ed"];
        assert_eq!(together(&names[..1]), "Ana");
        assert_eq!(together(&names[..3]), "Ana, Bo and Cy");
        assert_eq!(together(&names), "Ana, Bo and 3 others");
    }
}
