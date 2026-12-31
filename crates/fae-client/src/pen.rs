//! What people draw with, over the desktop and on the whiteboard. While someone has the pen, the
//! desktop gets none of their clicks.

use crate::overlay::{AROUND, Overlay, View, line_height, measure};
use crate::people::People;
use crate::picture::Area;
use crate::session::Remote;
use crate::ui::{Colors, Icon, bold, button, color_of, danger_button, opaque, pressed, ring};
use egui::text::{LayoutJob, TextFormat};
use egui::{
    Frame, Id, Key, KeyboardShortcut, Margin, Modifiers, Pos2, Role, Sense, Stroke, TextEdit, Ui,
    Vec2, WidgetInfo, pos2, vec2,
};
use fae_protocol::{BOARD, Light, Line, OnBoard, Person, Point, Shown, ToServer, Tool};
use std::time::{Duration, Instant};

/// How large the light is, as shares of the desktop's height, and how much a step of the wheel
/// changes that.
const RADIUS: f32 = 0.16;
const RADII: std::ops::RangeInclusive<f32> = 0.04..=0.5;
const STEP: f32 = 1.1;

/// How high the letters are that people write, in pixels of the desktop and of the whiteboard.
const ON_DESKTOP: u16 = 24;
const ON_BOARD: u16 = 32;

/// As in the desktop, which cuts off the rest.
const LONGEST: usize = 500;

/// How much room a text gets at least, in sizes of its letters.
const LEAST: f32 = 8.0;

/// Around the whiteboard, and above it for the tools. In points.
const EDGE: f32 = 24.0;
const TOP: f32 = 60.0;

/// After how long without a line it is news again that someone draws there.
const QUIET: Duration = Duration::from_secs(60);

/// How long someone can confirm that they want to clear everything.
const SURE: Duration = Duration::from_secs(6);

/// How high the panel is that has the tools.
const BAR: f32 = 44.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Surface {
    Desktop,
    Board,
}

/// Two of them are no pens, but people pick them in the same place.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Picked {
    Pen(Tool),
    Eraser,
    Light,
}

const TOOLS: [(Picked, Icon, &str); 8] = [
    (Picked::Pen(Tool::Pen), Icon::Edit, "Pen"),
    (Picked::Pen(Tool::Marker), Icon::Marker, "Highlighter"),
    (Picked::Pen(Tool::Arrow), Icon::Arrow, "Arrow"),
    (Picked::Pen(Tool::Rectangle), Icon::Rectangle, "Rectangle"),
    (Picked::Pen(Tool::Oval), Icon::Oval, "Oval"),
    (Picked::Pen(Tool::Text), Icon::Text, "Text"),
    (Picked::Eraser, Icon::Eraser, "Eraser"),
    (Picked::Light, Icon::Light, "Spotlight"),
];

/// A text that isn't finished.
struct Note {
    at: Point,
    text: String,
    /// The same in the lines that it has on the screen, which everyone gets.
    folded: String,
    /// It has just opened, and wants the keyboard.
    is_new: bool,
}

/// Everything that people draw, and this person's pen.
pub struct Pen {
    remote: Remote,
    over_desktop: Overlay,
    on_board: Overlay,
    /// Where the picture of the desktop and the whiteboard are in the window, in pixels.
    areas: [Area; 2],
    desktop: (u32, u32),
    you: u64,
    is_owner: bool,
    pub may_use_board: bool,
    /// Whether what was on the whiteboard before this person came is here.
    has_all: bool,
    /// When someone else last drew there.
    last: Option<Instant>,
    /// Where someone draws now.
    on: Option<Surface>,
    picked: Picked,
    /// How many drawings this person has begun.
    count: u32,
    is_down: bool,
    /// What the others don't have yet.
    points: Vec<Point>,
    starts: bool,
    /// Where the others see this person on the whiteboard, if that is new.
    pointed: Option<Point>,
    lit: Option<Point>,
    /// The light stays where someone clicked.
    is_pinned: bool,
    radius: f32,
    note: Option<Note>,
    /// Until when a click clears the whiteboard for everyone.
    sure_until: Option<Instant>,
    /// The color around the whiteboard.
    pub around: u32,
    /// Someone wants the whiteboard as a picture.
    pub wants_picture: bool,
}

impl Pen {
    pub fn new(remote: Remote) -> Self {
        let nowhere = Area {
            x: 0.0,
            y: 0.0,
            width: 1.0,
            height: 1.0,
        };
        Self {
            remote,
            over_desktop: Overlay::default(),
            on_board: Overlay::default(),
            areas: [nowhere; 2],
            desktop: (1, 1),
            you: 0,
            is_owner: false,
            may_use_board: false,
            has_all: false,
            last: None,
            on: None,
            picked: Picked::Pen(Tool::Pen),
            count: 0,
            is_down: false,
            points: Vec::new(),
            starts: false,
            pointed: None,
            lit: None,
            is_pinned: false,
            radius: RADIUS,
            note: None,
            sure_until: None,
            around: AROUND[0],
            wants_picture: false,
        }
    }

    // What the desktop tells.

    pub fn set_people(&mut self, people: &[Person]) {
        let you = people.iter().find(|person| person.is_you);
        self.you = you.map_or(0, |you| you.number);
        self.is_owner = you.is_some_and(|you| you.access == fae_protocol::Access::Owner);
        self.over_desktop.keep(people);
        self.on_board.keep(people);
        if people.len() < 2 {
            // There is nobody to see it. The whiteboard is also for later.
            self.over_desktop.clear(0);
            if self.on == Some(Surface::Desktop) {
                self.put_down();
            }
        }
    }

    pub fn set_desktop(&mut self, size: (u32, u32)) {
        self.desktop = size;
    }

    /// Everything over the desktop comes again after connecting.
    pub fn start_over(&mut self) {
        self.over_desktop = Overlay::default();
    }

    /// And everything on the whiteboard after this.
    pub fn set_may_use_board(&mut self, may: bool) {
        self.may_use_board = may;
        self.on_board = Overlay::default();
        self.has_all = false;
        if !may && self.is_on_board() {
            self.put_down();
        }
    }

    pub fn show(&mut self, shown: Shown) {
        if shown.light.is_some() && self.picked == Picked::Light {
            // Someone else has it now, or the owner has turned it off.
            self.lit = None;
            self.is_pinned = false;
            self.picked = Picked::Pen(Tool::Pen);
        }
        self.over_desktop.add(shown);
    }

    /// Returns who has begun to draw there, if that is news.
    pub fn show_on_board(&mut self, shown: Shown) -> Option<u64> {
        let who = shown.lines.first().map(|line| line.person);
        self.on_board.add(shown);
        let had_all = std::mem::replace(&mut self.has_all, true);
        let who = who.filter(|_| had_all)?;
        let last = self.last.replace(Instant::now());
        let is_news = last.is_none_or(|last| last.elapsed() > QUIET);
        (is_news && !self.is_on_board()).then_some(who)
    }

    // What the window needs.

    pub fn is_up(&self) -> bool {
        self.on.is_some()
    }

    pub fn is_on_board(&self) -> bool {
        self.on == Some(Surface::Board)
    }

    /// Whether what someone types isn't for the desktop.
    pub fn has_keyboard(&self) -> bool {
        self.is_on_board() || self.note.is_some()
    }

    /// Whether something here has to be drawn with letters.
    pub fn has_letters(&self) -> bool {
        self.surface().has_letters() || self.note.is_some()
    }

    /// `picture` is where the desktop is, in pixels of the window.
    pub fn place(&mut self, picture: Option<Area>, free: egui::Rect, scale: f32) {
        let (width, height) = (free.width(), free.height());
        let room = [
            (width - 2.0 * EDGE).max(1.0),
            (height - TOP - EDGE).max(1.0),
        ];
        let size = [BOARD.0 as f32, BOARD.1 as f32];
        let fit = (room[0] / size[0]).min(room[1] / size[1]);
        let board = Area {
            x: (free.left() + (width - size[0] * fit) / 2.0) * scale,
            y: (free.top() + TOP + (room[1] - size[1] * fit) / 2.0) * scale,
            width: size[0] * fit * scale,
            height: size[1] * fit * scale,
        };
        self.areas = [picture.unwrap_or(self.areas[0]), board];
    }

    /// What shows now, over the desktop or instead of it.
    pub fn view(&self, scale: f32) -> (&Overlay, View) {
        let is_board = self.is_on_board();
        let view = View {
            area: self.areas[usize::from(is_board)],
            size: self.size(),
            scale,
            is_board,
        };
        (self.surface(), view)
    }

    /// Only what is over the desktop, in a window where that is there.
    pub fn over_desktop(&self, area: Area, scale: f32) -> (&Overlay, View) {
        let view = View {
            area,
            size: self.desktop,
            scale,
            is_board: false,
        };
        (&self.over_desktop, view)
    }

    /// Only what is on the whiteboard.
    pub fn board(&self) -> &Overlay {
        &self.on_board
    }

    fn surface(&self) -> &Overlay {
        if self.is_on_board() {
            &self.on_board
        } else {
            &self.over_desktop
        }
    }

    fn surface_mut(&mut self) -> &mut Overlay {
        if self.is_on_board() {
            &mut self.on_board
        } else {
            &mut self.over_desktop
        }
    }

    fn size(&self) -> (u32, u32) {
        if self.is_on_board() {
            BOARD
        } else {
            self.desktop
        }
    }

    /// Does what is due. Returns whether to draw again.
    pub fn wait(&mut self) -> bool {
        let is_over = |until: &mut Instant| *until <= Instant::now();
        let is_unsure = self.sure_until.take_if(is_over).is_some();
        self.over_desktop.fade() | self.on_board.fade() | is_unsure
    }

    pub fn next(&self) -> Option<Instant> {
        let fades = [self.over_desktop.next_fade(), self.on_board.next_fade()];
        fades.into_iter().chain([self.sure_until]).flatten().min()
    }

    // What the person does.

    pub fn take(&mut self, on: Surface) {
        self.put_down();
        self.on = Some(on);
        // There is no light on the whiteboard.
        if on == Surface::Board && self.picked == Picked::Light {
            self.picked = Picked::Pen(Tool::Pen);
        }
    }

    pub fn put_down(&mut self) {
        self.finish_note();
        self.release();
        self.turn_off();
        self.sure_until = None;
        self.on = None;
    }

    /// Where that is on what someone draws on. The position is in pixels of the window.
    fn find(&self, [x, y]: [f32; 2]) -> Point {
        let area = self.areas[usize::from(self.is_on_board())];
        let size = self.size();
        Point {
            x: ((x - area.x) / area.width * size.0 as f32).floor() as i32,
            y: ((y - area.y) / area.height * size.1 as f32).floor() as i32,
        }
    }

    pub fn press(&mut self, position: [f32; 2]) {
        let place = self.find(position);
        let is_inside =
            (0..BOARD.0 as i32).contains(&place.x) && (0..BOARD.1 as i32).contains(&place.y);
        if self.is_on_board() && !is_inside {
            self.finish_note();
            return;
        }
        match self.picked {
            Picked::Light => {
                self.is_pinned = !self.is_pinned;
                self.lit = Some(place);
                self.shine();
            }
            // The click only ends the last one.
            Picked::Pen(Tool::Text) => {
                if !self.finish_note() {
                    self.write_at(place);
                }
            }
            Picked::Eraser => {
                self.is_down = true;
                self.points.push(place);
            }
            Picked::Pen(_) => {
                self.is_down = true;
                self.count += 1;
                self.starts = true;
                self.points.push(place);
            }
        }
    }

    /// Returns whether that changes something here.
    pub fn moved(&mut self, position: [f32; 2]) -> bool {
        let place = self.find(position);
        if self.is_on_board() {
            self.pointed = Some(place);
        }
        if self.is_down {
            self.points.push(place);
        } else if self.picked == Picked::Light && !self.is_pinned {
            self.lit = Some(place);
        }
        self.is_down || self.pointed.is_some() || self.picked == Picked::Light
    }

    pub fn release(&mut self) {
        // `flush` also moves the light, which has nothing to do with buttons.
        self.send_points();
        self.is_down = false;
    }

    /// The wheel changes how large the light is.
    pub fn turn(&mut self, steps: f32) {
        if self.lit.is_some() {
            let radius = self.radius * STEP.powf(steps);
            self.radius = radius.clamp(*RADII.start(), *RADII.end());
            self.shine();
        }
    }

    /// Sends what has come together since the last picture on the screen.
    pub fn flush(&mut self, context: &egui::Context) {
        if self.picked == Picked::Eraser {
            for place in std::mem::take(&mut self.points) {
                self.erase(context, place);
            }
        }
        self.send_points();
        if let Some(place) = self.pointed.take()
            && self.is_on_board()
            && !self.is_down
        {
            self.remote.send(ToServer::OnBoard(OnBoard::Point(place)));
        }
        if self.picked == Picked::Light && !self.is_pinned {
            self.shine();
        }
    }

    fn send_points(&mut self) {
        let Picked::Pen(tool) = self.picked else {
            return;
        };
        if self.points.is_empty() {
            return;
        }
        let line = Line {
            person: self.you,
            starts: std::mem::take(&mut self.starts),
            tool,
            points: std::mem::take(&mut self.points),
            number: self.count,
            text: String::new(),
            size: 0,
        };
        self.draw(line);
    }

    fn draw(&mut self, line: Line) {
        self.surface_mut().draw(line.clone());
        self.remote.send(if self.is_on_board() {
            ToServer::OnBoard(OnBoard::Draw(line))
        } else {
            ToServer::Draw(line)
        });
    }

    fn erase(&mut self, context: &egui::Context, place: Point) {
        // On the whiteboard, everyone may erase everything.
        let is_anyones = self.is_on_board() || self.is_owner;
        let whose = (!is_anyones).then_some(self.you);
        if let Some(mark) = self.surface().find(context, place, whose) {
            self.surface_mut().erase(mark);
            self.remote.send(if self.is_on_board() {
                ToServer::OnBoard(OnBoard::Erase(mark))
            } else {
                ToServer::Erase(mark)
            });
        }
    }

    /// Returns whether there was something.
    pub fn undo(&mut self) -> bool {
        let you = self.you;
        let had = self.surface().has_lines(you);
        self.surface_mut().undo(you);
        self.remote.send(if self.is_on_board() {
            ToServer::OnBoard(OnBoard::Undo)
        } else {
            ToServer::UndoDrawing
        });
        had
    }

    /// Whether there is something over the desktop that this person can clear.
    pub fn can_clear_desktop(&self) -> bool {
        self.over_desktop.can_clear(self.is_owner, self.you)
    }

    pub fn clear(&mut self) {
        let whose = if self.is_owner { 0 } else { self.you };
        self.surface_mut().clear(whose);
        self.remote.send(if self.is_on_board() {
            ToServer::OnBoard(OnBoard::Clear)
        } else {
            ToServer::ClearDrawings
        });
        // It goes out with the drawings.
        self.shine();
    }

    fn shine(&mut self) {
        let Some(place) = self.lit else { return };
        self.send_light(place, (self.radius * self.desktop.1 as f32).round() as u16);
    }

    fn turn_off(&mut self) {
        if self.lit.take().is_some() {
            self.send_light(Point { x: 0, y: 0 }, 0);
        }
        self.is_pinned = false;
    }

    fn send_light(&mut self, place: Point, radius: u16) {
        let light = Light {
            person: self.you,
            place,
            radius,
        };
        if self.over_desktop.set_light(light) {
            self.remote.send(ToServer::Light(light));
        }
    }

    // Texts.

    fn letters(&self) -> u16 {
        if self.is_on_board() {
            ON_BOARD
        } else {
            ON_DESKTOP
        }
    }

    fn write_at(&mut self, Point { x, y }: Point) {
        let size = f32::from(self.letters());
        let (width, height) = self.size();
        let inside = |place: f32, most: f32| place.min(most).max(0.0).round() as i32;
        self.note = Some(Note {
            at: Point {
                x: inside(x as f32, width as f32 - LEAST * size),
                // The mouse points at the middle of the first line.
                y: inside(
                    y as f32 - line_height(size) / 2.0,
                    height as f32 - line_height(size),
                ),
            },
            text: String::new(),
            folded: String::new(),
            is_new: true,
        });
    }

    /// Returns whether there was something.
    fn finish_note(&mut self) -> bool {
        let Some(note) = self.note.take() else {
            return false;
        };
        let text = note.folded.trim_end().to_owned();
        if text.trim().is_empty() {
            return false;
        }
        self.count += 1;
        self.draw(Line {
            person: self.you,
            starts: true,
            tool: Tool::Text,
            points: vec![note.at],
            number: self.count,
            text,
            size: self.letters(),
        });
        true
    }

    /// The field for a text, over everything else that is drawn. `scale` is how many pixels a
    /// point has.
    pub fn draw_note(&mut self, context: &egui::Context, scale: f32) {
        let area = self.areas[usize::from(self.is_on_board())];
        let size = f32::from(self.letters());
        let width = self.size().0 as f32;
        let color = opaque(color_of(self.you));
        let Some(note) = &mut self.note else { return };
        // From its own pixels to points.
        let fit = area.width / width / scale;
        let place = pos2(
            area.x / scale + note.at.x as f32 * fit,
            area.y / scale + note.at.y as f32 * fit,
        );
        let room = (width - note.at.x as f32) * fit;
        let font = bold(size * fit);
        let id = Id::unique("note");
        let (mut finishes, mut drops) = (false, false);
        egui::Area::new(Id::unique("note area"))
            .order(egui::Order::Middle)
            .fixed_pos(place)
            .default_width(room)
            .constrain(false)
            .show(context, |ui| {
                if ui.memory(|memory| memory.has_focus(id)) {
                    finishes = pressed(ui, Key::Enter);
                    drops = pressed(ui, Key::Escape);
                }
                // It is as high as its text.
                ui.spacing_mut().interact_size.y = 0.0;
                let mut rows = Vec::new();
                let mut lay_out = |ui: &Ui, text: &dyn egui::TextBuffer, _: f32| {
                    let format = TextFormat {
                        font_id: font.clone(),
                        line_height: Some(line_height(font.size)),
                        color,
                        ..Default::default()
                    };
                    let mut job = LayoutJob::single_section(text.as_str().to_owned(), format);
                    job.wrap.max_width = room;
                    let galley = ui.painter().layout_job(job);
                    rows = galley.rows.iter().map(|row| row.text()).collect();
                    galley
                };
                let (wide, _) = measure(context, &note.text, font.size);
                let edit = TextEdit::multiline(&mut note.text)
                    .id(id)
                    .frame(Frame::NONE)
                    .margin(Margin::ZERO)
                    .desired_rows(1)
                    .font(font.clone())
                    .desired_width((wide + font.size).min(room))
                    .clip_text(false)
                    .char_limit(LONGEST)
                    .layouter(&mut lay_out)
                    .return_key(KeyboardShortcut::new(Modifiers::SHIFT, Key::Enter));
                let paper = ui.painter().add(egui::Shape::Noop);
                let response = ui.add(edit);
                response
                    .widget_info(|| WidgetInfo::labeled(Role::MultilineTextInput, true, "Text"));
                let around = response.rect.expand(5.0);
                let fill = egui::Color32::from_white_alpha(217);
                let edge = Stroke::new(2.0, color);
                let kind = egui::StrokeKind::Inside;
                let shape = egui::epaint::RectShape::new(around, 4.0, fill, edge, kind);
                ui.painter().set(paper, shape);
                if std::mem::take(&mut note.is_new) {
                    response.request_focus();
                } else if response.lost_focus() {
                    finishes = true;
                }
                let rows: Vec<&str> = rows.iter().map(|row: &String| row.trim_end()).collect();
                note.folded = rows.join("\n");
            });
        if drops {
            self.note = None;
        } else if finishes {
            self.finish_note();
        }
    }

    // What shows.

    /// Does what the keys do that no part of the panel has.
    pub fn follow_keys(&mut self, context: &egui::Context) {
        if !self.is_on_board() || self.note.is_some() {
            return;
        }
        let undoes = KeyboardShortcut::new(Modifiers::COMMAND, Key::Z);
        if context.input_mut(|input| input.consume_shortcut(&undoes)) {
            self.undo();
        }
        let has_focus = context.memory(|memory| memory.focused().is_some());
        if !has_focus
            && self.picked == Picked::Pen(Tool::Text)
            && context.input(|input| input.key_pressed(Key::Enter))
        {
            // Someone writes without a mouse.
            let below = self.surface().bottom();
            self.write_at(Point {
                x: 80,
                y: below + 60,
            });
        }
        if context.input(|input| input.key_pressed(Key::Escape)) {
            self.put_down();
        }
    }

    /// Everything with letters, below the panel.
    pub fn paint(&mut self, context: &egui::Context, people: &People, scale: f32) {
        self.around = AROUND[usize::from(context.theme() == egui::Theme::Dark)];
        let (overlay, view) = self.view(scale);
        let painter = context.layer_painter(egui::LayerId::background());
        overlay.paint_texts(&painter, view);
        overlay.paint_pointers(&painter, view, people);
    }

    pub fn bar(&mut self, ui: &mut Ui) {
        let is_on_board = self.is_on_board();
        ui.set_height(BAR);
        ui.spacing_mut().item_spacing.x = 2.0;
        ui.add_space(6.0);
        for (tool, icon, label) in TOOLS {
            if tool == Picked::Light && is_on_board {
                continue;
            }
            let is_on = self.picked == tool;
            let fill = is_on.then(|| opaque(color_of(self.you)));
            let response = round_button(ui, icon, label, fill, true);
            response.widget_info(|| WidgetInfo::selected(Role::RadioButton, true, is_on, label));
            let about = if tool == Picked::Light {
                "Spotlight: click to keep it in place, scroll to resize"
            } else {
                label
            };
            if response.on_hover_text(about).clicked() && !is_on {
                self.finish_note();
                self.release();
                self.turn_off();
                self.picked = tool;
            }
        }
        ui.add_space(4.0);
        ui.spacing_mut().item_spacing.x = 6.0;
        let can_undo = self.surface().has_lines(self.you);
        let undo = round_button(ui, Icon::Undo, "Undo", None, can_undo);
        if undo.on_hover_text("Undo").clicked() && can_undo {
            self.undo();
        }
        if is_on_board {
            let save = round_button(ui, Icon::Save, "Save as picture", None, true);
            if save.on_hover_text("Save as picture").clicked() {
                self.finish_note();
                self.wants_picture = true;
            }
        }
        // It always has its place, so that the tools don't move while someone draws.
        let can_clear = self.surface().can_clear(self.is_owner, self.you);
        let clear = ui.add_enabled_ui(can_clear, |ui| {
            let size = vec2(0.0, 32.0);
            match self.sure_until {
                Some(_) => danger_button(ui, "Clear everything?", size).clicked(),
                None => button(ui, "Clear", false, size).clicked(),
            }
        });
        if clear.inner {
            // Nothing brings back what others have drawn on the whiteboard.
            if self.sure_until.take().is_some() || !is_on_board || !self.is_owner {
                self.clear();
            } else {
                self.sure_until = Some(Instant::now() + SURE);
            }
        }
        if button(ui, "Done", true, vec2(0.0, 32.0)).clicked() {
            self.put_down();
        }
        ui.add_space(6.0);
    }
}

fn round_button(
    ui: &mut Ui,
    icon: Icon,
    label: &str,
    fill: Option<egui::Color32>,
    is_enabled: bool,
) -> egui::Response {
    let colors = Colors::of(ui.ctx());
    let (area, response) = ui.allocate_exact_size(Vec2::splat(32.0), Sense::click());
    response.widget_info(|| WidgetInfo::labeled(Role::Button, is_enabled, label));
    let middle: Pos2 = area.center();
    if let Some(fill) = fill {
        ui.painter().circle_filled(middle, 16.0, fill);
    } else if response.hovered() && is_enabled {
        ui.painter().circle_filled(middle, 16.0, colors.fill);
    }
    let color = match fill {
        Some(_) => egui::Color32::WHITE,
        None if is_enabled => colors.text,
        None => colors.dim.gamma_multiply(0.45),
    };
    icon.paint(ui.painter(), middle, 20.0, Stroke::new(1.5, color));
    ring(ui, &response, 16.0);
    response
}
