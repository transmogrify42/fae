//! The strip with the clipboard history, at the bottom of the desktop. The place to search always
//! has the keyboard, so typing searches, and the arrow keys go from card to card.

use crate::glass::Pane;
use crate::history::{Card, Cards, Group, NOW, News, State, Wish};
use crate::styled::{Mark, Styled};
use crate::typefaces::Typefaces;
use crate::ui::{Icon, bold, opaque};
use aws_lc_rs::rand;
use egui::epaint::{Mesh, RectShape};
use egui::text::{CCursor, CCursorRange, CharIndex, LayoutJob, TextFormat, TextWrapping};
use egui::{
    Align, Align2, Area, Color32, Context, CornerRadius, EventFilter, FontFamily, FontId, Frame,
    Galley, Id, Key, Modifiers, Order, Pos2, Rect, Response, Role, ScrollArea, Sense, Shadow,
    Stroke, StrokeKind, TextEdit, TextureHandle, TextureOptions, Ui, UiBuilder, Vec2, WidgetInfo,
    pos2, vec2,
};
use fae_clippings::{Block, Face, Look, Run, typefaces_of};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

/// How high the strip is, and what is above the cards. On a low screen, some of the desktop is
/// still there to see.
const HEIGHT: f32 = 276.0;
const NAV: f32 = 48.0;
/// While there is only a code to see.
const CODE_HEIGHT: f32 = 152.0;
const LOW_SCREEN: f32 = 480.0;
const LOW_HEIGHT: f32 = 220.0;
const LOW_NAV: f32 = 42.0;

const EDGE: f32 = 20.0;
const CARD: Vec2 = vec2(204.0, 192.0);
const BAND: f32 = 50.0;
const GAP: f32 = 16.0;
const RADIUS: u8 = 18;
/// From the edge of a card to what is on it.
const PAD: f32 = 15.0;

/// Of a button above the cards, and of the place to search.
const BUTTON: f32 = 34.0;
const ROUND: f32 = BUTTON / 2.0;
const SEARCH: f32 = 340.0;
const LONGEST_NAME: f32 = 170.0;

const EDITOR: Vec2 = vec2(620.0, 400.0);
/// How far it covers the strip, which has nothing there then.
const OVERLAP: f32 = 32.0;
const ARROW: Vec2 = vec2(36.0, 15.0);

const MENU: f32 = 200.0;
const ITEM: f32 = 34.0;

/// More than fits on a card.
const SHOWN: usize = 900;

/// White dots and black text are both easy to tell from these.
const COLORS: [(&str, &str); 8] = [
    ("Orange", "#ff9f1a"),
    ("Pink", "#f0386b"),
    ("Green", "#24b35f"),
    ("Blue", "#2f80ff"),
    ("Purple", "#a259e6"),
    ("Teal", "#12a5b5"),
    ("Yellow", "#c98a00"),
    ("Gray", "#8a8f98"),
];

/// Under what comes from nobody knows which app.
const NEUTRAL: Color32 = Color32::from_rgb(0x3d, 0x40, 0x48);
const MAIN: Color32 = Color32::from_rgb(0x0a, 0x6c, 0xff);

struct Colors {
    /// Labels stay readable over black and over white.
    glass: Color32,
    /// Where nothing blurs what is behind.
    solid: Color32,
    paper: Color32,
    text: Color32,
    /// Softer, for longer text on paper.
    ink: Color32,
    dim: Color32,
    fill: Color32,
    focus: Color32,
    rim: Color32,
    mark: Color32,
    line: Color32,
}

impl Colors {
    fn of(context: &Context) -> Self {
        let clear = Color32::from_rgba_unmultiplied;
        if context.global_style().visuals.dark_mode {
            Self {
                glass: clear(20, 16, 27, 143),
                solid: opaque(0x26252c),
                paper: opaque(0x26252c),
                text: opaque(0xf7f5fa),
                ink: opaque(0xd9d5df),
                dim: opaque(0xcfc8d8),
                fill: clear(255, 255, 255, 41),
                focus: opaque(0x7fbaff),
                rim: clear(255, 255, 255, 51),
                mark: opaque(0x7a5d00),
                line: opaque(0x45424d),
            }
        } else {
            Self {
                glass: clear(250, 246, 252, 128),
                solid: Color32::WHITE,
                paper: Color32::WHITE,
                text: opaque(0x17141b),
                ink: opaque(0x34303a),
                dim: opaque(0x3a3442),
                fill: clear(40, 10, 60, 26),
                focus: MAIN,
                rim: clear(255, 255, 255, 191),
                mark: opaque(0xffdf6b),
                line: opaque(0xe6e3ea),
            }
        }
    }
}

#[derive(Default)]
pub struct Strip {
    pub state: State,
    cards: Arc<Cards>,
    /// What is on this computer's clipboard.
    now: Option<Arc<Card>>,
    /// What to do, for the thread that has the history.
    pub wishes: Vec<Wish>,
    /// What this looks like behind everything that egui draws.
    pub panes: Vec<Pane>,
    /// The id of a group. Empty for everything.
    group: String,
    query: String,
    is_searching: bool,
    /// The cards of the group, or those that were found.
    shown: Vec<Arc<Card>>,
    /// The id of the card that Enter pastes, and where it is.
    chosen: String,
    has_chosen: bool,
    chosen_area: Option<Rect>,
    /// The keyboard has gone there, and someone wants to see it.
    follows: bool,
    /// The group whose name is being written.
    naming: Option<(String, String)>,
    menu: Option<Menu>,
    editor: Option<Editor>,
    /// Pictures and icons that have been there to see, by their ids. The number says which one it is.
    textures: HashMap<String, (u64, Option<TextureHandle>)>,
    typefaces: Rc<RefCell<Typefaces>>,
    is_new: bool,
}

struct Menu {
    /// Its left lower corner.
    corner: Pos2,
    items: Vec<Item>,
    /// Which one has the keyboard.
    at: usize,
    is_new: bool,
}

struct Item {
    text: String,
    color: Option<Color32>,
    /// Whether it is on, if it can be.
    is_on: Option<bool>,
    /// There is a line above it.
    is_first: bool,
    act: Act,
}

#[derive(Clone)]
enum Act {
    Paste(String),
    Edit(String),
    PutInto(String, String, bool),
    /// For this card, if there is one.
    NewGroup(Option<String>),
    Delete(String),
    Rename(String),
    Paint(String, &'static str),
    DeleteGroup(String),
}

struct Editor {
    id: String,
    text: Styled,
    is_terminal: bool,
    is_new: bool,
}

/// What it takes to draw a card.
struct Ink<'a> {
    colors: &'a Colors,
    words: &'a [String],
    typefaces: Rc<RefCell<Typefaces>>,
}

impl Strip {
    pub fn open(&mut self) {
        self.now = None;
        self.group.clear();
        self.stop_searching();
        self.wishes.push(Wish::Look(true));
        self.is_new = true;
    }

    pub fn close(&mut self) {
        self.wishes.push(Wish::Look(false));
        self.panes.clear();
        self.textures.clear();
        self.naming = None;
        self.menu = None;
        self.editor = None;
    }

    pub fn hear(&mut self, news: News) -> Option<String> {
        match news {
            News::State(state) => {
                if state.is_here != self.state.is_here {
                    self.cards = Arc::default();
                    self.find(true);
                }
                self.state = state;
            }
            News::Cards(cards) => {
                self.cards = cards;
                self.find(false);
            }
            News::Now(card) => {
                self.now = card;
                self.find(false);
            }
            News::Editing(id, rich) => {
                let card = self.cards.all.iter().find(|card| card.clipping.id == id);
                self.editor = Some(Editor {
                    is_terminal: card.is_some_and(|card| card.face.source.is_terminal),
                    id,
                    text: Styled::new(&rich),
                    is_new: true,
                });
            }
            News::Problem(reason) => return Some(reason),
        }
        None
    }

    fn stop_searching(&mut self) {
        self.query.clear();
        self.is_searching = false;
        self.find(true);
    }

    fn open_group(&mut self, id: String) {
        self.group = id;
        self.stop_searching();
    }

    fn group(&self, id: &str) -> Option<&Group> {
        let mut groups = self.cards.groups.iter();
        groups.find(|(one, _)| one == id).map(|(_, group)| group)
    }

    /// Finds out what to show. `starts_over` chooses the first card again.
    fn find(&mut self, starts_over: bool) {
        let words = words_of(&self.query);
        let is_new = self
            .naming
            .as_ref()
            .is_some_and(|(id, _)| *id == self.group);
        if !is_new && self.group(&self.group).is_none() {
            self.group.clear();
        }
        let is_wanted = |card: &&Arc<Card>| {
            if words.is_empty() {
                self.group.is_empty() || card.face.groups.contains(&self.group)
            } else {
                matches(&card.face, &words)
            }
        };
        self.shown = with_now(&self.cards.all, self.now.as_ref())
            .filter(is_wanted)
            .cloned()
            .collect();
        let is_there = |card: &Arc<Card>| card.clipping.id == self.chosen;
        self.has_chosen &= !starts_over;
        // What comes while they look goes first, unless they have gone to another one.
        if !self.has_chosen || !self.shown.iter().any(is_there) {
            let first = self.shown.first();
            self.chosen = first.map_or(String::new(), |card| card.clipping.id.clone());
            self.follows = true;
        }
    }

    fn act(&mut self, act: Act) -> bool {
        match act {
            Act::Paste(id) => {
                self.wishes.push(Wish::Paste(id));
                return true;
            }
            Act::Edit(id) => self.wishes.push(Wish::Edit(id)),
            Act::PutInto(id, group, is_in) => {
                self.wishes.push(Wish::PutInto { id, group, is_in });
            }
            Act::NewGroup(card) => {
                let used =
                    |color: &str| self.cards.groups.iter().any(|(_, one)| one.color == color);
                let count = self.cards.groups.len();
                let free = COLORS.iter().find(|(_, color)| !used(color));
                let (_, color) = free.unwrap_or(&COLORS[count % COLORS.len()]);
                let id = fresh();
                let group = Group {
                    name: "New group".into(),
                    color: (*color).into(),
                    at: fae_clippings::now(),
                };
                self.naming = Some((id.clone(), group.name.clone()));
                self.wishes.push(Wish::SaveGroup(id.clone(), group));
                if let Some(card) = card {
                    let (id, group) = (card, id.clone());
                    let is_in = true;
                    self.wishes.push(Wish::PutInto { id, group, is_in });
                }
                self.open_group(id);
            }
            // It isn't in the history.
            Act::Delete(id) if id == NOW => {}
            Act::Delete(id) => {
                let at = self.shown.iter().position(|card| card.clipping.id == id);
                let others = at.map(|at| (self.shown.get(at + 1), at.checked_sub(1)));
                let next = others.and_then(|(after, before)| after.or(self.shown.get(before?)));
                self.has_chosen = true;
                self.chosen = next.map_or(String::new(), |card| card.clipping.id.clone());
                self.wishes.push(Wish::Delete(id));
            }
            Act::Rename(id) => {
                let name = self.group(&id).map(|group| group.name.clone());
                self.naming = name.map(|name| (id, name));
            }
            Act::Paint(id, color) => {
                if let Some(group) = self.group(&id).cloned() {
                    let color = color.to_owned();
                    self.wishes
                        .push(Wish::SaveGroup(id, Group { color, ..group }));
                }
            }
            Act::DeleteGroup(id) => self.wishes.push(Wish::DeleteGroup(id)),
        }
        false
    }

    /// Returns whether it stays open.
    pub fn draw(&mut self, context: &Context) -> bool {
        let colors = Colors::of(context);
        let all = context.content_rect();
        let is_low = all.height() < LOW_SCREEN;
        let (height, nav) = if self.state.code.is_some() {
            (CODE_HEIGHT, 0.0)
        } else if is_low {
            (LOW_HEIGHT, LOW_NAV)
        } else {
            (HEIGHT, NAV)
        };
        let area = all.with_min_y(all.bottom() - height);
        self.panes = vec![Pane {
            area,
            radius: 0.0,
            tint: colors.glass,
            shadow: (24.0, 0.1),
        }];
        // "2 minutes ago" isn't true for long.
        context.request_repaint_after(Duration::from_secs(30));
        let mut stays = true;
        let layer = Area::new(Id::unique("strip")).order(Order::Foreground);
        let shown = layer.fixed_pos(area.min).constrain(false);
        shown.show(context, |ui| {
            let ui = &mut ui.new_child(UiBuilder::new().max_rect(area));
            ui.set_clip_rect(area);
            // Nothing behind it hears the mouse.
            ui.interact(area, ui.scope_id().with("glass"), Sense::click());
            let rim = Stroke::new(1.0, colors.rim);
            ui.painter().hline(area.x_range(), area.top() + 0.5, rim);
            if self.editor.is_none() {
                stays = self.hear_keys(ui);
                let place = area.with_max_y(area.top() + nav);
                if self.state.code.is_none() {
                    self.nav(ui, place.with_min_y(place.bottom() - BUTTON), &colors);
                }
            }
            let room = area.with_min_y(area.top() + nav);
            stays &= self.draw_cards(ui, room, &colors);
        });
        let editor = self.editor.take();
        let had_editor = editor.is_some();
        if let Some(editor) = editor {
            let bottom = area.top() + if is_low { 0.0 } else { OVERLAP };
            self.editor = self.edit(context, editor, all.with_max_y(bottom), &colors);
        }
        let had_menu = self.menu.is_some();
        stays &= self.draw_menu(context, &colors);
        let is_outside = context.input(|input| {
            let place = input.pointer.interact_pos();
            input.pointer.any_pressed() && place.is_some_and(|place| place.y < area.top())
        });
        // What someone has changed shouldn't be gone after a click beside it.
        if is_outside && !had_menu && !had_editor && !self.is_new {
            stays = false;
        }
        self.is_new = false;
        stays
    }

    fn hear_keys(&mut self, ui: &mut Ui) -> bool {
        if self.menu.is_some() || self.naming.is_some() {
            return true;
        }
        let context = ui.ctx().clone();
        let search = Id::unique("search the clipboard");
        let focused = context.memory(|memory| memory.focused());
        let pressed = |key: Key, modifiers: Modifiers| {
            context.input_mut(|input| input.consume_key(modifiers, key))
        };
        let plain = |key| pressed(key, Modifiers::NONE);
        if plain(Key::Escape) {
            if self.query.is_empty() && !self.is_searching {
                return false;
            }
            self.stop_searching();
        }
        // Someone goes through the buttons with Tab.
        if focused.is_some_and(|focused| focused != search) {
            return true;
        }
        let at = (self.shown.iter()).position(|card| card.clipping.id == self.chosen);
        let page = ((ui.max_rect().width() / (CARD.x + GAP)) as isize - 1).max(1);
        for (key, step) in [
            (Key::ArrowRight, 1),
            (Key::ArrowLeft, -1),
            (Key::PageDown, page),
            (Key::PageUp, -page),
        ] {
            if plain(key)
                && let Some(at) = at
            {
                let last = self.shown.len() - 1;
                let next = at.saturating_add_signed(step).min(last);
                self.chosen = self.shown[next].clipping.id.clone();
                self.has_chosen = true;
                self.follows = true;
            }
        }
        // From group to group.
        for (key, step) in [(Key::ArrowDown, 1), (Key::ArrowUp, -1)] {
            if plain(key) && self.query.is_empty() {
                let groups = self.cards.groups.iter().map(|(id, _)| id.as_str());
                let all: Vec<_> = std::iter::once("").chain(groups).collect();
                let at = all.iter().position(|id| *id == self.group).unwrap_or(0);
                let next = at.checked_add_signed(step).and_then(|next| all.get(next));
                if let Some(next) = next.map(|next| (*next).to_owned()) {
                    self.open_group(next);
                }
            }
        }
        // It can be another one now.
        let mut shown = self.shown.iter();
        let card = shown.find(|card| card.clipping.id == self.chosen).cloned();
        let Some(card) = card else {
            return true;
        };
        let id = card.clipping.id.clone();
        if plain(Key::Enter) {
            return !self.act(Act::Paste(id));
        }
        if plain(Key::Delete) {
            self.act(Act::Delete(id));
        } else if plain(Key::Menu) || pressed(Key::F10, Modifiers::SHIFT) {
            let above = self.chosen_area.map_or(Pos2::ZERO, |area| area.left_top());
            let corner = above - vec2(0.0, 8.0);
            self.menu = Some(Menu::new(corner, self.items_for(&card)));
        }
        true
    }

    // Above the cards.

    fn nav(&mut self, ui: &mut Ui, room: Rect, colors: &Colors) {
        let is_searching = self.is_searching || !self.query.is_empty();
        let name = |text: &str| {
            let mut job = LayoutJob::simple_singleline(text.into(), bold(15.0), colors.text);
            job.wrap = TextWrapping::truncate_at_width(LONGEST_NAME);
            ui.painter().layout_job(job)
        };
        let everything = name("Clipboard");
        let groups: Vec<_> = (self.cards.groups.iter())
            .map(|(id, group)| (id.clone(), group.clone(), name(&group.name)))
            .collect();
        let open = self.group.clone();
        let is_on = |id: &str| !is_searching && open == id;
        let naming = self.naming.as_ref().map(|(id, _)| id.clone());
        let wide = |id: &str, galley: &Galley| {
            if is_searching {
                return BUTTON;
            }
            if naming.as_deref() == Some(id) {
                return LONGEST_NAME + 24.0;
            }
            // Before the name is an icon or a dot, and after it an arrow for what it can do.
            let before = if id.is_empty() { 25.0 } else { 19.0 };
            let after = if is_on(id) && !id.is_empty() {
                18.0
            } else {
                0.0
            };
            28.0 + before + galley.size().x + after
        };
        let gap = 6.0;
        let ends = if is_searching {
            SEARCH.min(room.width() * 0.6) + 14.0
        } else {
            2.0 * (BUTTON + gap)
        };
        let middle: f32 = wide("", &everything)
            + (groups.iter())
                .map(|(id, _, galley)| wide(id, galley) + gap)
                .sum::<f32>();
        let free = room.width() - 2.0 * EDGE - ends;
        let has_room = middle <= free;
        let total = ends + middle.min(free);
        let mut x = room.center().x - total / 2.0;
        let mut place = |width: f32| {
            let area = Rect::from_min_size(pos2(x, room.top()), vec2(width, BUTTON));
            x += width + gap;
            area
        };
        let field = place(if is_searching { ends - 14.0 } else { BUTTON });
        self.search(ui, field, is_searching, colors);
        if is_searching {
            place(8.0 - gap);
        }
        let tabs = place(middle.min(free));
        let mut child = ui.new_child(UiBuilder::new().max_rect(tabs));
        // So that nothing cuts off what shows the focus.
        let clip = if has_room {
            room
        } else {
            tabs.expand2(vec2(0.0, 4.0))
        };
        child.set_clip_rect(clip.intersect(ui.clip_rect()));
        ScrollArea::horizontal()
            .id_salt("groups")
            .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
            .show(&mut child, |ui| {
                ui.set_clip_rect(clip.intersect(ui.clip_rect().expand(4.0)));
                ui.spacing_mut().item_spacing = vec2(gap, 0.0);
                ui.horizontal(|ui| {
                    let tab = |ui: &mut Ui, id: &str, galley: &Arc<Galley>, dot| {
                        let size = vec2(wide(id, galley), BUTTON);
                        let (area, response) = ui.allocate_exact_size(size, Sense::click());
                        let label = galley.text();
                        response.widget_info(|| {
                            WidgetInfo::selected(Role::Tab, true, is_on(id), label)
                        });
                        if is_on(id) || response.hovered() {
                            ui.painter().rect_filled(area, ROUND, colors.fill);
                        }
                        let line = Stroke::new(1.6, colors.text);
                        let start = if is_searching {
                            area.center().x
                        } else {
                            area.left() + if id.is_empty() { 22.5 } else { 19.0 }
                        };
                        let start = pos2(start, area.center().y);
                        match dot {
                            Some(color) => {
                                ui.painter().circle_filled(start, 5.0, color);
                            }
                            None => Icon::Clock.paint(ui.painter(), start, 18.0, line),
                        }
                        if !is_searching {
                            let left = area.left() + if id.is_empty() { 39.0 } else { 33.0 };
                            let top = area.center().y - galley.size().y / 2.0;
                            let text = pos2(left, top);
                            ui.painter().galley(text, Arc::clone(galley), colors.text);
                        }
                        if is_on(id) && !id.is_empty() {
                            let end = area.right_center() - vec2(17.0, 0.0);
                            let points = [(-4.0, -2.0), (0.0, 2.5), (4.0, -2.0)];
                            let points = points.map(|(x, y)| end + vec2(x, y));
                            ui.painter().line(points.to_vec(), line);
                        }
                        ring(ui, &response, ROUND, colors);
                        response.on_hover_text(if is_searching { label } else { "" })
                    };
                    if tab(ui, "", &everything, None).clicked() {
                        self.open_group(String::new());
                    }
                    for (id, group, galley) in &groups {
                        let color = color(&group.color).unwrap_or(colors.dim);
                        if naming.as_deref() == Some(id) {
                            self.name(ui, vec2(wide(id, galley), BUTTON), color, group, colors);
                            continue;
                        }
                        let response = tab(ui, id, galley, Some(color));
                        let corner = response.rect.left_top() - vec2(0.0, 8.0);
                        if response.secondary_clicked() || response.clicked() && is_on(id) {
                            let items = items_of(id, group);
                            self.menu = Some(Menu::new(corner, items));
                        } else if response.clicked() {
                            self.open_group(id.clone());
                        }
                    }
                });
            });
        if !is_searching && round(ui, place(BUTTON), Icon::Add, "New group", colors).clicked() {
            self.act(Act::NewGroup(None));
        }
    }

    fn search(&mut self, ui: &mut Ui, area: Rect, is_searching: bool, colors: &Colors) {
        let id = Id::unique("search the clipboard");
        let mut field = area;
        if is_searching {
            ui.painter().rect_filled(area, ROUND, colors.fill);
            let line = Stroke::new(3.0, colors.focus);
            (ui.painter()).rect_stroke(area, ROUND, line, StrokeKind::Outside);
            let middle = pos2(area.left() + 21.0, area.center().y);
            Icon::Search.paint(ui.painter(), middle, 18.0, Stroke::new(1.6, colors.text));
            field = Rect::from_min_max(
                pos2(area.left() + 38.0, area.top()),
                area.max - vec2(34.0, 0.0),
            );
            let cross = Rect::from_center_size(
                pos2(area.right() - 18.0, area.center().y),
                Vec2::splat(24.0),
            );
            let response = round(ui, cross, Icon::Cross, "Clear the search", colors);
            if response.clicked() {
                self.stop_searching();
            }
        }
        // It has the keyboard all the time, and only shows once someone searches.
        let mut child = ui.new_child(UiBuilder::new().max_rect(field));
        child.set_clip_rect(field.intersect(ui.clip_rect()));
        if !is_searching {
            child.set_opacity(0.0);
        }
        let hint = egui::RichText::new("Search").color(colors.dim);
        let edit = TextEdit::singleline(&mut self.query)
            .id(id)
            .hint_text(hint)
            .font(FontId::proportional(15.0))
            .text_color(colors.text)
            .align(Align2::LEFT_CENTER)
            .min_size(field.size())
            .frame(Frame::NONE)
            .interactive(is_searching || self.menu.is_none())
            .desired_width(field.width());
        let sense = child.add(edit);
        // After the field, which would take its clicks otherwise.
        if !is_searching && round(ui, area, Icon::Search, "Search", colors).clicked() {
            self.is_searching = true;
        }
        let (query, chosen) = (self.query.clone(), self.chosen.clone());
        crate::ui::name_field(&sense, &query, "Search the clipboard history");
        // A screen reader says which card is chosen, although the keyboard stays here.
        ui.ctx().accesskit_node_builder(id, |node| {
            if !chosen.is_empty() {
                node.set_active_descendant(card_id(&chosen).accesskit_id());
            }
        });
        if sense.changed() {
            self.is_searching = !self.query.is_empty();
            self.find(true);
        }
        let is_free = ui.ctx().memory(|memory| memory.focused().is_none());
        if self.is_new || is_free && self.menu.is_none() && self.naming.is_none() {
            sense.request_focus();
        }
    }

    /// Where someone writes the name of a group.
    fn name(&mut self, ui: &mut Ui, size: Vec2, dot: Color32, group: &Group, colors: &Colors) {
        let Some((id, mut name)) = self.naming.take() else {
            return;
        };
        let (area, _) = ui.allocate_exact_size(size, Sense::hover());
        ui.painter().rect_filled(area, ROUND, colors.fill);
        let line = Stroke::new(3.0, colors.focus);
        (ui.painter()).rect_stroke(area, ROUND, line, StrokeKind::Inside);
        (ui.painter()).circle_filled(area.left_center() + vec2(18.0, 0.0), 5.0, dot);
        let field = Rect::from_min_max(area.min + vec2(31.0, 0.0), area.max - vec2(16.0, 0.0));
        let edit_id = Id::unique("name of the group");
        let edit = TextEdit::singleline(&mut name)
            .id(edit_id)
            .char_limit(40)
            .font(bold(15.0))
            .text_color(colors.text)
            .align(Align2::LEFT_CENTER)
            .min_size(field.size())
            .frame(Frame::NONE)
            .desired_width(field.width());
        let mut child = ui.new_child(UiBuilder::new().max_rect(field));
        let output = edit.show(&mut child);
        let response = output.response.response;
        crate::ui::name_field(&response, &name, "Name of the group");
        if response.lost_focus() {
            let escapes = ui.input(|input| input.key_pressed(Key::Escape));
            if escapes {
                ui.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Escape));
            } else if !name.trim().is_empty() && name.trim() != group.name {
                let name = name.trim().to_owned();
                let group = Group {
                    name,
                    ..group.clone()
                };
                self.wishes.push(Wish::SaveGroup(id, group));
            }
            return;
        }
        if !response.has_focus() {
            response.request_focus();
            let end = CCursor::new(CharIndex(name.chars().count()));
            let mut state = output.state;
            let whole = CCursorRange::two(CCursor::default(), end);
            state.cursor.set_char_range(Some(whole));
            state.store(ui.ctx(), edit_id);
        }
        self.naming = Some((id, name));
    }

    // The cards.

    fn draw_cards(&mut self, ui: &mut Ui, room: Rect, colors: &Colors) -> bool {
        if let Some(code) = &self.state.code {
            let how = "To see your history here, allow this code in the clipboard settings of \
                       a device that shows it";
            let layout = |text: &str, font| {
                let mut job =
                    LayoutJob::simple(text.into(), font, colors.text, room.width() - 64.0);
                job.halign = Align::Center;
                ui.painter().layout_job(job)
            };
            let how_text = layout(how, FontId::proportional(17.0));
            let code_text = layout(code, FontId::monospace(26.0));
            let gap = 24.0;
            let whole = how_text.size().y + gap + code_text.size().y;
            let top = room.center_top() + vec2(0.0, (room.height() - whole) / 2.0);
            let under = top + vec2(0.0, how_text.size().y + gap);
            let place = code_text.rect.translate(under.to_vec2());
            let place = place.expand2(vec2(20.0, 8.0));
            ui.painter().rect_filled(place, 16.0, colors.fill);
            ui.painter().galley(top, how_text, colors.text);
            ui.painter().galley(under, code_text, colors.text);
            let id = ui.scope_id().with("code");
            let response = ui.interact(room, id, Sense::hover());
            let label = format!("{how}: {code}");
            response.widget_info(|| WidgetInfo::labeled(Role::Label, true, &label));
            return true;
        }
        if self.shown.is_empty() {
            let text = if !self.query.is_empty() {
                "Nothing found"
            } else if !self.group.is_empty() {
                "No cards in this group yet"
            } else if self.state.is_turning {
                "Your history is being encrypted"
            } else if self.state.settings.is_on {
                "What you copy appears here"
            } else {
                "The history is off. You can turn it on in Settings"
            };
            let font = FontId::proportional(17.0);
            let middle = room.center() - vec2(0.0, 12.0);
            (ui.painter()).text(middle, Align2::CENTER_CENTER, text, font, colors.dim);
            let area = Rect::from_center_size(middle, vec2(400.0, 30.0));
            let response = ui.interact(area, ui.scope_id().with("empty"), Sense::hover());
            response.widget_info(|| WidgetInfo::labeled(Role::Label, true, text));
            return true;
        }
        let words = words_of(&self.query);
        let ink = Ink {
            colors,
            words: &words,
            typefaces: Rc::clone(&self.typefaces),
        };
        let height = CARD.y.min(room.height() - 2.0 * 12.0);
        let mut act = None;
        let mut child = ui.new_child(UiBuilder::new().max_rect(room));
        let area = ScrollArea::horizontal()
            .id_salt("cards")
            .auto_shrink(false)
            .animated(false)
            .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden);
        area.show(&mut child, |ui| {
            let count = self.shown.len();
            let width = count as f32 * (CARD.x + GAP) - GAP + 2.0 * EDGE;
            let size = vec2(width.max(room.width()), room.height());
            let (all, _) = ui.allocate_exact_size(size, Sense::hover());
            ui.set_clip_rect(room);
            let top = room.top() + ((room.height() - height) / 2.0).min(GAP);
            for at in 0..count {
                let left = all.left() + EDGE + at as f32 * (CARD.x + GAP);
                let area = Rect::from_min_size(pos2(left, top), vec2(CARD.x, height));
                let card = Arc::clone(&self.shown[at]);
                let is_chosen = card.clipping.id == self.chosen;
                if is_chosen {
                    if std::mem::take(&mut self.follows) {
                        ui.scroll_to_rect(area.expand2(vec2(EDGE, 0.0)), None);
                    }
                    self.chosen_area = Some(area);
                }
                // Its shadow also shows while it is just outside.
                if area.expand(40.0).intersects(room) {
                    act = self.card(ui, area, &card, is_chosen, &ink).or(act.take());
                }
            }
        });
        act.is_none_or(|act| !self.act(act))
    }

    fn card(
        &mut self,
        ui: &mut Ui,
        area: Rect,
        card: &Arc<Card>,
        is_chosen: bool,
        ink: &Ink,
    ) -> Option<Act> {
        let colors = ink.colors;
        let id = card_id(&card.clipping.id);
        let response = ui.interact(area, id, Sense::click());
        let about = about(card);
        response.widget_info(|| WidgetInfo::selected(Role::ListItem, true, is_chosen, &about));
        let painter = ui.painter().clone();
        let radius = CornerRadius::same(RADIUS);
        let shadow = Shadow {
            offset: [0, if is_chosen { 10 } else { 6 }],
            blur: if is_chosen { 30 } else { 20 },
            spread: 0,
            color: Color32::from_rgba_unmultiplied(20, 0, 40, if is_chosen { 87 } else { 56 }),
        };
        painter.add(shadow.as_shape(area, radius));
        if is_chosen {
            painter.rect_filled(area.expand(3.0), RADIUS + 3, colors.focus);
        }
        let split = area.bottom() - BAND;
        let (paper, band) = area.split_top_bottom_at_y(split);
        let top = CornerRadius {
            sw: 0,
            se: 0,
            ..radius
        };
        let below = CornerRadius {
            nw: 0,
            ne: 0,
            ..radius
        };
        self.content(ui, paper, top, card, ink);

        let source = &card.face.source;
        let color = color(&source.color).unwrap_or(NEUTRAL);
        painter.rect_filled(band, below, color);
        let icon = (self.cards.icons.get(&card.clipping.icon)).map(Arc::clone);
        let icon = icon.and_then(|icon| {
            let name = card.clipping.icon.clone();
            self.texture(ui, name, 0, || Some((*icon).clone()))
        });
        let room = band.width() - PAD - if icon.is_some() { 60.0 } else { PAD };
        let line = |text: String, font: FontId| {
            let mut job = LayoutJob::simple_singleline(text, font, Color32::WHITE);
            job.wrap = TextWrapping::truncate_at_width(room);
            painter.layout_job(job)
        };
        let name = line(where_from(&card.face).into(), bold(15.0));
        let time = ago(card.clipping.at, fae_clippings::now());
        let time = line(time, FontId::proportional(12.5));
        let left = band.left() + PAD;
        let middle = |y: f32, galley: &Galley| pos2(left, band.top() + y - galley.size().y / 2.0);
        painter.galley(middle(17.0, &name), name, Color32::WHITE);
        painter.galley(middle(34.0, &time), time, Color32::WHITE);
        if let Some(icon) = icon {
            let size = icon.resolution_vec2();
            let size = size * (44.0 / size.max_elem().max(1.0));
            let middle = band.right_bottom() - vec2(10.0 + 22.0, 9.0 + 22.0);
            let place = Rect::from_center_size(middle, size);
            paint(&painter, place, CornerRadius::ZERO, &icon, whole());
        }

        if self.editor.is_some() {
            return None;
        }
        let mut opens = response.secondary_clicked();
        let mut corner = response.interact_pointer_pos().unwrap_or(area.center());
        if response.hovered() || response.contains_pointer() {
            let place = Rect::from_min_size(area.right_top() + vec2(-36.0, 8.0), Vec2::splat(28.0));
            let shadow = Shadow {
                offset: [0, 1],
                blur: 6,
                spread: 0,
                color: Color32::from_black_alpha(76),
            };
            painter.add(shadow.as_shape(place, 14));
            painter.circle_filled(place.center(), 14.0, colors.paper);
            let more = ui.interact(place, id.with("more"), Sense::click());
            more.widget_info(|| WidgetInfo::labeled(Role::Button, true, "More"));
            if more.hovered() {
                painter.circle_filled(place.center(), 14.0, colors.fill);
            }
            for x in [-5.0, 0.0, 5.0] {
                painter.circle_filled(place.center() + vec2(x, 0.0), 1.4, colors.text);
            }
            if more.clicked() {
                opens = true;
                corner = place.left_top() - vec2(0.0, 8.0);
            }
        }
        if opens {
            self.chosen.clone_from(&card.clipping.id);
            self.has_chosen = true;
            self.menu = Some(Menu::new(corner, self.items_for(card)));
        } else if response.clicked() {
            return Some(Act::Paste(card.clipping.id.clone()));
        }
        None
    }

    fn texture(
        &mut self,
        ui: &Ui,
        name: String,
        number: u64,
        read: impl FnOnce() -> Option<egui::ColorImage>,
    ) -> Option<TextureHandle> {
        if let Some((_, texture)) = self.textures.get(&name).filter(|(one, _)| *one == number) {
            return texture.clone();
        }
        let load = |image| (ui.ctx()).load_texture(&name, image, TextureOptions::LINEAR);
        let texture = read().map(load);
        self.textures.insert(name, (number, texture.clone()));
        texture
    }

    /// What is on the paper.
    fn content(&mut self, ui: &Ui, area: Rect, corners: CornerRadius, card: &Card, ink: &Ink) {
        let (face, colors) = (&card.face, ink.colors);
        let painter = ui.painter().with_clip_rect(area.intersect(ui.clip_rect()));
        let is_terminal = face.source.is_terminal && face.picture.is_none() && face.link.is_none();
        let paper = if is_terminal {
            opaque(0x17181c)
        } else {
            colors.paper
        };
        painter.rect_filled(area, corners, paper);
        if let Some(picture) = face.picture.as_ref().filter(|_| face.text.is_empty()) {
            let Clip { id, changed } = Clip::of(card);
            let read = || crate::images::show(&picture.jpeg()?, 1024);
            let Some(texture) = self.texture(ui, id, changed, read) else {
                return;
            };
            let size = vec2(picture.width as f32, picture.height as f32);
            // A picture of a line of text would look strange if it filled the card.
            if picture.width < 200 && picture.height < 160 {
                let place = Rect::from_center_size(area.center(), size);
                paint(&painter, place, CornerRadius::ZERO, &texture, whole());
                return;
            }
            let scale = (area.width() / size.x).max(area.height() / size.y);
            let part = area.size() / (size * scale);
            let from = pos2((1.0 - part.x) / 2.0, 0.0);
            paint(
                &painter,
                area,
                corners,
                &texture,
                Rect::from_min_size(from, part),
            );
            return;
        }
        let inside = Rect::from_min_max(area.min + vec2(PAD, 14.0), area.max - vec2(PAD, 0.0));
        if let Some(link) = &face.link {
            let title = Text::new(bold(18.0), colors.text).line(22.0);
            let title = title.job(&link.title, ink, inside.width(), 5);
            let title = painter.layout_job(title);
            let host = Text::new(FontId::proportional(13.0), colors.dim);
            let host = painter.layout_job(host.job(&link.host, ink, inside.width(), 1));
            let height = title.size().y + 6.0 + host.size().y;
            let top = area.center().y - height / 2.0 + 2.0;
            let below = top + title.size().y + 6.0;
            painter.galley(pos2(inside.left(), top), title, colors.text);
            painter.galley(pos2(inside.left(), below), host, colors.dim);
            return;
        }
        // Someone who searches wants to see what was found.
        let low = lower(&face.text);
        let first = ink.words.iter().filter_map(|word| low.find(word)).min();
        let far = first.filter(|first| *first > 160);
        let from = far.map_or(0, |first| {
            let before = low.get(..first).unwrap_or_default();
            let near = before.rfind(' ').filter(|space| space + 40 > first);
            before.rfind('\n').max(near).unwrap_or(0)
        });
        let rest = face.text.get(from..).unwrap_or_default();
        let cut = rest
            .char_indices()
            .nth(SHOWN)
            .map_or(rest.len(), |(at, _)| at);
        let mut text = String::from(if far.is_some() { "…" } else { "" });
        text += rest[..cut].trim_start();
        let mono = FontId::monospace(13.0);
        let width = inside.width();
        if is_terminal {
            let job = shell(&text, &mono, ink, width);
            painter.galley(inside.min, painter.layout_job(job), Color32::WHITE);
            return;
        }
        match &face.rich {
            Some(rich) if far.is_none() => {
                let mut top = inside.top();
                let mut is_first = true;
                for block in &rich.blocks {
                    if top > area.bottom() {
                        break;
                    }
                    let at = Rect::from_min_max(pos2(inside.left(), top), inside.max);
                    top += draw_block(&painter, at, block, is_first, rich.is_code, ink);
                    is_first = block.look != Look::Row;
                }
            }
            rich => {
                let is_code = rich.as_ref().is_some_and(|rich| rich.is_code);
                let plain = if is_code {
                    Text::new(mono, colors.ink)
                } else {
                    Text::new(FontId::proportional(14.0), colors.ink)
                };
                let text = plain.job(&text, ink, width, usize::MAX);
                painter.galley(inside.min, painter.layout_job(text), colors.ink);
            }
        }
        // The text goes on, so it fades.
        let start = area.top() + area.height() * 0.8;
        let fade = area.with_min_y(start);
        let mut mesh = Mesh::default();
        let clear = Color32::from_rgba_unmultiplied(paper.r(), paper.g(), paper.b(), 0);
        for (place, color) in [
            (fade.left_top(), clear),
            (fade.right_top(), clear),
            (fade.left_bottom(), paper),
            (fade.right_bottom(), paper),
        ] {
            mesh.colored_vertex(place, color);
        }
        mesh.add_triangle(0, 1, 2);
        mesh.add_triangle(1, 2, 3);
        painter.add(mesh);
    }

    // The menu.

    fn items_for(&self, card: &Card) -> Vec<Item> {
        let id = &card.clipping.id;
        let mut items = vec![Item::new("Paste", Act::Paste(id.clone()))];
        if id == NOW {
            return items;
        }
        if !card.face.text.is_empty() {
            items.push(Item::new("Edit", Act::Edit(id.clone())));
        }
        let first = items.len();
        for (group, about) in &self.cards.groups {
            let is_in = card.face.groups.contains(group);
            let act = Act::PutInto(id.clone(), group.clone(), !is_in);
            items.push(Item {
                color: color(&about.color),
                is_on: Some(is_in),
                ..Item::new(&about.name, act)
            });
        }
        let act = Act::NewGroup(Some(id.clone()));
        items.push(Item::new("New group", act));
        items[first].is_first = true;
        items.push(Item {
            is_first: true,
            ..Item::new("Delete", Act::Delete(id.clone()))
        });
        items
    }

    fn draw_menu(&mut self, context: &Context, colors: &Colors) -> bool {
        let Some(mut menu) = self.menu.take() else {
            return true;
        };
        let line = 13.0;
        let height: f32 = (menu.items.iter())
            .map(|item| ITEM + if item.is_first { line } else { 0.0 })
            .sum();
        let size = vec2(MENU, height + 16.0);
        let all = context.content_rect().shrink(8.0);
        let corner = menu.corner - vec2(0.0, size.y);
        let corner = pos2(
            corner.x.min(all.right() - size.x).max(all.left()),
            corner.y.min(all.bottom() - size.y).max(all.top()),
        );
        let area = Rect::from_min_size(corner, size);
        let count = menu.items.len();
        let pressed = |key| context.input_mut(|input| input.consume_key(Modifiers::NONE, key));
        if pressed(Key::Escape) || pressed(Key::Tab) {
            return true;
        }
        for (key, next) in [
            (Key::ArrowDown, (menu.at + 1) % count),
            (Key::ArrowUp, (menu.at + count - 1) % count),
            (Key::Home, 0),
            (Key::End, count - 1),
        ] {
            if pressed(key) {
                menu.at = next;
            }
        }
        let mut chosen = None;
        let layer = Area::new(Id::unique("menu of the strip")).order(Order::Tooltip);
        let shown = layer.fixed_pos(area.min).constrain(false);
        shown.show(context, |ui| {
            let shadow = Shadow {
                offset: [0, 12],
                blur: 48,
                spread: 0,
                color: Color32::from_rgba_unmultiplied(10, 0, 30, 100),
            };
            ui.painter().add(shadow.as_shape(area, ROUND as u8));
            ui.painter().rect_filled(area, ROUND, colors.solid);
            let rim = Stroke::new(1.0, colors.fill);
            (ui.painter()).rect_stroke(area, ROUND, rim, StrokeKind::Outside);
            let mut top = area.top() + 8.0;
            for (index, item) in menu.items.iter().enumerate() {
                if item.is_first {
                    let across = area.shrink2(vec2(22.0, 0.0)).x_range();
                    let stroke = Stroke::new(1.0, colors.fill);
                    ui.painter().hline(across, top + 6.0, stroke);
                    top += line;
                }
                let place = pos2(area.left() + 8.0, top);
                let place = Rect::from_min_size(place, vec2(size.x - 16.0, ITEM));
                top += ITEM;
                let id = ui.scope_id().with(index);
                let response = ui.interact(place, id, Sense::click());
                response.widget_info(|| match item.is_on {
                    Some(is_on) => {
                        WidgetInfo::selected(Role::MenuItemCheckBox, true, is_on, &item.text)
                    }
                    None => WidgetInfo::labeled(Role::MenuItem, true, &item.text),
                });
                if index == menu.at {
                    if !response.has_focus() {
                        response.request_focus();
                    }
                    let filter = EventFilter {
                        tab: true,
                        horizontal_arrows: true,
                        vertical_arrows: true,
                        escape: true,
                    };
                    ui.memory_mut(|memory| memory.set_focus_lock_filter(id, filter));
                }
                let has_moved = ui.input(|input| input.pointer.is_moving());
                if response.hovered() && has_moved {
                    menu.at = index;
                }
                if index == menu.at {
                    ui.painter().rect_filled(place, 14.0, colors.fill);
                }
                let mut left = place.left() + 14.0;
                if let Some(color) = item.color {
                    let dot = pos2(left + 6.5, place.center().y);
                    ui.painter().circle_filled(dot, 6.5, color);
                    left += 23.0;
                }
                let font = FontId::proportional(15.0);
                let text = item.text.clone();
                let mut job = LayoutJob::simple_singleline(text, font, colors.text);
                job.wrap = TextWrapping::truncate_at_width(place.right() - 40.0 - left);
                let galley = ui.painter().layout_job(job);
                let start = pos2(left, place.center().y - galley.size().y / 2.0);
                ui.painter().galley(start, galley, colors.text);
                if item.is_on == Some(true) {
                    let middle = place.right_center() - vec2(21.0, 0.0);
                    let stroke = Stroke::new(1.8, colors.focus);
                    Icon::Check.paint(ui.painter(), middle, 18.0, stroke);
                }
                if response.clicked() {
                    chosen = Some(item.act.clone());
                }
            }
        });
        if let Some(act) = chosen {
            context.memory_mut(|memory| memory.stop_text_input());
            return !self.act(act);
        }
        let is_outside = context.input(|input| {
            let place = input.pointer.interact_pos();
            input.pointer.any_pressed() && place.is_some_and(|place| !area.contains(place))
        });
        // The click that has opened it is also outside.
        if !is_outside || std::mem::take(&mut menu.is_new) {
            menu.is_new = false;
            self.menu = Some(menu);
        }
        true
    }

    // The editor.

    /// Returns it if it stays open. `room` is what there is above the cards.
    fn edit(
        &mut self,
        context: &Context,
        mut editor: Editor,
        room: Rect,
        colors: &Colors,
    ) -> Option<Editor> {
        let size = EDITOR.min(room.shrink2(vec2(16.0, 12.0)).size());
        let middle = (self.chosen_area).map_or(0.0, |area| area.center().x);
        let left = (middle - size.x / 2.0)
            .min(room.right() - 16.0 - size.x)
            .max(room.left() + 16.0);
        let area = Rect::from_min_size(pos2(left, room.bottom() - size.y), size);
        let clear = colors.glass;
        let [r, g, b, _] = clear.to_srgba_unmultiplied();
        self.panes.push(Pane {
            area,
            radius: 30.0,
            tint: Color32::from_rgba_unmultiplied(r, g, b, 219),
            shadow: (80.0, 0.4),
        });
        let mut is_done =
            context.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Escape));
        let mut saves = false;
        let layer = Area::new(Id::unique("editor of the strip")).order(Order::Tooltip);
        let shown = layer.fixed_pos(area.min).constrain(false);
        shown.show(context, |ui| {
            ui.set_clip_rect(context.content_rect());
            let (id, start) = (Id::unique("text of the card"), area.min + Vec2::splat(14.0));
            ui.interact(area, ui.scope_id().with("glass"), Sense::click());
            let rim = Stroke::new(1.0, colors.rim);
            (ui.painter()).rect_stroke(area, 30.0, rim, StrokeKind::Inside);
            // It points at its card.
            let point = middle.clamp(area.left() + 40.0, area.right() - 40.0);
            let arrow = [
                pos2(point - ARROW.x / 2.0, area.bottom()),
                pos2(point + ARROW.x / 2.0, area.bottom()),
                pos2(point, area.bottom() + ARROW.y),
            ];
            let tint = Color32::from_rgba_unmultiplied(r, g, b, 235);
            let shape = egui::Shape::convex_polygon(arrow.to_vec(), tint, Stroke::NONE);
            ui.painter().add(shape);

            let right = pos2(area.right() - 14.0, start.y);
            is_done |= pill(ui, start, Align2::LEFT_TOP, "Cancel", false, colors).clicked();
            saves = pill(ui, right, Align2::RIGHT_TOP, "Save", true, colors).clicked();

            let paper = Rect::from_min_max(
                start + vec2(0.0, BUTTON + 12.0),
                area.max - Vec2::splat(14.0),
            );
            ui.painter().rect_filled(paper, 18.0, colors.paper);
            let inside = paper.shrink2(vec2(30.0, 26.0));
            let sizes = Sizes::of(editor.text.is_code() || editor.is_terminal, true);
            let marks = editor.text.marks();
            let typefaces = editor.text.typefaces(|names, is_bold| {
                (self.typefaces.borrow_mut()).find(context, names, is_bold)
            });
            let mut layout = |ui: &Ui, text: &dyn egui::TextBuffer, width: f32| {
                let job = sizes.job(text.as_str(), &marks.borrow(), &typefaces, colors, width);
                ui.painter().layout_job(job)
            };
            let mut child = ui.new_child(UiBuilder::new().max_rect(inside));
            child.set_clip_rect(paper.shrink2(vec2(0.0, 8.0)));
            let output = ScrollArea::vertical()
                .auto_shrink(false)
                .show(&mut child, |ui| {
                    TextEdit::multiline(&mut editor.text)
                        .id(id)
                        .frame(Frame::NONE)
                        .margin(egui::Margin::ZERO)
                        .desired_width(inside.width())
                        .min_size(inside.size())
                        .layouter(&mut layout)
                        .show(ui)
                })
                .inner;
            sizes.bullets(&child, &output, &editor.text.marks().borrow(), colors);
            crate::ui::name_field(&output.response, "", "Text");
            if std::mem::take(&mut editor.is_new) {
                output.response.request_focus();
                let end = egui::TextBuffer::as_str(&editor.text).chars().count();
                let mut state = output.state;
                let end = CCursorRange::one(CCursor::new(CharIndex(end)));
                state.cursor.set_char_range(Some(end));
                state.store(ui.ctx(), id);
            }
            if ui.memory(|memory| memory.focused().is_none()) {
                output.response.request_focus();
            }
            let selected = TextEdit::load_state(ui.ctx(), id)
                .and_then(|state| state.cursor.char_range())
                .map_or(0..0, |range| {
                    let [start, end] = range.sorted_cursors();
                    start.index.0..end.index.0
                });
            let style = editor.text.style(selected.clone());
            let names = ["Bold", "Italic", "Underline", "Strikethrough"];
            let keys = [Some(Key::B), Some(Key::I), Some(Key::U), None];
            let width = 4.0 * BUTTON + 3.0 * 4.0;
            for (which, (name, key)) in names.into_iter().zip(keys).enumerate() {
                let left = area.center().x - width / 2.0 + which as f32 * (BUTTON + 4.0);
                let place = Rect::from_min_size(pos2(left, start.y), Vec2::splat(BUTTON));
                let response = ui.interact(place, id.with(which), Sense::click());
                let is_on = style[which];
                response.widget_info(|| WidgetInfo::selected(Role::Button, true, is_on, name));
                if is_on || response.hovered() {
                    ui.painter().rect_filled(place, ROUND, colors.fill);
                }
                let line = Stroke::new(1.5, colors.text);
                let none = Stroke::NONE;
                let format = TextFormat {
                    font_id: if which == 0 {
                        bold(20.0)
                    } else {
                        FontId::proportional(20.0)
                    },
                    color: colors.text,
                    italics: which == 1,
                    underline: if which == 2 { line } else { none },
                    strikethrough: if which == 3 { line } else { none },
                    ..TextFormat::default()
                };
                let job = LayoutJob::single_section(name[..1].to_owned(), format);
                let galley = ui.painter().layout_job(job);
                let corner = place.center() - galley.size() / 2.0;
                ui.painter().galley(corner, galley, colors.text);
                ring(ui, &response, ROUND, colors);
                let response = response.on_hover_text(name);
                let is_pressed = key.is_some_and(|key| {
                    ui.input_mut(|input| input.consume_key(Modifiers::COMMAND, key))
                });
                if response.clicked() || is_pressed {
                    editor.text.switch(selected.clone(), which);
                    output.response.request_focus();
                    ui.ctx().request_repaint();
                }
            }
        });
        if saves {
            let rich = editor.text.rich();
            if rich.text().trim().is_empty() {
                self.act(Act::Delete(editor.id));
            } else {
                self.wishes.push(Wish::Save(editor.id, rich));
            }
            return None;
        }
        (!is_done).then_some(editor)
    }
}

struct Clip {
    id: String,
    changed: u64,
}

impl Clip {
    fn of(card: &Card) -> Self {
        Self {
            id: card.clipping.id.clone(),
            changed: card.clipping.changed,
        }
    }
}

impl Menu {
    fn new(corner: Pos2, items: Vec<Item>) -> Self {
        Self {
            corner,
            items,
            at: 0,
            is_new: true,
        }
    }
}

impl Item {
    fn new(text: &str, act: Act) -> Self {
        Self {
            text: text.into(),
            color: None,
            is_on: None,
            is_first: false,
            act,
        }
    }
}

fn items_of(id: &str, group: &Group) -> Vec<Item> {
    let mut items = vec![Item::new("Rename", Act::Rename(id.into()))];
    for (index, (name, value)) in COLORS.iter().enumerate() {
        items.push(Item {
            color: color(value),
            is_on: Some(*value == group.color),
            is_first: index == 0,
            ..Item::new(name, Act::Paint(id.into(), value))
        });
    }
    items.push(Item {
        is_first: true,
        ..Item::new("Delete group", Act::DeleteGroup(id.into()))
    });
    items
}

fn card_id(id: &str) -> Id {
    Id::unique(("card", id))
}

/// Something random that nobody else has.
fn fresh() -> String {
    let mut bytes = [0; 16];
    // Only a broken system has no random numbers.
    rand::fill(&mut bytes).expect("the system has random numbers");
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// Such as `#ff9f1a`.
fn color(text: &str) -> Option<Color32> {
    let digits = text.strip_prefix('#').filter(|digits| digits.len() == 6)?;
    Some(opaque(u32::from_str_radix(digits, 16).ok()?))
}

fn whole() -> Rect {
    Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0))
}

fn paint(
    painter: &egui::Painter,
    area: Rect,
    corners: CornerRadius,
    texture: &TextureHandle,
    part: Rect,
) {
    let shape = RectShape::filled(area, corners, Color32::WHITE);
    painter.add(shape.with_texture(texture.id(), part));
}

/// Shows where the keyboard is.
fn ring(ui: &Ui, response: &Response, radius: f32, colors: &Colors) {
    if response.has_focus() {
        let stroke = Stroke::new(3.0, colors.focus);
        (ui.painter()).rect_stroke(response.rect, radius, stroke, StrokeKind::Outside);
    }
}

fn round(ui: &Ui, area: Rect, icon: Icon, label: &str, colors: &Colors) -> Response {
    let response = ui.interact(area, ui.scope_id().with(label), Sense::click());
    response.widget_info(|| WidgetInfo::labeled(Role::Button, true, label));
    let radius = area.width() / 2.0;
    if response.hovered() {
        (ui.painter()).circle_filled(area.center(), radius, colors.fill);
    }
    let stroke = Stroke::new(1.9, colors.text);
    icon.paint(ui.painter(), area.center(), area.width() / 2.0, stroke);
    ring(ui, &response, radius, colors);
    response.on_hover_text(label)
}

fn pill(
    ui: &Ui,
    corner: Pos2,
    align: Align2,
    text: &str,
    is_main: bool,
    colors: &Colors,
) -> Response {
    let (fill, letters) = if is_main {
        (MAIN, Color32::WHITE)
    } else {
        (colors.fill, colors.text)
    };
    let galley = (ui.painter()).layout_no_wrap(text.to_owned(), bold(15.0), letters);
    let area = align.anchor_size(corner, vec2(galley.size().x + 36.0, BUTTON));
    let response = ui.interact(area, ui.scope_id().with(text), Sense::click());
    response.widget_info(|| WidgetInfo::labeled(Role::Button, true, text));
    ui.painter().rect_filled(area, ROUND, fill);
    if response.hovered() {
        ui.painter().rect_filled(area, ROUND, colors.fill);
    }
    let place = area.center() - galley.size() / 2.0;
    ui.painter().galley(place, galley, letters);
    ring(ui, &response, ROUND, colors);
    response
}

/// Lays out text, with what was searched for marked.
struct Text {
    format: TextFormat,
}

impl Text {
    fn new(font: FontId, color: Color32) -> Self {
        let line_height = Some((font.size * line_of(&font.family)).round());
        Self {
            format: TextFormat {
                font_id: font,
                color,
                line_height,
                ..TextFormat::default()
            },
        }
    }

    fn line(mut self, height: f32) -> Self {
        self.format.line_height = Some(height);
        self
    }

    fn job(&self, text: &str, ink: &Ink, width: f32, rows: usize) -> LayoutJob {
        let mut job = LayoutJob::default();
        job.wrap.max_width = width;
        job.wrap.max_rows = rows;
        add(&mut job, text, &self.format, ink);
        job
    }
}

fn add(job: &mut LayoutJob, text: &str, format: &TextFormat, ink: &Ink) {
    let low = lower(text);
    let mut at = 0;
    while at < text.len() {
        let rest = &low[at..];
        let next = ink.words.iter().filter_map(|word| {
            let found = rest.find(word)?;
            Some((found, word.len()))
        });
        // The earliest, and the longest of those.
        let next = next.min_by_key(|(found, length)| (*found, usize::MAX - length));
        let (found, length) = next.unwrap_or((rest.len(), 0));
        let (Some(before), Some(marked)) = (
            text.get(at..at + found),
            text.get(at + found..at + found + length),
        ) else {
            job.append(&text[at..], 0.0, format.clone());
            return;
        };
        if !before.is_empty() {
            job.append(before, 0.0, format.clone());
        }
        if !marked.is_empty() {
            let background = if format.color == SHELL {
                opaque(0x8a6a00)
            } else {
                ink.colors.mark
            };
            let marks = TextFormat {
                background,
                expand_bg: 2.0,
                ..format.clone()
            };
            job.append(marked, 0.0, marks);
        }
        at += found + length;
    }
}

const SHELL: Color32 = Color32::from_rgb(0xec, 0xee, 0xf2);

/// Commands look the same in every shell: a name, and then what it gets.
fn shell(text: &str, font: &FontId, ink: &Ink, width: f32) -> LayoutJob {
    let mut job = LayoutJob::default();
    job.wrap.max_width = width;
    let plain = Text::new(font.clone(), SHELL).format;
    let colored = |color| TextFormat {
        color: opaque(color),
        ..plain.clone()
    };
    for (index, line) in text.split('\n').enumerate() {
        if index > 0 {
            job.append("\n", 0.0, plain.clone());
        }
        let command = line.trim_start();
        let (indent, _) = line.split_at(line.len() - command.len());
        let end = command.find(|letter: char| letter.is_whitespace() || letter == '=');
        let (name, rest) = command.split_at(end.unwrap_or(command.len()));
        add(&mut job, indent, &plain, ink);
        add(&mut job, name, &colored(0x8fd18a), ink);
        let is_between = |letter: char| !(letter.is_alphanumeric() || "._-".contains(letter));
        for word in rest.split_inclusive(is_between) {
            let number = word.trim_end_matches(is_between);
            let is_number = number
                .starts_with(|letter: char| letter.is_ascii_digit() || letter == '-')
                && number.ends_with(|letter: char| letter.is_ascii_digit())
                && number.parse::<f64>().is_ok();
            if is_number {
                add(&mut job, number, &colored(0xf0b072), ink);
                add(&mut job, &word[number.len()..], &plain, ink);
            } else {
                add(&mut job, word, &plain, ink);
            }
        }
    }
    job
}

/// How large each look is, on a card or in the editor.
struct Sizes {
    is_code: bool,
    text: f32,
    title: f32,
    heading: f32,
}

impl Sizes {
    fn of(is_code: bool, is_editor: bool) -> Self {
        let scale = if is_editor { 1.2 } else { 0.875 };
        Self {
            is_code,
            text: scale * if is_code { 14.5 } else { 16.0 },
            title: scale * 21.0,
            heading: scale * 18.0,
        }
    }

    /// `own` is the typeface that it was copied in, if it is there.
    fn format(&self, mark: Mark, own: Option<FontFamily>, colors: &Colors) -> TextFormat {
        let [_, italics, underline, strike] = mark.style;
        let is_large = matches!(mark.look, Look::Title | Look::Heading);
        let is_bold = is_bold(mark);
        let is_code = self.is_code || mark.look == Look::Code;
        let usual = match (is_code, is_bold) {
            (true, true) => FontFamily::Name("code-bold".into()),
            (true, false) => FontFamily::Monospace,
            (false, true) => FontFamily::Name("bold".into()),
            (false, false) => FontFamily::Proportional,
        };
        let color = if is_bold { colors.text } else { colors.ink };
        let size = match mark.look {
            Look::Title => self.title,
            Look::Heading => self.heading,
            _ => self.text,
        };
        let stroke = Stroke::new(1.0, color);
        let line = if is_large { 1.2 } else { line_of(&usual) };
        let family = own.unwrap_or(usual);
        TextFormat {
            font_id: FontId::new(size, family),
            color,
            italics,
            underline: if underline { stroke } else { Stroke::NONE },
            strikethrough: if strike { stroke } else { Stroke::NONE },
            line_height: Some((size * line).round()),
            extra_letter_spacing: if is_large { size * -0.018 } else { 0.0 },
            ..TextFormat::default()
        }
    }

    /// For the editor.
    fn job(
        &self,
        text: &str,
        marks: &[Mark],
        typefaces: &[[Option<FontFamily>; 2]],
        colors: &Colors,
        width: f32,
    ) -> LayoutJob {
        let mut job = LayoutJob::default();
        job.wrap.max_width = width;
        let mut letters = text.char_indices().zip(marks).peekable();
        let mut is_first = true;
        while let Some(((start, letter), mark)) = letters.next() {
            let mut end = start + letter.len_utf8();
            let mut last = letter;
            while last != '\n'
                && let Some(((_, letter), _)) = letters.next_if(|(_, next)| *next == mark)
            {
                end += letter.len_utf8();
                last = letter;
            }
            let indent = if is_first && mark.look == Look::Item {
                BULLET
            } else {
                0.0
            };
            let own = typefaces.get(mark.dress).cloned().unwrap_or_default();
            let own = own[usize::from(is_bold(*mark))].clone();
            job.append(&text[start..end], indent, self.format(*mark, own, colors));
            is_first = last == '\n';
        }
        if job.sections.is_empty() {
            // Otherwise the cursor has no height.
            let format = self.format(Mark::default(), None, colors);
            job.append("", 0.0, format);
        }
        job
    }

    /// The editor's text can't have them.
    fn bullets(
        &self,
        ui: &Ui,
        output: &egui::text_edit::TextEditOutput,
        marks: &[Mark],
        colors: &Colors,
    ) {
        let mut place = 0;
        for line in output.galley.text().split('\n') {
            let is_item = marks.get(place).is_some_and(|mark| mark.look == Look::Item);
            if is_item && !line.is_empty() {
                let cursor = CCursor::new(CharIndex(place));
                let area = output.galley.pos_from_cursor(cursor);
                let middle = output.galley_pos + area.center().to_vec2();
                let middle = pos2(output.galley_pos.x + BULLET / 2.0 - 2.0, middle.y);
                ui.painter()
                    .circle_filled(middle, self.text * 0.14, colors.text);
            }
            place += line.chars().count() + 1;
        }
    }
}

const BULLET: f32 = 21.0;

/// Headings always are.
fn is_bold(mark: Mark) -> bool {
    mark.style[0] || matches!(mark.look, Look::Title | Look::Heading)
}

/// How high a line is for the size of its letters.
fn line_of(family: &FontFamily) -> f32 {
    if *family == FontFamily::Monospace {
        1.65
    } else {
        1.5
    }
}

/// Returns how much room it has taken.
fn draw_block(
    painter: &egui::Painter,
    area: Rect,
    block: &Block,
    is_first: bool,
    is_code: bool,
    ink: &Ink,
) -> f32 {
    let sizes = Sizes::of(is_code, false);
    let lay_out = |runs: &[Run], width: f32, is_first: bool| {
        let mut job = LayoutJob::default();
        job.wrap.max_width = width;
        for run in runs {
            let style = [run.bold || is_first, run.italic, run.underline, run.strike];
            let mark = Mark {
                style,
                look: block.look,
                ..Mark::default()
            };
            let own = (ink.typefaces.borrow_mut()).find(
                painter.ctx(),
                &typefaces_of(&run.css),
                is_bold(mark),
            );
            let mut format = sizes.format(mark, own, ink.colors);
            if is_first {
                format.font_id.size = 13.0;
            }
            add(&mut job, &run.text, &format, ink);
        }
        painter.layout_job(job)
    };
    let gap = 8.0;
    let text = ink.colors.ink;
    match block.look {
        Look::Row => {
            let count = block.cells.len().max(1);
            let width = area.width() / count as f32;
            let cells: Vec<_> = (block.cells.iter())
                .map(|cell| lay_out(cell, width - 8.0, is_first))
                .collect();
            // The first row mostly has the names of the others.
            let highest = cells.iter().map(|cell| cell.size().y).fold(0.0, f32::max);
            for (index, cell) in cells.into_iter().enumerate() {
                let left = area.left() + index as f32 * width;
                // Numbers are mostly in the last one.
                let is_last = index > 0 && index + 1 == count;
                let left = if is_last {
                    area.right() - cell.size().x
                } else {
                    left
                };
                painter.galley(pos2(left, area.top() + 7.0), cell, text);
            }
            let bottom = area.top() + highest + 14.0;
            painter.hline(area.x_range(), bottom, Stroke::new(1.0, ink.colors.line));
            highest + 15.0
        }
        Look::Item => {
            let start = area.min + vec2(BULLET, 0.0);
            let cell = block.cells.first().map_or(&[][..], |cell| cell);
            let galley = lay_out(cell, area.width() - BULLET, false);
            let first = galley.rows.first().map_or(0.0, |row| row.row.size.y);
            let dot = area.min + vec2(BULLET / 2.0 - 2.0, first / 2.0);
            painter.circle_filled(dot, sizes.text * 0.14, text);
            let height = galley.size().y;
            painter.galley(start, galley, text);
            height
        }
        _ => {
            let cell = block.cells.first().map_or(&[][..], |cell| cell);
            let galley = lay_out(cell, area.width(), false);
            let height = galley.size().y;
            painter.galley(area.min, galley, text);
            height + gap
        }
    }
}

/// Such as "2 minutes ago", or "yesterday". Both are in milliseconds since 1970.
fn ago(at: u64, now: u64) -> String {
    let minutes = now.saturating_sub(at) / 60_000;
    let count = |count: u64, unit: &str| match count {
        1 => format!("1 {unit} ago"),
        count => format!("{count} {unit}s ago"),
    };
    // The last one has a name of its own.
    let named = |days: u64, unit: &str| match days {
        1 => format!("last {unit}"),
        days => format!("{days} {unit}s ago"),
    };
    match minutes {
        0 => return "Just now".into(),
        1..60 => return count(minutes, "minute"),
        60..1440 => return count(minutes / 60, "hour"),
        _ => {}
    }
    let zone = jiff::tz::TimeZone::system();
    let date = |at: u64| {
        let time = jiff::Timestamp::from_millisecond(at.try_into().unwrap_or(0));
        time.unwrap_or_default().to_zoned(zone.clone()).date()
    };
    let days = (date(now) - date(at))
        .get_days()
        .max(1)
        .unsigned_abs()
        .into();
    match days {
        1 => "yesterday".into(),
        2..7 => format!("{days} days ago"),
        7..31 => named(days / 7, "week"),
        31..365 => named(days * 2 / 61, "month"),
        _ => named(days / 365, "year"),
    }
}

fn where_from(face: &Face) -> &str {
    if face.source.desktop.is_empty() {
        "Your computer"
    } else {
        &face.source.desktop
    }
}

/// What a screen reader says about it.
fn about(card: &Card) -> String {
    let face = &card.face;
    let what = match &face.link {
        Some(link) => format!("Link, {}, {}", link.title, link.host),
        None if face.text.is_empty() => "Picture".into(),
        None => face.text.chars().take(200).collect(),
    };
    let app = match &*face.source.app {
        "" => String::new(),
        app => format!("{app}, "),
    };
    let time = ago(card.clipping.at, fae_clippings::now());
    format!("{what}. {}, {app}{time}", where_from(face))
}

/// In small letters, unless they have another length then. Places in it are also places in the text.
fn lower(text: &str) -> String {
    let low = text.to_lowercase();
    if low.len() == text.len() {
        low
    } else {
        text.to_ascii_lowercase()
    }
}

fn words_of(text: &str) -> Vec<String> {
    text.split_whitespace().map(str::to_lowercase).collect()
}

fn matches(face: &Face, words: &[String]) -> bool {
    let mut all = vec![&*face.text, &face.source.app, &face.source.desktop];
    if let Some(link) = &face.link {
        all.extend([&*link.title, &link.host]);
    }
    if face.picture.is_some() {
        all.push("picture image");
    }
    let all = all.join("\n").to_lowercase();
    words.iter().all(|word| all.contains(word))
}

/// What is on the clipboard now goes first. If the history has it already, that is this card.
fn with_now<'a>(
    all: &'a [Arc<Card>],
    now: Option<&'a Arc<Card>>,
) -> impl Iterator<Item = &'a Arc<Card>> {
    let is_same = |one: &Arc<Card>, now: &Arc<Card>| {
        let (one, now) = (&one.face, &now.face);
        one.text == now.text && one.picture == now.picture && one.parts == now.parts
    };
    let place = now.and_then(|now| all.iter().position(|one| is_same(one, now)));
    let first = place.map(|place| &all[place]).or(now);
    let rest = all.iter().enumerate();
    let rest = rest.filter(move |(at, _)| Some(*at) != place);
    first.into_iter().chain(rest.map(|(_, card)| card))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_are_easy_to_read() {
        let (minute, hour) = (60_000, 3_600_000);
        let now = 1_750_000_000_000;
        assert_eq!(ago(now - 20_000, now), "Just now");
        assert_eq!(ago(now + minute, now), "Just now");
        assert_eq!(ago(now - minute, now), "1 minute ago");
        assert_eq!(ago(now - 3 * hour, now), "3 hours ago");
        assert_eq!(ago(now - 26 * hour, now), "yesterday");
        assert_eq!(ago(now - 8 * 24 * hour, now), "last week");
        assert_eq!(ago(now - 70 * 24 * hour, now), "2 months ago");
    }

    #[test]
    fn the_clipboard_goes_first_and_only_once() {
        let card = |id: &str, text: &str| {
            let clipping = fae_protocol::Clipping {
                id: id.into(),
                ..Default::default()
            };
            let face = Face {
                text: text.into(),
                ..Face::default()
            };
            Arc::new(Card { clipping, face })
        };
        let all = [card("1", "apple"), card("2", "banana")];
        let ids = |now: Option<Arc<Card>>| {
            let shown = with_now(&all, now.as_ref());
            shown
                .map(|card| card.clipping.id.clone())
                .collect::<Vec<_>>()
        };
        assert_eq!(ids(None), ["1", "2"]);
        assert_eq!(ids(Some(card(NOW, "cherry"))), [NOW, "1", "2"]);
        assert_eq!(ids(Some(card(NOW, "banana"))), ["2", "1"]);
    }

    #[test]
    fn a_click_on_the_button_opens_the_search() {
        let context = crate::ui::plain_context();
        let mut strip = Strip::default();
        strip.open();
        let size = vec2(1000.0, 700.0);
        let mut time = 0.0;
        let mut show = |strip: &mut Strip, events: Vec<egui::Event>| {
            time += 1.0;
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
                time: Some(time),
                events,
                ..Default::default()
            };
            let mut draw = |ui: &mut Ui| assert!(strip.draw(ui.ctx()));
            context.run_ui(input, &mut draw).textures_delta.clear();
        };
        show(&mut strip, vec![]);
        show(&mut strip, vec![]);
        // It is left of the middle.
        let y = size.y - HEIGHT + NAV - ROUND;
        for x in (300..500).step_by(10) {
            let pos = pos2(x as f32, y);
            let press = |pressed| egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            };
            let events = vec![egui::Event::PointerMoved(pos), press(true), press(false)];
            show(&mut strip, events);
            if strip.is_searching {
                break;
            }
        }
        assert!(strip.is_searching);
        // Letters still arrive there.
        show(&mut strip, vec![]);
        show(&mut strip, vec![egui::Event::Text("a".into())]);
        assert_eq!(strip.query, "a");
    }

    #[test]
    fn all_words_have_to_be_there() {
        let face = Face {
            text: "Straße und Köln".into(),
            ..Face::default()
        };
        assert!(matches(&face, &words_of("KÖLN stra")));
        assert!(!matches(&face, &words_of("köln bonn")));
    }

    #[test]
    fn what_was_found_is_marked() {
        let colors = Colors::of(&Context::default());
        let words = words_of("lo");
        let ink = Ink {
            colors: &colors,
            words: &words,
            typefaces: Rc::default(),
        };
        let text = Text::new(FontId::proportional(17.0), colors.text);
        let job = text.job("Hello İ LOud", &ink, 100.0, 9);
        let marked = job.sections.iter();
        let marked = marked.filter(|section| section.format.background != Color32::TRANSPARENT);
        let marked: Vec<_> = marked
            .map(|section| &job.text[section.byte_range.start.0..section.byte_range.end.0])
            .collect();
        assert_eq!(marked, ["lo", "LO"]);
    }
}
