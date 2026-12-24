//! Where people write in the chat: the text, an image, and which message it answers or changes.

use crate::images;
use crate::markdown::plain;
use crate::session::Remote;
use crate::ui::{Colors, Icon, bold, card, cross, icon_button, pressed, ring};
use crate::window::{Loaded, Loader};
use egui::text::{CCursor, CCursorRange};
use egui::text_edit::TextEditState;
use egui::{
    Align, Align2, Event, EventFilter, Frame, Id, Image, Key, KeyboardShortcut, Label, Layout,
    Margin, Modifiers, Rect, RichText, Role, ScrollArea, Sense, Stroke, TextEdit, TextureHandle,
    TextureOptions, Ui, UiBuilder, Vec2, WidgetInfo, pos2, vec2,
};
use fae_protocol::{Message, Said, ToServer};
use std::time::{Duration, Instant};

/// The desktop takes no longer messages. In characters.
const LONGEST: usize = 4000;

/// How often the others hear that this person is still writing.
const TYPING: Duration = Duration::from_secs(3);

/// How many names it offers.
const MOST_NAMES: usize = 5;

/// How high the field gets. The rest scrolls.
const HIGHEST: f32 = 112.0;

/// How large an image shows before it is sent, in pixels.
const PREVIEW: u32 = 480;

/// What someone may be about to mention: everything after the last @ that begins a word.
fn started(before: &str) -> Option<&str> {
    let (start, name) = before.rsplit_once('@')?;
    let begins = start
        .chars()
        .next_back()
        .is_none_or(|letter| letter.is_whitespace() || letter == '(');
    (begins && !name.contains('\n') && name.chars().count() <= 40).then_some(name)
}

/// What the next message is about.
struct About {
    number: u64,
    is_change: bool,
    name: String,
    text: String,
}

struct Attached {
    file: Vec<u8>,
    preview: TextureHandle,
}

#[derive(Default)]
pub struct Composer {
    text: String,
    about: Option<About>,
    image: Option<Attached>,
    /// The names that fit, and which one Enter takes.
    offered: Vec<String>,
    chosen: usize,
    told: Option<Instant>,
    wants_keyboard: bool,
    /// Someone has pressed Enter.
    is_done: bool,
    /// Of the text, in the last frame.
    height: f32,
}

impl Composer {
    pub fn focus(&mut self) {
        self.wants_keyboard = true;
    }

    pub fn reply(&mut self, said: &Said) {
        let name = if said.is_you { "You" } else { &said.name };
        self.about = Some(About {
            number: said.number,
            is_change: false,
            name: name.into(),
            text: plain(&said.text),
        });
        self.focus();
    }

    pub fn change(&mut self, said: &Said) {
        self.about = Some(About {
            number: said.number,
            is_change: true,
            name: String::new(),
            text: String::new(),
        });
        self.text = said.text.to_string();
        self.image = None;
        self.focus();
    }

    /// The person has chosen an image.
    pub fn attach(&mut self, context: &egui::Context, file: Vec<u8>) {
        let Some(preview) = images::show(&file, PREVIEW) else {
            return;
        };
        let preview = context.load_texture("attached", preview, TextureOptions::LINEAR);
        self.image = Some(Attached { file, preview });
        self.about = self.about.take().filter(|about| !about.is_change);
        self.focus();
    }

    /// Returns whether there was something to stop.
    fn stop(&mut self) -> bool {
        if self.about.take_if(|about| about.is_change).is_some() {
            self.text.clear();
            return true;
        }
        self.about.take().is_some() || self.image.take().is_some()
    }

    fn send(&mut self, remote: &Remote) {
        let text = self.text.trim();
        if text.is_empty() && self.image.is_none() {
            return;
        }
        let number = |is_change| {
            let about = self.about.as_ref();
            about
                .filter(|about| about.is_change == is_change)
                .map_or(0, |about| about.number)
        };
        remote.send(ToServer::Say(Message {
            text,
            reply_to: number(false),
            changes: number(true),
            image: self.image.as_ref().map_or(&[], |image| &image.file),
        }));
        *self = Self::default();
        self.focus();
    }

    /// `last` is the person's last message, to change it. Returns whether to close the chat.
    pub fn draw(
        &mut self,
        ui: &mut Ui,
        names: &[&str],
        last: Option<&Said>,
        remote: &Remote,
        loader: &Loader,
    ) -> bool {
        let colors = Colors::of(ui.ctx());
        let field = Id::unique("message");
        self.take_images(ui, loader);
        let has_keyboard = ui.memory(|memory| memory.has_focus(field));
        let mut closes = false;
        if has_keyboard {
            closes = self.keys(ui, field, last);
        }
        self.show_about(ui);
        let size = vec2(
            ui.available_width(),
            self.height.clamp(20.0, HIGHEST) + 16.0,
        );
        let (row, _) = ui.allocate_exact_size(size, Sense::hover());
        let button = |left: f32| {
            let place = Rect::from_min_size(pos2(left, row.bottom() - 36.0), Vec2::splat(36.0));
            UiBuilder::new().max_rect(place)
        };
        ui.scope_builder(button(row.left()), |ui| {
            if icon_button(ui, Icon::Add, "Add an image", 36.0).clicked() {
                loader.pick();
            }
        });
        let place = row.with_min_x(row.left() + 42.0);
        let place = place.with_max_x(row.right() - 42.0);
        ui.scope_builder(UiBuilder::new().max_rect(place), |ui| {
            self.field(ui, field);
        });
        // Only now, because the last letter can come in the same frame.
        if std::mem::take(&mut self.is_done) {
            self.send(remote);
        }
        ui.scope_builder(button(row.right() - 36.0), |ui| {
            let (area, send) = ui.allocate_exact_size(Vec2::splat(36.0), Sense::click());
            send.widget_info(|| WidgetInfo::labeled(Role::Button, true, "Send"));
            ui.painter().circle_filled(area.center(), 18.0, colors.text);
            let stroke = Stroke::new(2.0, colors.panel);
            Icon::Send.paint(ui.painter(), area.center(), 20.0, stroke);
            ring(ui, &send, 18.0);
            if send.on_hover_text("Send").clicked() {
                self.send(remote);
            }
        });
        self.offer(ui, field, names, row);
        closes
    }

    /// What someone has pasted or dropped.
    fn take_images(&self, ui: &Ui, loader: &Loader) {
        let (pasted, dropped) = ui.input(|input| {
            let pasted = input.events.iter().find_map(|event| match event {
                Event::PasteImage(image) => Some(image.clone()),
                _ => None,
            });
            (pasted, input.raw.dropped_files.first().cloned())
        });
        if let Some(image) = pasted {
            loader.load(move || Loaded::Attached(images::from_clipboard(&image)));
        } else if let Some(file) = dropped {
            loader.load(move || {
                let bytes = file.bytes().ok();
                Loaded::Attached(bytes.and_then(|bytes| images::shrink(&bytes)))
            });
        }
    }

    /// Takes the keys that do more here than in other fields.
    fn keys(&mut self, ui: &mut Ui, field: Id, last: Option<&Said>) -> bool {
        let pressed = |key| pressed(ui, key);
        if !self.offered.is_empty() {
            let count = self.offered.len();
            if pressed(Key::ArrowDown) {
                self.chosen = (self.chosen + 1) % count;
            } else if pressed(Key::ArrowUp) {
                self.chosen = (self.chosen + count - 1) % count;
            } else if pressed(Key::Enter) || pressed(Key::Tab) {
                self.mention(ui, field, self.chosen);
            } else if pressed(Key::Escape) {
                self.offered.clear();
            }
        } else if pressed(Key::Enter) {
            self.is_done = true;
        } else if pressed(Key::Escape) {
            return !self.stop();
        } else if self.text.is_empty()
            && let Some(last) = last
            && pressed(Key::ArrowUp)
        {
            self.change(last);
        }
        false
    }

    fn field(&mut self, ui: &mut Ui, id: Id) {
        let colors = Colors::of(ui.ctx());
        let frame = Frame::new()
            .fill(colors.fill)
            .corner_radius(18)
            .inner_margin(Margin::symmetric(14, 8));
        let shown = frame.show(ui, |ui| {
            ui.spacing_mut().interact_size.y = 20.0;
            let area = ScrollArea::vertical().max_height(self.height.clamp(20.0, HIGHEST));
            let shown = area.show(ui, |ui| {
                let hint = RichText::new("Message").color(colors.dim);
                let filter = EventFilter {
                    tab: !self.offered.is_empty(),
                    horizontal_arrows: true,
                    vertical_arrows: true,
                    escape: true,
                };
                let edit = TextEdit::multiline(&mut self.text)
                    .event_filter(filter)
                    .id(id)
                    .hint_text(hint)
                    .frame(Frame::NONE)
                    .margin(Margin::ZERO)
                    .desired_rows(1)
                    .desired_width(f32::INFINITY)
                    .char_limit(LONGEST)
                    // Enter alone sends it.
                    .return_key(KeyboardShortcut::new(Modifiers::SHIFT, Key::Enter));
                ui.add(edit)
            });
            if (shown.content_size.y - self.height).abs() > 0.5 {
                self.height = shown.content_size.y;
                ui.ctx().request_discard("the field has another height");
            }
            shown.inner
        });
        let response = shown.inner;
        response.widget_info(|| {
            WidgetInfo::text_edit(true, self.text.as_str(), self.text.as_str(), "Message")
        });
        if response.has_focus() {
            let stroke = Stroke::new(2.0, colors.focus);
            let kind = egui::StrokeKind::Inside;
            let area = shown.response.rect;
            ui.painter().rect_stroke(area, 18.0, stroke, kind);
        }
        if std::mem::take(&mut self.wants_keyboard) {
            response.request_focus();
            move_cursor(ui, id, self.text.chars().count());
        }
        if response.changed() {
            self.chosen = 0;
            ui.request_repaint();
        }
    }

    fn show_about(&mut self, ui: &mut Ui) {
        let colors = Colors::of(ui.ctx());
        if self.about.is_none() && self.image.is_none() {
            return;
        }
        let frame = Frame::new()
            .fill(colors.fill)
            .corner_radius(16)
            .inner_margin(Margin {
                left: 14,
                right: 4,
                top: 4,
                bottom: 4,
            });
        let stops = frame.show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let label = match self.about {
                        Some(_) => "Cancel",
                        None => "Remove image",
                    };
                    let stops = cross(ui, label, true).clicked();
                    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                        if let Some(about) = &self.about {
                            let text = if about.is_change {
                                "Editing your message"
                            } else if about.text.is_empty() {
                                "Image"
                            } else {
                                &about.text
                            };
                            if !about.name.is_empty() {
                                ui.label(RichText::new(&about.name).font(bold(14.0)));
                            }
                            ui.add(Label::new(RichText::new(text).size(14.0)).truncate());
                        } else if let Some(image) = &self.image {
                            let most = vec2(ui.available_width(), 96.0);
                            let image = Image::new(&image.preview)
                                .fit_to_original_size(1.0)
                                .max_size(most)
                                .corner_radius(8)
                                .alt_text("Your image");
                            ui.add(image);
                        }
                    });
                    stops
                })
                .inner
            })
            .inner
        });
        if stops.inner {
            self.stop();
            self.focus();
        }
        ui.add_space(6.0);
    }

    /// Shows the names that fit what is before the cursor.
    fn offer(&mut self, ui: &mut Ui, field: Id, names: &[&str], below: egui::Rect) {
        let colors = Colors::of(ui.ctx());
        let at = cursor(ui, field).filter(|_| ui.memory(|memory| memory.has_focus(field)));
        let before = at.map(|at| self.text.chars().take(at).collect::<String>());
        let wanted = before.as_deref().and_then(started).map(str::to_lowercase);
        let fits: Vec<String> = names
            .iter()
            .filter(|name| {
                let name = name.to_lowercase();
                // Someone who has written all of it is done.
                (wanted.as_ref()).is_some_and(|wanted| name.starts_with(wanted) && name != *wanted)
            })
            .take(MOST_NAMES)
            .map(|name| (*name).to_owned())
            .collect();
        if fits != self.offered {
            self.offered = fits;
            self.chosen = 0;
        }
        if self.offered.is_empty() {
            return;
        }
        let area = egui::Area::new(Id::unique("names"))
            .order(egui::Order::Foreground)
            .pivot(Align2::LEFT_BOTTOM)
            .fixed_pos(below.left_top() + vec2(42.0, -4.0));
        let mut taken = None;
        area.show(ui.ctx(), |ui| {
            card(colors, 14).inner_margin(4).show(ui, |ui| {
                ui.spacing_mut().item_spacing = Vec2::ZERO;
                for (index, name) in self.offered.iter().enumerate() {
                    let (area, row) = ui.allocate_exact_size(vec2(200.0, 32.0), Sense::click());
                    let is_chosen = index == self.chosen;
                    row.widget_info(|| {
                        WidgetInfo::selected(Role::ListBoxOption, true, is_chosen, name)
                    });
                    if is_chosen || row.hovered() {
                        ui.painter().rect_filled(area, 10.0, colors.fill);
                    }
                    let text = area.with_min_x(area.left() + 12.0);
                    let label = Label::new(name).truncate();
                    ui.put(text, |ui: &mut Ui| {
                        ui.with_layout(Layout::left_to_right(Align::Center), |ui| ui.add(label))
                            .inner
                    });
                    if row.clicked() {
                        taken = Some(index);
                    }
                }
            });
        });
        if let Some(index) = taken {
            self.mention(ui, field, index);
        }
    }

    fn mention(&mut self, ui: &Ui, field: Id, index: usize) {
        let Some(at) = cursor(ui, field) else { return };
        let before: String = self.text.chars().take(at).collect();
        let Some(begun) = started(&before) else {
            return;
        };
        let start = before.len() - begun.len();
        let text = format!("{} ", self.offered[index]);
        self.text.replace_range(start..before.len(), &text);
        let end = before[..start].chars().count() + text.chars().count();
        move_cursor(ui, field, end);
        ui.memory_mut(|memory| memory.request_focus(field));
        self.offered.clear();
    }

    /// Tells the others that this person writes, but not all the time.
    pub fn tell(&mut self, remote: &Remote, has_typed: bool) {
        let is_new = self.told.is_none_or(|told| told.elapsed() > TYPING);
        if has_typed && is_new && !self.text.trim().is_empty() {
            self.told = Some(Instant::now());
            remote.send(ToServer::Typing);
        }
    }

    /// How much is written, to see whether that changes.
    pub fn length(&self) -> usize {
        self.text.len()
    }
}

/// In characters.
fn cursor(ui: &Ui, field: Id) -> Option<usize> {
    let state = TextEditState::load(ui.ctx(), field)?;
    Some(state.cursor.char_range()?.primary.index.into())
}

fn move_cursor(ui: &Ui, field: Id, to: usize) {
    let mut state = TextEditState::load(ui.ctx(), field).unwrap_or_default();
    let range = CCursorRange::one(CCursor::new(to));
    state.cursor.set_char_range(Some(range));
    state.store(ui.ctx(), field);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_at_that_begins_a_word_starts_a_name() {
        assert_eq!(started("Hi @Zoë M"), Some("Zoë M"));
        assert_eq!(started("(@"), Some(""));
        assert_eq!(started("a@b"), None);
        assert_eq!(started("@a\nb"), None);
        assert_eq!(started("no"), None);
    }
}
