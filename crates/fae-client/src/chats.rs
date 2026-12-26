//! Where people write to each other: in the desktop, and in the rooms of their teams, which stay
//! when the desktop ends.

use crate::chat::{Chat, Leaves, News, Room as Space};
use crate::kept;
use crate::people::People;
use crate::session::{Event, Remote};
use crate::settings::ChatPlace;
use crate::ui::{Colors, Icon, bold, card, icon_button, ring};
use crate::window::{Loaded, Loader};
use egui::{Align2, Context, FontId, Popup, Rect, Role, Sense, Stroke, Ui, WidgetInfo, pos2, vec2};
use fae_protocol::Said;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

const ROW: f32 = 32.0;

#[derive(Default)]
pub struct Chats {
    /// Whether this person may chat in the desktop.
    pub is_allowed: bool,
    /// Whether someone else is in the desktop.
    pub has_others: bool,
    pub news: Option<News>,
    pub desktop: Chat,
    /// Which service the rooms belong to.
    service: String,
    rooms: Vec<Room>,
    /// The name of the one that shows. Empty for the desktop.
    current: String,
    is_open: bool,
}

struct Room {
    chat: Chat,
    people: People,
    remote: Remote,
}

impl Chats {
    /// The desktop is only one of them while there is someone to talk to.
    fn all(&self) -> impl Iterator<Item = &Chat> {
        let desktop = (self.is_allowed && self.has_others).then_some(&self.desktop);
        desktop
            .into_iter()
            .chain(self.rooms.iter().map(|room| &room.chat))
    }

    /// Whether there is anywhere to write.
    pub fn is_useful(&self) -> bool {
        self.all().next().is_some()
    }

    pub fn unread(&self) -> usize {
        self.all().map(|chat| chat.unread).sum()
    }

    fn room(&mut self, name: &str) -> Option<&mut Room> {
        self.rooms.iter_mut().find(|room| room.chat.name == name)
    }

    fn chat(&mut self, name: &str) -> Option<&mut Chat> {
        if name.is_empty() {
            return Some(&mut self.desktop);
        }
        self.room(name).map(|room| &mut room.chat)
    }

    /// What was written in the rooms comes after this, also what was there before.
    pub fn set_rooms(&mut self, service: String, names: Vec<String>, remote: &Remote) {
        let now = SystemTime::now().duration_since(UNIX_EPOCH);
        let now = now.map_or(0, |now| now.as_secs());
        let mut old = std::mem::take(&mut self.rooms);
        let rooms = names.into_iter().map(|name| {
            let old = old.iter_mut().find(|room| room.chat.name == name);
            // Who has never been here before doesn't have to read everything.
            let read_until = kept::read_until(&service, &name).unwrap_or_else(|| {
                kept::remember_read(&service, &name, now);
                now
            });
            Room {
                people: People::default(),
                remote: remote.in_room(&name),
                chat: Chat::of_room(name, read_until, old.map(|room| &mut room.chat)),
            }
        });
        self.rooms = rooms.collect();
        self.service = service;
        self.seen();
    }

    /// Something has happened in a room. Returns whether someone has written something new.
    pub fn hear(&mut self, context: &Context, name: &str, event: Event) -> bool {
        let Some(room) = self.room(name) else {
            return false;
        };
        match event {
            Event::People(people) => {
                room.people.set(context, people);
                room.chat.set_people(&room.people);
            }
            Event::Writing(writing) => room.chat.set_writing(writing),
            Event::Said(said) => {
                let news = room.chat.add(said, &room.people);
                return self.show_news(news);
            }
            _ => {}
        }
        false
    }

    /// The same for the desktop.
    pub fn add_said(&mut self, said: Vec<Said<'static>>, people: &People) -> bool {
        let news = self.desktop.add(said, people);
        self.show_news(news)
    }

    fn show_news(&mut self, news: Option<News>) -> bool {
        self.seen();
        let is_new = news.is_some();
        self.news = news.or(self.news.take());
        is_new
    }

    /// Someone has read everything in the one that shows.
    fn seen(&mut self) {
        if !self.is_open {
            return;
        }
        let name = std::mem::take(&mut self.current);
        if let Some(chat) = self.chat(&name)
            && let Some(time) = chat.see()
            && !name.is_empty()
        {
            kept::remember_read(&self.service, &name, time);
        }
        self.current = name;
    }

    pub fn open(&mut self) {
        self.is_open = true;
        let news = self.news.take().filter(|news| !news.is_board);
        if let Some(news) = news {
            self.current = news.room;
        }
        let name = std::mem::take(&mut self.current);
        self.enter(name);
    }

    /// Shows another one, or the first if that one is gone.
    fn enter(&mut self, name: String) {
        let current = self.current.clone();
        if let Some(chat) = self.chat(&current) {
            chat.close();
        }
        let is_there = self.all().any(|chat| chat.name == name);
        let first = self.all().next().map(|chat| chat.name.clone());
        self.current = if is_there {
            name
        } else {
            first.unwrap_or_default()
        };
        let current = self.current.clone();
        if let Some(chat) = self.chat(&current) {
            chat.open();
        }
        self.seen();
    }

    pub fn close(&mut self) {
        self.is_open = false;
        let current = self.current.clone();
        if let Some(chat) = self.chat(&current) {
            chat.close();
        }
    }

    /// Forgets a new message after a while. Returns whether that changes something.
    pub fn fade(&mut self) -> bool {
        let now = Instant::now();
        self.news.take_if(|news| news.until <= now).is_some()
    }

    pub fn next_fade(&self) -> Option<Instant> {
        self.news.as_ref().map(|news| news.until)
    }

    pub fn has_loaded(&mut self, context: &Context, loaded: Loaded) {
        let name = match &loaded {
            Loaded::Small(room, ..) | Loaded::Large(room, ..) => room.clone(),
            Loaded::Attached(_) => self.current.clone(),
        };
        if let Some(chat) = self.chat(&name) {
            chat.has_loaded(context, loaded);
        }
    }

    /// `place` is where the chat is, if there is a choice.
    #[expect(clippy::too_many_arguments)]
    pub fn draw(
        &mut self,
        ui: &mut Ui,
        space: Space,
        place: Option<&mut ChatPlace>,
        people: &People,
        remote: &Remote,
        loader: &Loader,
        is_read: bool,
    ) -> Leaves {
        if !self.all().any(|chat| chat.name == self.current) {
            let name = std::mem::take(&mut self.current);
            self.enter(name);
        }
        let has_rooms = !self.rooms.is_empty();
        let offers = self.all().map(|chat| (chat.name.clone(), chat.unread));
        let offers: Vec<_> = offers.collect();
        let current = self.current.clone();
        let mut chosen = None;
        let title = |ui: &mut Ui| {
            if has_rooms {
                chosen = choose(ui, &offers, &current);
            } else {
                ui.label(egui::RichText::new("Chat").font(bold(15.0)));
            }
        };
        let menu = |ui: &mut Ui| {
            if let Some(place) = place {
                choose_place(ui, place);
            }
        };
        let leaves = if self.current.is_empty() {
            let chat = &mut self.desktop;
            chat.draw(ui, title, menu, space, people, remote, loader, is_read)
        } else if let Some(room) = self.room(&current) {
            let Room {
                chat,
                people,
                remote,
            } = room;
            chat.draw(ui, title, menu, space, people, remote, loader, is_read)
        } else {
            Leaves::Chat
        };
        if let Some(name) = chosen {
            self.enter(name);
            ui.request_repaint();
        }
        leaves
    }
}

const PLACES: [(ChatPlace, Icon, &str); 4] = [
    (ChatPlace::Right, Icon::DockRight, "Right"),
    (ChatPlace::Left, Icon::DockLeft, "Left"),
    (ChatPlace::Bottom, Icon::DockBottom, "Bottom"),
    (ChatPlace::Window, Icon::Window, "Separate window"),
];

/// A button that opens the places where the chat can be.
fn choose_place(ui: &mut Ui, place: &mut ChatPlace) {
    let colors = Colors::of(ui.ctx());
    let now = PLACES.iter().find(|one| one.0 == *place);
    let icon = now.map_or(Icon::DockRight, |one| one.1);
    let button = icon_button(ui, icon, "Move the chat", 28.0);
    let popup = Popup::menu(&button)
        .gap(6.0)
        .frame(card(colors, 14).inner_margin(6));
    popup.show(|ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        for (one, icon, label) in PLACES {
            let (area, response) = ui.allocate_exact_size(vec2(180.0, ROW), Sense::click());
            let is_current = one == *place;
            response
                .widget_info(|| WidgetInfo::selected(Role::MenuItemRadio, true, is_current, label));
            if response.hovered() || is_current {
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
            if response.clicked() {
                *place = one;
            }
        }
    });
}

fn title_of(name: &str) -> &str {
    if name.is_empty() {
        "This desktop"
    } else {
        name
    }
}

/// The name of the one that shows. It opens a list of all.
fn choose(ui: &mut Ui, offers: &[(String, usize)], current: &str) -> Option<String> {
    let colors = Colors::of(ui.ctx());
    let galley = |ui: &Ui, text: &str, font: FontId, most: f32| {
        let mut job = egui::text::LayoutJob::simple_singleline(text.into(), font, colors.text);
        job.wrap = egui::text::TextWrapping::truncate_at_width(most);
        ui.painter().layout_job(job)
    };
    let name = galley(ui, title_of(current), bold(15.0), 220.0);
    let has_news = offers.iter().any(|(_, unread)| *unread > 0);
    let wide = name.size().x + 20.0 + if has_news { 14.0 } else { 0.0 };
    let (area, button) = ui.allocate_exact_size(vec2(wide, 24.0), Sense::click());
    button.widget_info(|| {
        let label = format!("Room: {}", title_of(current));
        WidgetInfo::labeled(Role::ComboBox, true, label)
    });
    let around = area.expand2(vec2(8.0, 0.0));
    if button.hovered() {
        ui.painter().rect_filled(around, 8.0, colors.fill);
    }
    if button.has_focus() {
        let stroke = Stroke::new(2.0, colors.focus);
        let kind = egui::StrokeKind::Outside;
        ui.painter().rect_stroke(around, 8.0, stroke, kind);
    }
    let middle = area.center().y;
    let place = pos2(area.left(), middle - name.size().y / 2.0);
    let arrow = pos2(area.left() + name.size().x + 12.0, middle);
    ui.painter().galley(place, name, colors.text);
    let points = [(-4.0, -1.5), (0.0, 2.5), (4.0, -1.5)];
    let points = points.map(|(x, y)| arrow + vec2(x, y)).to_vec();
    ui.painter().line(points, Stroke::new(1.5, colors.dim));
    if has_news {
        let dot = arrow + vec2(14.0, 0.0);
        ui.painter().circle_filled(dot, 4.0, colors.focus);
    }
    let mut chosen = None;
    let popup = Popup::menu(&button)
        .gap(6.0)
        .frame(card(colors, 14).inner_margin(6));
    popup.show(|ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        for (name, unread) in offers {
            let (area, response) = ui.allocate_exact_size(vec2(240.0, ROW), Sense::click());
            let is_current = name == current;
            let label = match unread {
                0 => title_of(name).to_owned(),
                unread => format!("{} ({unread})", title_of(name)),
            };
            response.widget_info(|| {
                WidgetInfo::selected(Role::MenuItemRadio, true, is_current, &label)
            });
            if response.hovered() || is_current {
                let fill = if response.hovered() {
                    colors.fill_more
                } else {
                    colors.fill
                };
                ui.painter().rect_filled(area, 8.0, fill);
            }
            let font = if *unread > 0 {
                bold(15.0)
            } else {
                FontId::proportional(15.0)
            };
            let text = galley(ui, title_of(name), font, area.width() - 52.0);
            let place = pos2(area.left() + 10.0, area.center().y - text.size().y / 2.0);
            ui.painter().galley(place, text, colors.text);
            if *unread > 0 {
                let pill = Rect::from_center_size(
                    pos2(area.right() - 20.0, area.center().y),
                    vec2(24.0, 18.0),
                );
                ui.painter().rect_filled(pill, 9.0, colors.focus);
                ui.painter().text(
                    pill.center(),
                    Align2::CENTER_CENTER,
                    unread.min(&99),
                    bold(12.0),
                    egui::Color32::WHITE,
                );
            }
            ring(ui, &response, 8.0);
            if response.clicked() {
                chosen = Some(name.clone());
            }
        }
    });
    chosen.filter(|name| name != current)
}
