//! What the people in one place write to each other: in a desktop, whose apps never see it, or in a
//! room of their team.

use crate::browser;
use crate::composer::Composer;
use crate::images;
use crate::markdown::{Block, Kind, Piece, parse, plain};
use crate::people::People;
use crate::session::Remote;
use crate::ui::{
    Colors, Face, Icon, bold, button, card, color_of, cross, icon_button, opaque, pressed, ring,
    row,
};
use crate::window::{Loaded, Loader};
use egui::{
    Align, Color32, ColorImage, EventFilter, FontId, Frame, Grid, Id, Image, Key, Label, Layout,
    Margin, Modal, Popup, PopupCloseBehavior, Rect, Response, RichText, Role, ScrollArea, Sense,
    Stroke, TextureHandle, TextureOptions, Ui, UiBuilder, Vec2, WidgetInfo, pos2, vec2,
};
use fae_protocol::{Answer, AnswerState, Permission, Said, ToServer};
use std::time::{Duration, Instant};

/// Messages of one person that come this soon after each other are together, in seconds.
const TOGETHER: u64 = 5 * 60;

/// What people can react with.
const REACTIONS: [&str; 16] = [
    "👍", "👎", "👏", "🙏", "🎉", "😂", "😮", "😢", "👀", "✅", "❌", "❓", "💡", "🔥", "🚀", "💯",
];

/// How long a new message shows.
const NOTICE: Duration = Duration::from_secs(6);

/// How large images are in the list, in pixels, and how large when someone opens one.
const SMALL: u32 = 640;
const LARGE: u32 = 4096;

const WIDTH: f32 = 316.0;
const FACE: f32 = 28.0;
/// From the left to where the text of others begins, and how far one's own stays from there.
const INDENT: f32 = FACE + 10.0;
const HIGHEST_IMAGE: f32 = 224.0;

/// Whether it needs a name and a time above it.
fn begins(before: Option<&Said>, said: &Said) -> bool {
    before.is_none_or(|before| {
        before.person != said.person || said.time.saturating_sub(before.time) > TOGETHER
    })
}

/// Whether there is something to read. An agent's message comes before it has an answer.
fn is_ready(said: &Said) -> bool {
    let answer = said.answer.as_ref();
    let is_asking = answer.is_some_and(|one| one.permission.is_some() && one.may_decide);
    let is_working = answer.is_some_and(|one| one.state == AnswerState::Working);
    !said.is_gone && (!is_working || is_asking)
}

/// In one line.
fn brief(said: &Said) -> String {
    let permission = said.answer.as_ref().and_then(|one| one.permission.as_ref());
    if let Some(permission) = permission {
        return format!("Allow this? {}", permission.title);
    }
    let text = plain(&said.text);
    if text.is_empty() {
        "Image".into()
    } else {
        text
    }
}

/// Who is writing, for a person to read.
fn who_writes(names: &[&str]) -> String {
    match names {
        [] => String::new(),
        [one] => format!("{one} is writing"),
        [one, two] => format!("{one} and {two} are writing"),
        _ => "Several people are writing".into(),
    }
}

/// Only the time if it was today.
pub fn when(seconds: u64) -> String {
    let zone = jiff::tz::TimeZone::system();
    let Ok(time) = jiff::Timestamp::from_second(seconds.try_into().unwrap_or(0)) else {
        return String::new();
    };
    let time = time.to_zoned(zone);
    let is_today = time.date() == jiff::Zoned::now().date();
    let form = if is_today { "%H:%M" } else { "%Y-%m-%d %H:%M" };
    time.strftime(form).to_string()
}

#[derive(Default)]
enum Picture {
    #[default]
    None,
    /// Read when someone scrolls to it.
    Waiting,
    Loading,
    Here(TextureHandle),
    Broken,
}

struct Shown {
    said: Said<'static>,
    blocks: Vec<Block>,
    /// This person's number, if it mentions them.
    is_for: Option<u64>,
    when: String,
    picture: Picture,
    /// Whether someone looks at the steps of an agent.
    is_open: bool,
    /// How wide its bubble was, and how high all of it. None if it has changed since.
    width: f32,
    height: Option<f32>,
}

/// Something that a person does with a message.
enum Do {
    React(String, bool),
    Reply,
    Edit,
    Delete,
    GoTo(u64),
    Look,
    Stop,
    Decide(String),
}

/// What to show in the pill when someone writes.
pub struct News {
    /// Where. Empty for the desktop.
    pub room: String,
    pub person: u64,
    pub name: String,
    pub text: String,
    pub is_agent: bool,
    /// It is about the whiteboard, and not a message.
    pub is_board: bool,
    pub until: Instant,
}

impl News {
    /// Someone has begun to draw on the whiteboard.
    pub fn board(person: u64, name: &str) -> Self {
        Self {
            room: String::new(),
            person,
            name: name.to_owned(),
            text: "is using the whiteboard".into(),
            is_agent: false,
            is_board: true,
            until: Instant::now() + NOTICE,
        }
    }
}

#[derive(Default)]
pub struct Chat {
    /// Empty for the desktop.
    pub name: String,
    pub unread: usize,
    /// What is older than this isn't new, in seconds since 1970.
    read_until: u64,
    is_open: bool,
    /// In the order of their numbers.
    all: Vec<Shown>,
    writing: Vec<u64>,
    composer: Composer,
    /// The message that the arrow keys have reached.
    current: Option<u64>,
    /// Whether the keyboard is on what someone can do with that one.
    acts_by_keyboard: bool,
    /// The one whose reactions someone chooses.
    picking: Option<u64>,
    goes_to: Option<u64>,
    goes_to_end: bool,
    /// How far the list scrolled to be there, in the last frame.
    end: f32,
    /// The image that someone looks at.
    looking: Option<(u64, Option<TextureHandle>)>,
}

impl Chat {
    /// A room, after its service has said again what is there. What someone has begun to write stays.
    pub fn of_room(name: String, read_until: u64, old: Option<&mut Self>) -> Self {
        let old = old.map(std::mem::take).unwrap_or_default();
        Self {
            name,
            read_until,
            is_open: old.is_open,
            goes_to_end: true,
            composer: old.composer,
            ..Self::default()
        }
    }

    /// Someone has read all of it. Returns when the last one was written, if there are any.
    pub fn see(&mut self) -> Option<u64> {
        self.unread = 0;
        let last = self.all.last()?.said.time;
        (last > self.read_until).then(|| {
            self.read_until = last;
            last
        })
    }

    /// Returns the last thing that someone else has written and this person hasn't seen.
    pub fn add(&mut self, more: Vec<Said<'static>>, people: &People) -> Option<News> {
        let mut news = None;
        let last = more.last().map(|said| said.number);
        for said in more {
            let old = self.all.iter().find(|one| one.said.number == said.number);
            let is_news = is_ready(&said) && !old.is_some_and(|old| is_ready(&old.said));
            if is_news && said.is_you && Some(said.number) == last {
                self.goes_to_end = true;
            }
            if is_news && !said.is_you && !self.is_open && said.time > self.read_until {
                self.unread += 1;
                news = Some(News {
                    room: self.name.clone(),
                    person: said.person,
                    name: said.name.to_string(),
                    text: brief(&said),
                    is_agent: said.answer.is_some(),
                    is_board: false,
                    until: Instant::now() + NOTICE,
                });
            }
            self.put(said, people);
        }
        news
    }

    /// Adds, changes or removes one.
    fn put(&mut self, mut said: Said<'static>, people: &People) {
        let place = (self.all).binary_search_by_key(&said.number, |one| one.said.number);
        if said.is_gone {
            if let Ok(at) = place {
                self.all.remove(at);
            }
            // The next one may need a name now, and others may quote it.
            self.measure_again();
            return;
        }
        let mut picture = if !said.image.is_empty() {
            Picture::Waiting
        } else if said.has_image {
            Picture::Broken
        } else {
            Picture::None
        };
        let mut is_open = false;
        if let Ok(at) = place {
            let old = &mut self.all[at];
            is_open = old.is_open;
            if said.image.is_empty() && said.has_image {
                said.image = std::mem::take(&mut old.said.image);
                picture = std::mem::take(&mut old.picture);
            }
        }
        let mut shown = Shown {
            when: when(said.time),
            said,
            blocks: Vec::new(),
            is_for: None,
            picture,
            is_open,
            width: 0.0,
            height: None,
        };
        shown.read(people);
        match place {
            Ok(at) => self.all[at] = shown,
            Err(at) => self.all.insert(at, shown),
        }
    }

    fn measure_again(&mut self) {
        self.all.iter_mut().for_each(|one| one.height = None);
    }

    /// The people have changed, and so has whom a message can mention.
    pub fn set_people(&mut self, people: &People) {
        self.all.iter_mut().for_each(|one| one.read(people));
    }

    pub fn set_writing(&mut self, writing: Vec<u64>) {
        self.writing = writing;
    }

    pub fn open(&mut self) {
        self.is_open = true;
        self.goes_to_end = true;
        self.composer.focus();
    }

    pub fn close(&mut self) {
        self.is_open = false;
        self.picking = None;
        self.looking = None;
    }

    pub fn has_loaded(&mut self, context: &egui::Context, loaded: Loaded) {
        let texture =
            |image: ColorImage| context.load_texture("image", image, TextureOptions::LINEAR);
        match loaded {
            Loaded::Small(_, number, image) => {
                let shown = self.all.iter_mut().find(|one| one.said.number == number);
                if let Some(shown) = shown {
                    shown.height = None;
                    shown.picture =
                        image.map_or(Picture::Broken, |one| Picture::Here(texture(one)));
                }
            }
            Loaded::Large(_, number, image) => {
                if let Some((looking, large)) = &mut self.looking
                    && *looking == number
                {
                    *large = image.map(texture);
                }
            }
            Loaded::Attached(file) => {
                if let Some(file) = file {
                    self.composer.attach(context, file);
                }
            }
        }
    }

    /// Returns whether to close it.
    #[expect(clippy::too_many_arguments, reason = "They only pass through here")]
    pub fn draw(
        &mut self,
        ui: &mut Ui,
        title: impl FnOnce(&mut Ui),
        most: f32,
        people: &People,
        remote: &Remote,
        loader: &Loader,
        is_read: bool,
    ) -> bool {
        ui.set_width(WIDTH + 36.0);
        ui.spacing_mut().item_spacing = Vec2::ZERO;
        ui.spacing_mut().interact_size.y = 20.0;
        let margin = |left, right, top, bottom| {
            Frame::new().inner_margin(Margin {
                left,
                right,
                top,
                bottom,
            })
        };
        let head = margin(18, 12, 12, 6).show(ui, |ui| {
            row(ui, 28.0, |ui| {
                title(ui);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    cross(ui, "Close", true).clicked()
                })
                .inner
            })
        });
        let mut closes = head.inner;
        let has_more_open = self.looking.is_some() || Popup::is_any_open(ui.ctx());
        let below = ui
            .data(|data| data.get_temp::<f32>(Id::unique("below")))
            .unwrap_or(68.0);
        let most = (most - head.response.rect.height() - below).max(144.0);
        let mut done = Vec::new();
        let list = ScrollArea::vertical()
            .max_height(most)
            .min_scrolled_height(most)
            .auto_shrink([false, true]);
        let list = if self.goes_to_end {
            list.vertical_scroll_offset(self.end)
        } else {
            list
        };
        let list = list.show(ui, |ui| {
            ui.set_min_height(144.0);
            margin(18, 18, 0, 8).show(ui, |ui| {
                ui.set_width(WIDTH);
                self.messages(ui, people, loader, is_read, &mut done);
            });
        });
        // It stays at the end when something grows, such as an image that has loaded.
        let end = (list.content_size.y - list.inner_rect.height()).max(0.0);
        let is_at_end = self.goes_to_end || list.state.clamped_offset().y >= self.end - 1.0;
        self.goes_to_end = is_at_end && (list.state.clamped_offset().y - end).abs() > 0.5;
        self.end = end;
        if self.goes_to_end {
            ui.ctx().request_discard("there is more to show");
            ui.request_repaint();
        }
        for (number, what) in done {
            self.act(number, what, remote, loader);
        }
        let foot = margin(12, 12, 0, 12).show(ui, |ui| {
            let writing = self.writing.iter();
            let names: Vec<&str> = writing.filter_map(|one| people.name_of(*one)).collect();
            // Its place is always there, so that nothing moves.
            row(ui, 20.0, |ui| {
                ui.add_space(6.0);
                let text = RichText::new(who_writes(&names)).size(13.0);
                let label = Label::new(text.color(Colors::of(ui.ctx()).dim)).truncate();
                ui.add(label);
            });
            let mut names: Vec<&str> = people.others().map(|person| &*person.name).collect();
            names.sort_unstable();
            names.dedup();
            let last = self.all.iter().rfind(|one| one.said.is_you);
            let last = last.map(|one| &one.said);
            let length = self.composer.length();
            closes |= self.composer.draw(ui, &names, last, remote, loader);
            let has_typed = self.composer.length() > length;
            self.composer.tell(remote, has_typed);
        });
        let below = foot.response.rect.height();
        ui.data_mut(|data| data.insert_temp(Id::unique("below"), below));
        self.large(ui);
        closes || !has_more_open && pressed(ui, Key::Escape)
    }

    fn messages(
        &mut self,
        ui: &mut Ui,
        people: &People,
        loader: &Loader,
        is_read: bool,
        done: &mut Vec<(u64, Do)>,
    ) {
        let last = self.all.last().map(|one| one.said.number);
        let current = self
            .current
            .filter(|number| self.all.iter().any(|one| one.said.number == *number))
            .or(last);
        let visible = ui.clip_rect().expand(200.0);
        let pointer = ui.input(|input| input.pointer.hover_pos());
        let pointer = pointer.filter(|place| ui.clip_rect().contains(*place));
        // What someone can do shows for the one that the mouse is on, or the keyboard.
        let mut active = None;
        for index in 0..self.all.len() {
            let (before, rest) = self.all.split_at_mut(index);
            let shown = &mut rest[0];
            let number = shown.said.number;
            let top = ui.cursor().min;
            let is_wanted = self.goes_to == Some(number);
            if let Some(height) = shown.height
                && !is_wanted
                && !is_read
            {
                let area = Rect::from_min_size(top, vec2(WIDTH, height));
                if !visible.intersects(area) {
                    ui.allocate_rect(area, Sense::hover());
                    continue;
                }
            }
            if matches!(shown.picture, Picture::Waiting) {
                shown.picture = Picture::Loading;
                let (name, file) = (self.name.clone(), shown.said.image.clone());
                loader.load(move || Loaded::Small(name, number, images::show(&file, SMALL)));
            }
            let reply = shown.said.reply_to;
            let quoted = before.iter().find(|one| one.said.number == reply);
            let quoted = quoted.map(|one| &one.said);
            let has_head = begins(before.last().map(|one| &one.said), &shown.said);
            let answer = shown.said.answer.is_some();
            let name = shown.said.name.clone();
            let face = people.face(shown.said.person, &name, answer);
            let id = Id::unique(("message", number));
            let area = ui.push_id(number, |ui| {
                ui.vertical(|ui| {
                    ui.set_width(WIDTH);
                    if has_head {
                        ui.add_space(if index == 0 { 0.0 } else { 10.0 });
                    }
                    let mut act = |what| done.push((number, what));
                    draw_message(ui, shown, has_head.then_some(face), quoted, &mut act);
                    ui.add_space(4.0);
                });
                ui.min_rect()
            });
            let area = area.inner;
            shown.height = Some(area.height());
            let sense = if current == Some(number) {
                Sense::focusable_noninteractive()
            } else {
                Sense::hover()
            };
            let response = ui.interact(area, id, sense);
            response.widget_info(|| {
                let said = &shown.said;
                let label = format!("{}, {}: {}", said.name, shown.when, brief(said));
                WidgetInfo::labeled(Role::Label, true, label)
            });
            if response.has_focus() {
                let kind = egui::StrokeKind::Outside;
                let stroke = Stroke::new(2.0, Colors::of(ui.ctx()).focus);
                let area = area.with_max_y(area.bottom() - 4.0);
                ui.painter()
                    .rect_stroke(area.expand(1.0), 8.0, stroke, kind);
            }
            if is_wanted {
                self.goes_to = None;
                response.scroll_to_me(Some(Align::Center));
                self.current = Some(number);
                response.request_focus();
            }
            let has_pointer = pointer.is_some_and(|place| area.contains(place));
            let has_keyboard =
                current == Some(number) && (self.acts_by_keyboard || has_keyboard(ui, id));
            let is_picking = self.picking == Some(number);
            let is_active = has_pointer || has_keyboard && active.is_none();
            if is_picking || is_active && self.picking.is_none() {
                active = Some((index, area, has_head));
            }
        }
        self.acts_by_keyboard = false;
        if let Some((index, area, has_head)) = active {
            self.actions(ui, index, area, has_head, people.is_owner(), done);
        }
        self.move_with_keys(ui, current);
    }

    /// Without a mouse, the arrow keys go through the messages.
    fn move_with_keys(&mut self, ui: &mut Ui, current: Option<u64>) {
        let Some(current) = current else { return };
        let id = |number: u64| Id::unique(("message", number));
        if !ui.memory(|memory| memory.has_focus(id(current))) {
            return;
        }
        let filter = EventFilter {
            vertical_arrows: true,
            ..EventFilter::default()
        };
        ui.memory_mut(|memory| memory.set_focus_lock_filter(id(current), filter));
        let pressed = |key| pressed(ui, key);
        let at = self.all.iter().position(|one| one.said.number == current);
        let Some(at) = at else { return };
        let next = if pressed(Key::ArrowUp) {
            at.saturating_sub(1)
        } else if pressed(Key::ArrowDown) {
            (at + 1).min(self.all.len() - 1)
        } else {
            return;
        };
        if next != at {
            self.goes_to = Some(self.all[next].said.number);
            ui.request_repaint();
        }
    }

    /// What someone can do with a message.
    fn actions(
        &mut self,
        ui: &mut Ui,
        index: usize,
        area: Rect,
        has_head: bool,
        is_owner: bool,
        done: &mut Vec<(u64, Do)>,
    ) {
        let colors = Colors::of(ui.ctx());
        let said = &self.all[index].said;
        let mut all = vec![(Icon::React, "React"), (Icon::Reply, "Reply")];
        if said.is_you {
            all.push((Icon::Edit, "Edit"));
        }
        if said.is_you || is_owner {
            all.push((Icon::Delete, "Delete"));
        }
        let size = vec2(28.0 * all.len() as f32 + 4.0, 32.0);
        // Beside the name, not on it.
        let top = match (index, has_head) {
            (0, _) => area.top(),
            (_, true) => area.top() + 6.0,
            _ => area.top() - 18.0,
        };
        let left = if said.is_you && has_head {
            area.left()
        } else {
            area.right() - size.x
        };
        let area = Rect::from_min_size(pos2(left, top), size);
        let number = said.number;
        let picker = Id::unique("reactions");
        let id = Id::unique(("message", number)).with("actions");
        let place = UiBuilder::new().max_rect(area).scope_id(id);
        ui.scope_builder(place, |ui| {
            // Keeps the messages below from getting the mouse.
            ui.interact(area, id.with("all"), Sense::hover());
            let back = card(colors, 16);
            ui.painter().add(back.paint(area));
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            ui.add_space(2.0);
            ui.horizontal(|ui| {
                ui.add_space(2.0);
                for (icon, label) in all {
                    let button = icon_button(ui, icon, label, 28.0);
                    self.acts_by_keyboard |= has_keyboard(ui, button.id);
                    let is_clicked = button.clicked();
                    match icon {
                        Icon::React => self.pick(ui, &button, picker, number, done),
                        Icon::Reply if is_clicked => done.push((number, Do::Reply)),
                        Icon::Edit if is_clicked => done.push((number, Do::Edit)),
                        Icon::Delete if is_clicked => done.push((number, Do::Delete)),
                        _ => {}
                    }
                }
            });
        });
    }

    /// Shows the reactions to choose from below a message.
    fn pick(
        &mut self,
        ui: &Ui,
        button: &Response,
        picker: Id,
        number: u64,
        done: &mut Vec<(u64, Do)>,
    ) {
        let colors = Colors::of(ui.ctx());
        let mut is_open = self.picking == Some(number);
        let was_open = is_open;
        if button.clicked() {
            is_open = !is_open;
        }
        let popup = Popup::from_response(button)
            .id(picker)
            .open_bool(&mut is_open)
            .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
            .gap(6.0)
            .frame(card(colors, 16).inner_margin(6));
        let mut taken = None;
        popup.show(|ui| {
            Grid::new("reactions").spacing(Vec2::ZERO).show(ui, |ui| {
                for (index, emoji) in REACTIONS.into_iter().enumerate() {
                    let size = Vec2::splat(34.0);
                    let (area, response) = ui.allocate_exact_size(size, Sense::click());
                    response.widget_info(|| WidgetInfo::labeled(Role::Button, true, emoji));
                    if response.hovered() {
                        ui.painter().rect_filled(area, 10.0, colors.fill_more);
                    }
                    let font = FontId::proportional(19.0);
                    let middle = egui::Align2::CENTER_CENTER;
                    let place = area.center();
                    ui.painter().text(place, middle, emoji, font, colors.text);
                    ring(ui, &response, 10.0);
                    if index == 0 && !was_open {
                        response.request_focus();
                    }
                    if response.clicked() {
                        taken = Some(emoji);
                    }
                    if index % 8 == 7 {
                        ui.end_row();
                    }
                }
            });
        });
        if let Some(emoji) = taken {
            is_open = false;
            done.push((number, Do::React(emoji.into(), true)));
        }
        self.picking = is_open.then_some(number);
    }

    fn act(&mut self, number: u64, what: Do, remote: &Remote, loader: &Loader) {
        let Some(shown) = self.all.iter().find(|one| one.said.number == number) else {
            return;
        };
        match what {
            Do::React(emoji, is_on) => remote.send(ToServer::React {
                message: number,
                emoji: &emoji,
                is_on,
            }),
            Do::Reply => self.composer.reply(&shown.said),
            Do::Edit => self.composer.change(&shown.said),
            Do::Delete => remote.send(ToServer::Unsay(number)),
            Do::GoTo(other) => self.goes_to = Some(other),
            Do::Look => {
                self.looking = Some((number, None));
                let name = self.name.clone();
                let file = shown.said.image.clone();
                loader.load(move || Loaded::Large(name, number, images::show(&file, LARGE)));
            }
            // The keyboard was on something that goes away now.
            Do::Stop => {
                remote.send(ToServer::StopAnswer(number));
                self.composer.focus();
            }
            Do::Decide(choice) => {
                remote.send(ToServer::Decide {
                    message: number,
                    choice: &choice,
                });
                self.composer.focus();
            }
        }
    }

    /// Shows an image as large as the window allows.
    fn large(&mut self, ui: &Ui) {
        let Some((_, Some(image))) = &self.looking else {
            return;
        };
        let shown = Modal::new(Id::unique("image"))
            .backdrop_color(Color32::from_black_alpha(170))
            .frame(Frame::NONE)
            .show(ui.ctx(), |ui| {
                let most = ui.ctx().content_rect().size() - Vec2::splat(48.0);
                let pixel = 1.0 / ui.ctx().pixels_per_point();
                let image = Image::new(image)
                    .fit_to_original_size(pixel)
                    .max_size(most)
                    .corner_radius(8)
                    .alt_text("Image")
                    .sense(Sense::click());
                ui.add(image).clicked()
            });
        if shown.inner || shown.should_close() {
            self.looking = None;
        }
    }
}

/// Whether the keyboard is there, or just goes on to what comes next.
fn has_keyboard(ui: &Ui, id: Id) -> bool {
    ui.memory(|memory| memory.has_focus(id) || memory.had_focus_last_frame(id))
}

impl Shown {
    fn read(&mut self, people: &People) {
        let you = people.you();
        let your_name = you.map(|you| &*you.name);
        let names = people.others().map(|person| &*person.name);
        let names = names.chain(your_name);
        self.blocks = parse(&self.said.text, &names.collect::<Vec<_>>());
        let is_you = |piece: &Piece| {
            piece.kind == Kind::Mention && piece.text.strip_prefix('@') == your_name
        };
        let is_for_you = self.blocks.iter().any(|block| match block {
            Block::Code(_) => false,
            Block::Paragraph(pieces) | Block::Quote(pieces) => pieces.iter().any(is_you),
            Block::List { items, .. } => items.iter().flatten().any(is_you),
        });
        let you = you.filter(|_| is_for_you && !self.said.is_you);
        self.is_for = you.map(|you| you.number);
        self.height = None;
    }
}

/// Colors in one's own messages, and in those of others.
#[derive(Clone, Copy)]
struct Ink {
    text: Color32,
    dim: Color32,
    link: Color32,
    code: Color32,
}

fn draw_message(
    ui: &mut Ui,
    shown: &mut Shown,
    face: Option<Face>,
    quoted: Option<&Said>,
    act: &mut impl FnMut(Do),
) {
    let colors = Colors::of(ui.ctx());
    let is_you = shown.said.is_you;
    let own = opaque(color_of(shown.said.person));
    let (left, right) = (ui.max_rect().left(), ui.max_rect().left() + WIDTH);
    if let Some(face) = face {
        let top = ui.cursor().top();
        let name = if is_you { "You" } else { &shown.said.name };
        let name = RichText::new(name).font(bold(15.0));
        let time = RichText::new(&shown.when).size(13.0).color(colors.dim);
        if is_you {
            row(ui, 20.0, |ui| {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(time);
                    ui.add_space(8.0);
                    ui.label(name);
                });
            });
        } else {
            let area = Rect::from_min_size(pos2(left, top), Vec2::splat(FACE));
            face.paint(ui.painter(), area);
            row(ui, 20.0, |ui| {
                ui.add_space(INDENT);
                ui.label(name);
                ui.add_space(8.0);
                ui.label(time);
            });
        }
        ui.add_space(4.0);
    }
    let ink = if is_you {
        Ink {
            text: Color32::WHITE,
            dim: Color32::from_white_alpha(210),
            link: Color32::WHITE,
            code: Color32::from_black_alpha(56),
        }
    } else {
        Ink {
            text: colors.text,
            dim: colors.dim,
            link: colors.focus,
            code: colors.fill_more,
        }
    };
    let most = WIDTH - INDENT;
    let x = if is_you {
        // As wide as it was in the last frame.
        right - if shown.width > 0.0 { shown.width } else { most }
    } else {
        left + INDENT
    };
    let place = Rect::from_min_size(pos2(x, ui.cursor().top()), vec2(most, f32::INFINITY));
    let mut frame = Frame::new()
        .fill(if is_you { own } else { colors.fill })
        .corner_radius(16)
        .inner_margin(Margin::symmetric(12, 7));
    if let Some(you) = shown.is_for {
        frame = frame.stroke(Stroke::new(2.0, opaque(color_of(you))));
    }
    let bubble = ui.scope_builder(UiBuilder::new().max_rect(place), |ui| {
        frame
            .show(ui, |ui| {
                ui.set_max_width(most - 24.0);
                ui.visuals_mut().override_text_color = Some(ink.text);
                ui.style_mut().interaction.selectable_labels = true;
                draw_content(ui, shown, ink, quoted, act);
            })
            .response
            .rect
    });
    let width = bubble.inner.width();
    if is_you && (width - shown.width).abs() > 0.5 {
        shown.width = width;
        ui.ctx().request_discard("the message has another width");
    }
    if !shown.said.reactions.is_empty() {
        draw_reactions(ui, shown, act);
    }
}

fn draw_content(
    ui: &mut Ui,
    shown: &mut Shown,
    ink: Ink,
    quoted: Option<&Said>,
    act: &mut impl FnMut(Do),
) {
    let mut is_first = true;
    // Apart from what is above it.
    let mut next = |ui: &mut Ui| {
        if !std::mem::take(&mut is_first) {
            ui.add_space(6.0);
        }
    };
    if shown.said.reply_to > 0 {
        next(ui);
        if draw_quote(ui, ink, quoted) {
            act(Do::GoTo(shown.said.reply_to));
        }
    }
    if !matches!(shown.picture, Picture::None) {
        next(ui);
        if draw_picture(ui, shown, ink) {
            act(Do::Look);
        }
    }
    for block in &shown.blocks {
        next(ui);
        draw_block(ui, block, ink);
    }
    let number = shown.said.number;
    let name = &shown.said.name;
    if let Some(answer) = &shown.said.answer {
        draw_answer(
            ui,
            answer,
            (number, name),
            &mut shown.is_open,
            ink,
            &mut next,
            act,
        );
    }
    if shown.said.has_changed {
        ui.label(RichText::new("edited").size(12.0).color(ink.dim));
    }
}

/// What a message answers. Returns whether to go there.
fn draw_quote(ui: &mut Ui, ink: Ink, quoted: Option<&Said>) -> bool {
    let small = |text: &str| RichText::new(text).size(13.0).color(ink.dim);
    let content = ui.horizontal(|ui| {
        ui.add_space(13.0);
        ui.vertical(|ui| {
            ui.style_mut().interaction.selectable_labels = false;
            let Some(quoted) = quoted else {
                ui.label(small("This message is gone"));
                return;
            };
            let name = if quoted.is_you { "You" } else { &quoted.name };
            ui.label(small(name).font(bold(13.0)));
            ui.add(Label::new(small(&brief(quoted))).truncate());
        });
    });
    let area = content.response.rect;
    let bar = Rect::from_min_size(area.min, vec2(3.0, area.height()));
    ui.painter().rect_filled(bar, 0.0, ink.dim);
    if quoted.is_none() {
        return false;
    }
    let response = ui.interact(area, ui.scope_id().with("quote"), Sense::click());
    response.widget_info(|| WidgetInfo::labeled(Role::Button, true, "Show the message"));
    ring(ui, &response, 2.0);
    response.clicked()
}

/// Returns whether to show it larger.
fn draw_picture(ui: &mut Ui, shown: &Shown, ink: Ink) -> bool {
    match &shown.picture {
        Picture::Here(image) => {
            let most = vec2(ui.available_width(), HIGHEST_IMAGE);
            let image = Image::new(image)
                .fit_to_original_size(1.0)
                .max_size(most)
                .corner_radius(10)
                .sense(Sense::click());
            let response = ui.add(image);
            let label = format!("Image from {}", shown.said.name);
            response.widget_info(|| WidgetInfo::labeled(Role::Button, true, &label));
            ring(ui, &response, 10.0);
            response.clicked()
        }
        Picture::Broken => {
            let text = RichText::new("This image is no longer available").color(ink.dim);
            ui.label(text);
            false
        }
        _ => {
            ui.allocate_space(vec2(ui.available_width(), 120.0));
            false
        }
    }
}

fn draw_block(ui: &mut Ui, block: &Block, ink: Ink) {
    match block {
        Block::Paragraph(pieces) => draw_pieces(ui, pieces, ink),
        Block::Quote(pieces) => {
            let content = ui.horizontal(|ui| {
                ui.add_space(13.0);
                ui.vertical(|ui| {
                    draw_pieces(
                        ui,
                        pieces,
                        Ink {
                            text: ink.dim,
                            ..ink
                        },
                    )
                });
            });
            let area = content.response.rect;
            let bar = Rect::from_min_size(area.min, vec2(3.0, area.height()));
            ui.painter().rect_filled(bar, 0.0, ink.dim);
        }
        Block::Code(text) => draw_code(ui, text, ink),
        Block::List { is_numbered, items } => {
            for (index, item) in items.iter().enumerate() {
                ui.horizontal(|ui| {
                    let mark = if *is_numbered {
                        format!("{}.", index + 1)
                    } else {
                        "•".to_owned()
                    };
                    let (area, _) = ui.allocate_exact_size(vec2(20.0, 20.0), Sense::hover());
                    let place = area.right_center() - vec2(6.0, 0.0);
                    let font = FontId::proportional(15.0);
                    let right = egui::Align2::RIGHT_CENTER;
                    ui.painter().text(place, right, mark, font, ink.text);
                    ui.vertical(|ui| draw_pieces(ui, item, ink));
                });
            }
        }
    }
}

fn draw_code(ui: &mut Ui, text: &str, ink: Ink) {
    let frame = Frame::new()
        .fill(ink.code)
        .corner_radius(5)
        .inner_margin(Margin::symmetric(10, 8));
    frame.show(ui, |ui| {
        ui.add(Label::new(RichText::new(text).monospace().size(13.0)).wrap());
    });
}

fn draw_pieces(ui: &mut Ui, pieces: &[Piece], ink: Ink) {
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = Vec2::ZERO;
        for Piece { kind, text } in pieces {
            let plain = RichText::new(text).color(ink.text);
            let text = match kind {
                Kind::Text => plain,
                Kind::Code => plain.monospace().size(13.0).background_color(ink.code),
                Kind::Strong | Kind::Mention => plain.font(bold(15.0)),
                Kind::Emphasis => plain.italics(),
                Kind::Struck => plain.strikethrough(),
                Kind::Link => {
                    let link = plain.color(ink.link).underline();
                    let response = ui.add(Label::new(link).sense(Sense::click()));
                    response.widget_info(|| WidgetInfo::labeled(Role::Link, true, text));
                    ring(ui, &response, 2.0);
                    if response
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .clicked()
                    {
                        browser::open(text);
                    }
                    continue;
                }
            };
            ui.label(text);
        }
    });
}

/// What an agent has done, is doing and wants to do.
fn draw_answer(
    ui: &mut Ui,
    answer: &Answer,
    (number, name): (u64, &str),
    is_open: &mut bool,
    ink: Ink,
    next: &mut impl FnMut(&mut Ui),
    act: &mut impl FnMut(Do),
) {
    let is_working = answer.state == AnswerState::Working;
    if let Some((last, _)) = answer.steps.last() {
        next(ui);
        let text = match answer.steps.len() {
            _ if is_working => last.to_string(),
            1 => "1 step".into(),
            count => format!("{count} steps"),
        };
        draw_steps(ui, &text, answer, is_open, ink);
    }
    if let Some(permission) = &answer.permission {
        next(ui);
        draw_permission(ui, permission, name, answer.may_decide);
        if answer.may_decide {
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = Vec2::splat(4.0);
                for choice in &permission.choices {
                    if button(ui, &choice.name, choice.is_yes, vec2(0.0, 30.0)).clicked() {
                        act(Do::Decide(choice.id.to_string()));
                    }
                }
            });
        }
    } else if is_working {
        next(ui);
        let height = if answer.may_decide { 30.0 } else { 20.0 };
        row(ui, height, |ui| {
            draw_work(ui, &format!("{name} is working"), ink);
            if answer.may_decide {
                ui.add_space(12.0);
                if button(ui, "Stop", false, vec2(0.0, 30.0)).clicked() {
                    act(Do::Stop);
                }
            }
        });
    }
    if answer.state == AnswerState::Stopped {
        ui.push_id(number, |ui| {
            ui.label(RichText::new("Stopped").size(12.0).color(ink.dim));
        });
    }
}

fn draw_steps(ui: &mut Ui, text: &str, answer: &Answer, is_open: &mut bool, ink: Ink) {
    let content = ui.horizontal(|ui| {
        ui.style_mut().interaction.selectable_labels = false;
        let (area, _) = ui.allocate_exact_size(vec2(14.0, 18.0), Sense::hover());
        let middle = area.left_center() + vec2(4.0, 0.0);
        let corners = if *is_open {
            [vec2(-4.0, -2.5), vec2(4.0, -2.5), vec2(0.0, 3.5)]
        } else {
            [vec2(-2.5, -4.0), vec2(3.5, 0.0), vec2(-2.5, 4.0)]
        };
        let corners = corners.map(|corner| middle + corner).to_vec();
        let shape = egui::Shape::convex_polygon(corners, ink.dim, Stroke::NONE);
        ui.painter().add(shape);
        let text = RichText::new(text).size(13.0).color(ink.dim);
        ui.add(Label::new(text).wrap());
    });
    let id = ui.scope_id().with("steps");
    let response = ui.interact(content.response.rect, id, Sense::click());
    response.widget_info(|| WidgetInfo::selected(Role::Button, true, *is_open, text));
    ring(ui, &response, 4.0);
    if response.clicked() {
        *is_open = !*is_open;
        ui.request_repaint();
    }
    if !*is_open {
        return;
    }
    for (title, state) in &answer.steps {
        let has_failed = *state == AnswerState::Failed;
        let (text, color) = if has_failed {
            (format!("{title} (failed)"), Colors::of(ui.ctx()).problem)
        } else {
            (title.to_string(), ink.dim)
        };
        ui.horizontal(|ui| {
            ui.add_space(14.0);
            ui.add(Label::new(RichText::new(text).size(13.0).color(color)).wrap());
        });
    }
}

fn draw_permission(ui: &mut Ui, permission: &Permission, name: &str, may_decide: bool) {
    let colors = Colors::of(ui.ctx());
    let frame = Frame::new()
        .fill(colors.panel)
        .corner_radius(12)
        .inner_margin(Margin::symmetric(12, 10));
    frame.show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.add(Label::new(format!("{name} asks for permission")).wrap());
        ui.add(Label::new(RichText::new(&*permission.title).font(bold(15.0))).wrap());
        if !permission.detail.is_empty() && permission.detail != permission.title {
            ui.add_space(8.0);
            let frame = Frame::new()
                .fill(colors.fill)
                .corner_radius(5)
                .inner_margin(Margin::symmetric(10, 8));
            frame.show(ui, |ui| {
                ui.set_width(ui.available_width());
                ScrollArea::vertical().max_height(128.0).show(ui, |ui| {
                    let text = RichText::new(&*permission.detail).monospace().size(13.0);
                    ui.add(Label::new(text).wrap());
                });
            });
        }
        if !may_decide {
            ui.add_space(4.0);
            let note = "Whoever asked, or the owner, decides";
            ui.label(RichText::new(note).size(12.0).color(colors.dim));
        }
    });
}

/// Three dots that take turns.
fn draw_work(ui: &mut Ui, label: &str, ink: Ink) {
    let (area, response) = ui.allocate_exact_size(vec2(29.0, 20.0), Sense::hover());
    response.widget_info(|| WidgetInfo::labeled(Role::ProgressIndicator, true, label));
    let time = ui.input(|input| input.time);
    for dot in 0..3 {
        let turn = (time / 1.2 - f64::from(dot) / 6.0).rem_euclid(1.0) as f32;
        let bright = (1.0 - (turn - 0.25).abs() * 4.0).max(0.0);
        let color = ink.text.gamma_multiply(0.3 + 0.7 * bright);
        let place = area.left_center() + vec2(3.5 + 11.0 * dot as f32, 0.0);
        ui.painter().circle_filled(place, 3.5, color);
    }
    // More often would only use energy.
    ui.request_repaint_after(Duration::from_millis(66));
}

fn draw_reactions(ui: &mut Ui, shown: &Shown, act: &mut impl FnMut(Do)) {
    let colors = Colors::of(ui.ctx());
    ui.add_space(4.0);
    let layout = if shown.said.is_you {
        Layout::right_to_left(Align::Min)
    } else {
        Layout::left_to_right(Align::Min)
    };
    let size = vec2(WIDTH, 26.0);
    ui.allocate_ui_with_layout(size, layout.with_main_wrap(true), |ui| {
        ui.set_min_width(WIDTH);
        ui.spacing_mut().item_spacing = Vec2::splat(4.0);
        if !shown.said.is_you {
            ui.add_space(INDENT);
        }
        for one in &shown.said.reactions {
            let text = format!("{} {}", one.emoji, one.names.len());
            let galley = (ui.painter()).layout_no_wrap(text, bold(13.0), colors.text);
            let size = vec2(galley.size().x + 16.0, 26.0);
            let (area, response) = ui.allocate_exact_size(size, Sense::click());
            let names = one.names.join(", ");
            response.widget_info(|| {
                let label = format!("{} {names}", one.emoji);
                WidgetInfo::selected(Role::Button, true, one.is_yours, label)
            });
            let fill = if response.hovered() {
                colors.fill_more
            } else {
                colors.fill
            };
            let edge = if one.is_yours {
                Stroke::new(1.5, colors.focus)
            } else {
                Stroke::NONE
            };
            let kind = egui::StrokeKind::Inside;
            ui.painter().rect(area, 13.0, fill, edge, kind);
            let place = area.center() - galley.size() / 2.0;
            ui.painter().galley(place, galley, colors.text);
            ring(ui, &response, 13.0);
            if response.on_hover_text(names).clicked() {
                act(Do::React(one.emoji.to_string(), !one.is_yours));
            }
        }
    });
}
