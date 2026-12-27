//! Who else is connected. Their faces show while someone is, so that nobody is watched without
//! knowing.

use crate::images;
use crate::overlay::paint_pointer;
use crate::session::Remote;
use crate::settings::{Choices, Place};
use crate::ui::{
    Colors, Face, Icon, bold, button, color_of, cross, icon_button, opaque, ring, row, toggle,
};
use egui::{
    Align, Align2, FontId, Label, Layout, Response, RichText, Role, ScrollArea, Sense, Stroke,
    TextWrapMode, TextureHandle, TextureOptions, Ui, Vec2, WidgetInfo, pos2, vec2,
};
use fae_protocol::{Access, Caller, Fit, Look, Person, ToServer};
use std::collections::HashMap;

/// How many faces fit before the rest is a number.
const MOST_FACES: usize = 4;

/// In pixels. Larger than any face that shows.
const PICTURE: u32 = 128;

/// Someone who sees the desktop smaller than this share of its size may not be able to read it.
const READABLE: f64 = 0.9;

/// How high the button with the faces is.
pub const BUTTON: f32 = 36.0;
const FACE: f32 = 28.0;

type Size = (u32, u32);

/// Whether the desktop is too large for someone.
fn is_too_large(desktop: Size, fit: Size) -> bool {
    let is_much_smaller = |are: u32, need: u32| f64::from(are) < f64::from(need) * READABLE;
    fit.0 > 0 && (is_much_smaller(fit.0, desktop.0) || is_much_smaller(fit.1, desktop.1))
}

/// What to show after something in the list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wish {
    Settings,
    Chat,
    Call,
    Draw,
    Board,
    Clipboard,
    Files,
    /// The drawings over the desktop.
    Clear,
}

/// What this person can do besides.
#[derive(Clone, Copy)]
pub struct Offer {
    pub chat: bool,
    pub unread: usize,
    pub board: bool,
    pub clipboard: bool,
    pub files: bool,
    /// What the button for the call says. None if there is no call to have.
    pub call: Option<&'static str>,
    pub clear: bool,
}

/// Between buttons that belong together.
const GAP: f32 = 8.0;

#[derive(Default)]
pub struct People {
    all: Vec<Person<'static>>,
    pictures: HashMap<u64, TextureHandle>,
    /// The one that the owner is about to remove.
    leaving: Option<u64>,
    /// What suits everyone's window, and whether the desktop has that size.
    fit: Size,
    is_fit: bool,
    /// What the owner said no to.
    refused: Option<Size>,
    pub desktop: Size,
    /// Nobody connected can change that.
    pub size_stays: bool,
}

impl People {
    /// Returns what the owner has decided about this person, if anything.
    pub fn set(
        &mut self,
        context: &egui::Context,
        people: Vec<Person<'static>>,
    ) -> Option<&'static str> {
        let before = std::mem::replace(&mut self.all, people);
        self.pictures
            .retain(|number, _| self.all.iter().any(|person| person.number == *number));
        for person in &mut self.all {
            // They come with every message.
            let picture = std::mem::take(&mut person.picture);
            if picture.is_empty() || self.pictures.contains_key(&person.number) {
                continue;
            }
            if let Some(image) = images::show(&picture, PICTURE) {
                let texture = context.load_texture("face", image, TextureOptions::LINEAR);
                self.pictures.insert(person.number, texture);
            }
        }
        let was = before.iter().find(|person| person.is_you)?;
        let is = self.you().filter(|you| you.number == was.number)?;
        if was.access != is.access {
            return Some(if is.access == Access::Watching {
                "You no longer have control"
            } else {
                "You now have control"
            });
        }
        (was.asks_for_control && !is.asks_for_control)
            .then_some("Your request for control was declined")
    }

    /// Returns whether the desktop needs another size now.
    pub fn set_fit(&mut self, fit: Fit) -> bool {
        let has_changed = self.is_fit != fit.is_on;
        self.fit = (fit.width.into(), fit.height.into());
        self.is_fit = fit.is_on;
        if fit.width == 0 {
            self.refused = None;
        }
        has_changed
    }

    /// The owner has given the window another size, so the desktop follows that again.
    pub fn stop_fitting(&mut self, remote: &Remote) {
        if self.is_fit {
            self.refused = Some(self.fit);
            remote.send(ToServer::FitEveryone(false));
        }
    }

    pub fn you(&self) -> Option<&Person<'static>> {
        self.all.iter().find(|person| person.is_you)
    }

    pub fn others(&self) -> impl Iterator<Item = &Person<'static>> {
        self.all.iter().filter(|person| !person.is_you)
    }

    pub fn is_owner(&self) -> bool {
        self.you().is_some_and(|you| you.access == Access::Owner)
    }

    pub fn can_control(&self) -> bool {
        self.you().is_none_or(|you| you.access > Access::Watching)
    }

    /// Guests don't decide how large the owner's windows are. The desktop makes sure of it.
    pub fn can_resize(&self) -> bool {
        let has_owner = self.all.iter().any(|one| one.access == Access::Owner);
        !self.size_stays && (self.is_owner() || self.can_control() && !has_owner)
    }

    pub fn name_of(&self, number: u64) -> Option<&str> {
        let person = self.all.iter().find(|person| person.number == number)?;
        Some(&person.name)
    }

    /// Of someone who may be gone.
    pub fn face<'a>(&'a self, number: u64, name: &'a str, is_agent: bool) -> Face<'a> {
        Face {
            number,
            name,
            picture: self.pictures.get(&number),
            is_agent,
        }
    }

    fn face_of<'a>(&'a self, person: &'a Person<'static>) -> Face<'a> {
        self.face(person.number, &person.name, person.is_agent)
    }

    /// Only the owner can answer them.
    fn asking(&self) -> Option<&Person<'static>> {
        let mut asking = self.all.iter().filter(|person| person.asks_for_control);
        asking.next().filter(|_| self.is_owner())
    }

    fn asks_to_fit(&self) -> bool {
        // After a no, only a much smaller window is a reason to ask again.
        let sizes = [self.desktop, self.refused.unwrap_or(self.desktop)];
        sizes.iter().all(|size| is_too_large(*size, self.fit))
    }

    pub fn has_question(&self) -> bool {
        self.asking().is_some() || self.asks_to_fit()
    }

    /// What a screen reader says for the faces.
    fn summary(&self) -> String {
        let names: Vec<&str> = self.others().map(|person| &*person.name).collect();
        match names[..] {
            [_, _, _, ..] => format!("With {} others", names.len()),
            _ => format!("With {}", names.join(" and ")),
        }
    }

    pub fn faces(&self, ui: &mut Ui, unread: usize, callers: &[Caller]) -> Response {
        let colors = Colors::of(ui.ctx());
        let count = self.others().count();
        let shown = if count > MOST_FACES {
            MOST_FACES - 1
        } else {
            count
        };
        let steps = shown.saturating_sub(1) + usize::from(shown < count);
        let end = 4.0 + FACE + 22.0 * steps as f32;
        let badge = (unread > 0)
            .then(|| (ui.painter()).layout_no_wrap(unread.to_string(), bold(12.0), colors.panel));
        let badge_width = badge
            .as_ref()
            .map_or(0.0, |badge| badge.size().x.max(10.0) + 10.0);
        let more = if unread > 0 { badge_width + 14.0 } else { 4.0 };
        let size = vec2(end + more, BUTTON);
        let (area, response) = ui.allocate_exact_size(size, Sense::click_and_drag());
        response.widget_info(|| {
            let mut label = self.summary();
            if unread > 0 {
                label.push_str(&format!(", {unread} unread"));
            }
            WidgetInfo::labeled(Role::Button, true, label)
        });
        let painter = ui.painter();
        // Each lies on the one before, and is cut out of it.
        let place = |index: usize| {
            let corner = area.min + vec2(4.0 + 22.0 * index as f32, 4.0);
            let face = egui::Rect::from_min_size(corner, Vec2::splat(FACE));
            if index > 0 {
                painter.circle_filled(face.center(), FACE / 2.0 + 2.0, colors.panel);
            }
            face
        };
        for (index, person) in self.others().take(shown).enumerate() {
            let face = place(index);
            self.face_of(person).paint(painter, face);
            if talks(callers, person.number) {
                talk_ring(painter, face, colors);
            }
        }
        if shown < count {
            let face = place(shown);
            painter.circle_filled(face.center(), FACE / 2.0, colors.dim);
            let text = format!("+{}", count - shown);
            let middle = Align2::CENTER_CENTER;
            painter.text(face.center(), middle, text, bold(11.0), colors.panel);
        }
        if let Some(badge) = badge {
            let corner = pos2(area.left() + end + 6.0, area.center().y - 10.0);
            let mark = egui::Rect::from_min_size(corner, vec2(badge_width, 20.0));
            painter.rect_filled(mark, 10.0, colors.text);
            painter.galley(mark.center() - badge.size() / 2.0, badge, colors.panel);
        }
        ring(ui, &response, BUTTON / 2.0);
        response
    }

    /// Asks the owner what is next.
    pub fn question(&mut self, ui: &mut Ui, remote: &Remote) {
        ui.spacing_mut().item_spacing.x = 6.0;
        ui.set_height(44.0);
        ui.add_space(6.0);
        if let Some(person) = self.asking() {
            let (area, _) = ui.allocate_exact_size(Vec2::splat(32.0), Sense::hover());
            self.face_of(person).paint(ui.painter(), area);
            ui.add_space(4.0);
            // Names can be long.
            let name = RichText::new(shorten(&person.name)).font(bold(15.0));
            ui.spacing_mut().item_spacing.x = 0.0;
            ui.label(name);
            ui.label(" is requesting control");
            ui.spacing_mut().item_spacing.x = 6.0;
            ui.add_space(12.0);
            let access = if button(ui, "Decline", false, vec2(0.0, 32.0)).clicked() {
                Some(Access::Watching)
            } else if button(ui, "Allow", true, vec2(0.0, 32.0)).clicked() {
                Some(Access::Control)
            } else {
                None
            };
            if let Some(access) = access {
                let person = person.number;
                remote.send(ToServer::SetAccess { person, access });
            }
        } else {
            let (width, height) = self.fit;
            ui.add_space(8.0);
            ui.spacing_mut().item_spacing.x = 0.0;
            ui.label("Resize to ");
            ui.label(RichText::new(format!("{width} × {height}")).font(bold(15.0)));
            ui.label(" to fit everyone’s screen?");
            ui.spacing_mut().item_spacing.x = 6.0;
            ui.add_space(12.0);
            if button(ui, "Not now", false, vec2(0.0, 32.0)).clicked() {
                self.refused = Some(self.fit);
            }
            if button(ui, "Resize", true, vec2(0.0, 32.0)).clicked() {
                remote.send(ToServer::FitEveryone(true));
            }
        }
        ui.add_space(6.0);
    }

    pub fn list(
        &mut self,
        ui: &mut Ui,
        remote: &Remote,
        choices: &mut Choices,
        offer: Offer,
        callers: &[Caller],
    ) -> Option<Wish> {
        let colors = Colors::of(ui.ctx());
        ui.spacing_mut().item_spacing = Vec2::ZERO;
        let mut wish = None;
        let is_owner = self.is_owner();
        row(ui, 36.0, |ui| {
            let people = self.all.iter().filter(|person| !person.is_agent).count();
            let count = match people {
                1 => "1 person".to_owned(),
                _ => format!("{people} people"),
            };
            ui.label(RichText::new(count).font(bold(15.0)));
            let has_switch = |one: &Person| !one.is_agent && one.access != Access::Owner;
            let can_ask = |you: &Person| you.access == Access::Watching && !you.asks_for_control;
            if self.you().is_some_and(can_ask) {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if button(ui, "Request control", false, vec2(0.0, 32.0)).clicked() {
                        remote.send(ToServer::AskForControl);
                    }
                });
            }
            if is_owner && self.others().any(has_switch) {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(RichText::new("Control").color(colors.dim));
                });
            }
        });
        let most = ui.ctx().content_rect().height() * 0.6;
        let mut leaving = self.leaving;
        ScrollArea::vertical().max_height(most).show(ui, |ui| {
            for person in &self.all {
                ui.push_id(person.number, |ui| {
                    row(ui, 52.0, |ui| {
                        let face = self.face_of(person);
                        let new = line(ui, person, face, is_owner, callers, &mut leaving, remote);
                        wish = wish.or(new);
                    });
                });
            }
        });
        self.leaving = leaving;
        ui.add_space(12.0);
        ui.horizontal(|ui| {
            let gap = 6.0;
            ui.spacing_mut().item_spacing.x = gap;
            let chat = match offer.unread {
                0 => "Chat".to_owned(),
                unread => format!("Chat ({unread})"),
            };
            let tiles = [
                (true, Icon::Edit, "Draw", Wish::Draw),
                (offer.board, Icon::Board, "Whiteboard", Wish::Board),
                (offer.chat, Icon::Chat, &*chat, Wish::Chat),
                (
                    offer.call.is_some(),
                    Icon::Phone,
                    offer.call.unwrap_or_default(),
                    Wish::Call,
                ),
                (
                    offer.clipboard,
                    Icon::Clipboard,
                    "Clipboard",
                    Wish::Clipboard,
                ),
                (offer.files, Icon::Folder, "Files", Wish::Files),
            ];
            let tiles = tiles.into_iter().filter(|(may, ..)| *may);
            let widths: Vec<f32> = tiles
                .clone()
                .map(|(_, _, label, _)| {
                    let text = label.to_owned();
                    let text = (ui.painter()).layout_no_wrap(text, bold(13.0), colors.text);
                    text.size().x + 18.0
                })
                .collect();
            // Those with short names share what the others leave.
            let count = widths.len() as f32;
            let room = ui.available_width() - gap * (count - 1.0);
            let same = room / count;
            let wide = widths.iter().filter(|width| **width > same);
            let (more, long) =
                wide.fold((0.0, 0.0), |(more, long), width| (more + width, long + 1.0));
            let short = (room - more) / (count - long);
            for ((_, icon, label, what), width) in tiles.zip(widths) {
                let width = if width > same { width } else { short };
                if tile(ui, icon, label, width).clicked() {
                    wish = Some(what);
                }
            }
        });
        if offer.clear {
            ui.add_space(GAP);
            let size = vec2(ui.available_width(), 36.0);
            if button(ui, "Clear drawings", false, size).clicked() {
                wish = Some(Wish::Clear);
            }
        }
        ui.add_space(16.0);
        ui.label(RichText::new("Your pointer, as others see it").color(colors.dim));
        ui.add_space(6.0);
        if let Some(you) = self.you() {
            looks(ui, &mut choices.look, you);
        }
        ui.add_space(14.0);
        row(ui, 36.0, |ui| {
            ui.label(RichText::new("Panel").color(colors.dim));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                places(ui, &mut choices.place);
            });
        });
        wish
    }
}

fn talks(callers: &[Caller], person: u64) -> bool {
    let mut callers = callers.iter();
    callers.any(|caller| caller.person == person && caller.is_talking)
}

/// A green ring in the face of whoever talks. The gap keeps it apart from a green face.
fn talk_ring(painter: &egui::Painter, face: egui::Rect, colors: &Colors) {
    let radius = face.width() / 2.0;
    let gap = Stroke::new(2.0, colors.panel);
    painter.circle_stroke(face.center(), radius - 3.0, gap);
    let edge = Stroke::new(2.0, colors.on);
    painter.circle_stroke(face.center(), radius - 1.0, edge);
}

/// One of the people.
fn line(
    ui: &mut Ui,
    person: &Person,
    face: Face,
    is_owner: bool,
    callers: &[Caller],
    leaving: &mut Option<u64>,
    remote: &Remote,
) -> Option<Wish> {
    let colors = Colors::of(ui.ctx());
    let number = person.number;
    let (area, _) = ui.allocate_exact_size(Vec2::splat(36.0), Sense::hover());
    face.paint(ui.painter(), area);
    if talks(callers, number) {
        talk_ring(ui.painter(), area, colors);
    }
    ui.add_space(12.0);
    ui.style_mut().wrap_mode = Some(TextWrapMode::Truncate);
    if *leaving == Some(number) {
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            if button(ui, "Remove", true, vec2(0.0, 32.0)).clicked() {
                *leaving = None;
                remote.send(ToServer::Remove(number));
            }
            if button(ui, "Cancel", false, vec2(0.0, 32.0)).clicked() {
                *leaving = None;
            }
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                ui.label(format!("Remove {}?", person.name));
            });
        });
        return None;
    }
    let mut wish = None;
    let is_pointed_at = ui.rect_contains_pointer(ui.max_rect());
    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        if person.is_you {
            if icon_button(ui, Icon::Gear, "Settings", 32.0).clicked() {
                wish = Some(Wish::Settings);
            }
        } else if is_owner {
            if person.access != Access::Owner && !person.is_agent {
                let mut has = person.access == Access::Control;
                let label = format!("Allow {} to control the desktop", person.name);
                let had = has;
                toggle(ui, &label, &mut has);
                if has != had {
                    let access = if has {
                        Access::Control
                    } else {
                        Access::Watching
                    };
                    let person = number;
                    remote.send(ToServer::SetAccess { person, access });
                }
            }
            if cross(ui, &format!("Remove {}", person.name), is_pointed_at).clicked() {
                *leaving = Some(number);
            }
        }
        ui.with_layout(Layout::top_down(Align::Min), |ui| {
            ui.spacing_mut().interact_size.y = 0.0;
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                ui.add(Label::new(RichText::new(&*person.name).font(bold(15.0))).truncate());
                if person.is_you {
                    ui.label(RichText::new(" (you)").color(colors.dim));
                }
                if let Some(caller) = callers.iter().find(|one| one.person == number) {
                    ui.add_space(6.0);
                    let (area, response) =
                        ui.allocate_exact_size(Vec2::splat(16.0), Sense::hover());
                    let (icon, label) = if caller.is_muted {
                        (Icon::MicrophoneOff, "In the call, muted")
                    } else {
                        (Icon::Microphone, "In the call")
                    };
                    response.widget_info(|| WidgetInfo::labeled(Role::Image, true, label));
                    let stroke = Stroke::new(1.25, colors.dim);
                    icon.paint(ui.painter(), area.center(), 16.0, stroke);
                    response.on_hover_text(label);
                }
            });
            let about = match person.access {
                _ if person.is_agent => "Agent",
                _ if person.asks_for_control => "Requesting control",
                Access::Watching => "View only",
                Access::Control => "Can control",
                Access::Owner => "Owner",
            };
            ui.label(RichText::new(about).size(13.0).color(colors.dim));
        });
    });
    wish
}

/// A large button with an icon above its name.
fn tile(ui: &mut Ui, icon: Icon, label: &str, width: f32) -> Response {
    let colors = Colors::of(ui.ctx());
    let (area, response) = ui.allocate_exact_size(vec2(width, 64.0), Sense::click());
    response.widget_info(|| WidgetInfo::labeled(Role::Button, true, label));
    let fill = if response.hovered() {
        colors.fill_more
    } else {
        colors.fill
    };
    ui.painter().rect_filled(area, 14.0, fill);
    let middle = pos2(area.center().x, area.top() + 23.0);
    let stroke = Stroke::new(1.5, colors.text);
    icon.paint(ui.painter(), middle, 20.0, stroke);
    let place = pos2(area.center().x, area.bottom() - 18.0);
    let how = Align2::CENTER_CENTER;
    (ui.painter()).text(place, how, label, bold(13.0), colors.text);
    ring(ui, &response, 14.0);
    response
}

/// How others see this person's pointer.
fn looks(ui: &mut Ui, look: &mut Look, you: &Person) {
    let colors = Colors::of(ui.ctx());
    let name = you.name.split(' ').next().unwrap_or_default();
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = GAP;
        let width = (ui.available_width() - 2.0 * GAP) / 3.0;
        for (value, label, from_middle) in [
            (Look::Name, "Name", vec2(-24.0, -12.0)),
            (Look::Arrow, "Arrow", vec2(-34.0, -20.0)),
            (Look::Dot, "Laser", vec2(-26.0, -13.0)),
        ] {
            let (area, response) = ui.allocate_exact_size(vec2(width, 64.0), Sense::click());
            let is_on = *look == value;
            response.widget_info(|| WidgetInfo::selected(Role::RadioButton, true, is_on, label));
            let fill = if is_on { colors.panel } else { colors.fill };
            ui.painter().rect_filled(area, 14.0, fill);
            if is_on {
                let edge = Stroke::new(2.0, opaque(color_of(you.number)));
                let kind = egui::StrokeKind::Inside;
                ui.painter().rect_stroke(area, 14.0, edge, kind);
            }
            let painter = ui.painter().with_clip_rect(area.shrink(2.0));
            let place = area.center() + from_middle;
            paint_pointer(&painter, place, name, you.number, value);
            ring(ui, &response, 14.0);
            if response.on_hover_text(label).clicked() {
                *look = value;
            }
        }
    });
}

/// Where the panel is.
fn places(ui: &mut Ui, place: &mut Place) {
    let colors = Colors::of(ui.ctx());
    let all = [
        (Place::Float, "Float", "Over the desktop"),
        (Place::Dock, "Dock", "In a strip above the desktop"),
        (
            Place::Hide,
            "Hide",
            "As a line at the edge until you point at it",
        ),
    ];
    let one = vec2(80.0, 32.0);
    let size = vec2(3.0 * one.x + 4.0, 36.0);
    let (area, _) = ui.allocate_exact_size(size, Sense::hover());
    ui.painter().rect_filled(area, 18.0, colors.fill);
    for (index, (value, name, about)) in all.into_iter().enumerate() {
        let corner = area.min + vec2(2.0 + one.x * index as f32, 2.0);
        let part = egui::Rect::from_min_size(corner, one);
        let response = ui.interact(part, ui.scope_id().with(name), Sense::click());
        let is_on = *place == value;
        response.widget_info(|| WidgetInfo::selected(Role::RadioButton, true, is_on, name));
        if is_on {
            let edge = Stroke::new(1.0, colors.edge);
            let kind = egui::StrokeKind::Inside;
            ui.painter().rect(part, 16.0, colors.panel, edge, kind);
        }
        let (font, color) = if is_on {
            (bold(15.0), colors.text)
        } else {
            (FontId::proportional(15.0), colors.dim)
        };
        let middle = Align2::CENTER_CENTER;
        ui.painter().text(part.center(), middle, name, font, color);
        ring(ui, &response, 16.0);
        if response.on_hover_text(about).clicked() {
            *place = value;
        }
    }
}

fn shorten(name: &str) -> String {
    const MOST: usize = 28;
    if name.chars().count() <= MOST {
        return name.to_owned();
    }
    name.chars().take(MOST - 1).chain(['…']).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_much_smaller_window_is_a_reason_to_ask() {
        assert!(!is_too_large((1920, 1080), (0, 0)));
        assert!(!is_too_large((1920, 1080), (1800, 1000)));
        assert!(is_too_large((1920, 1080), (1280, 1080)));
        assert!(is_too_large((1920, 1080), (1920, 700)));
        assert!(!is_too_large((1280, 720), (1920, 1080)));
    }
}
