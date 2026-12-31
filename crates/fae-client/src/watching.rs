//! One recording while someone watches it: its controls, the search in it, and questions about it.

use crate::asking::{About, Asking, Place};
use crate::chat::when;
use crate::courier::Film;
use crate::finding::Search;
use crate::overlay::{Overlay, View};
use crate::people::People;
use crate::picture;
use crate::player::{News, Play, Player, Watched};
use crate::recordings::lasted;
use crate::session::{Frame, Remote};
use crate::timeline::{self, Can, Only, Timeline, Wish, point_out};
use crate::ui::{
    Colors, Icon, bold, button, card, cross, icon_button, main_icon_button, ring, row,
};
use egui::{
    Align, Align2, Area, Color32, ComboBox, Context, Id, Key, Layout, Modal, Modifiers, Order,
    Rect, RichText, Role, ScrollArea, Sense, Ui, Vec2, WidgetInfo, pos2, vec2,
};
use fae_protocol::{Moment, Person, Received, Recorded, RecordingsTold, Shown};
use std::time::{Duration, Instant};

/// How far before now time travel starts, and how far the arrow keys go, in milliseconds.
const BACK: i64 = 10_000;
const STEP: i64 = 5000;

/// How long the controls stay while nobody moves the mouse, and the mark around what was found.
const REST: Duration = Duration::from_secs(3);
const POINT_OUT: Duration = Duration::from_millis(2500);

const SPEEDS: [f32; 5] = [0.5, 1.0, 2.0, 4.0, 8.0];

const EDGE: f32 = 12.0;
const WIDTH: f32 = 896.0;

/// How wide what is beside the picture is. In a narrower window than this it is over the picture.
const BESIDE: f32 = 336.0;
const NARROW: f32 = 768.0;

/// What is beside the picture.
#[derive(Clone, Copy, PartialEq)]
enum Beside {
    Search,
    Asking,
}

pub struct Watching {
    recording: Recorded<'static>,
    remote: Remote,
    player: Player,
    play: Play,
    now: Option<Watched>,
    overlay: Overlay,
    people: People,
    problem: String,
    /// Of the desktop then.
    size: (u32, u32),
    /// Where the picture is, in points.
    area: Option<Rect>,
    /// When to hide the controls. None if they are hidden.
    rests_at: Option<Instant>,
    timeline: Timeline,
    beside: Option<Beside>,
    search: Search,
    asking: Asking,
    /// The search takes the keyboard when it shows next.
    wants_focus: bool,
    /// Something that was found, and until when to mark it.
    pointed_out: Option<([u16; 4], Instant)>,
    /// What someone may want to save as a video, if they still do after reading about it.
    exporting: Option<Exporting>,
}

struct Exporting {
    film: Film,
    /// The name for the file.
    name: String,
    about: String,
}

/// Such as 1:02:09.
pub fn length(milliseconds: u32) -> String {
    let seconds = milliseconds / 1000;
    let (hours, minutes, seconds) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    if hours > 0 {
        format!("{hours}:{minutes:02}:{seconds:02}")
    } else {
        format!("{minutes}:{seconds:02}")
    }
}

/// What the clock said, in this form.
pub fn clock(started: u64, milliseconds: u32, form: &str) -> String {
    let milliseconds = started as i64 * 1000 + i64::from(milliseconds);
    let time = jiff::Timestamp::from_millisecond(milliseconds).unwrap_or_default();
    let time = time.to_zoned(jiff::tz::TimeZone::system());
    time.strftime(form).to_string()
}

/// Someone who goes back in time knows the time of day.
fn time(recording: &Recorded, at: u32) -> String {
    if recording.is_memory {
        clock(recording.started, at, "%H:%M:%S")
    } else {
        length(at)
    }
}

impl Watching {
    /// Starts at something that was found, if there is that.
    pub fn new(
        recording: Recorded<'static>,
        moment: Option<&Moment>,
        remote: Remote,
        player: Player,
    ) -> Self {
        let is_on = !recording.is_memory && moment.is_none();
        let play = Play {
            is_on,
            speed: 1.0,
            is_heard: true,
        };
        // Whoever goes back looks around first.
        let start = if recording.is_memory { -BACK } else { 0 };
        player.seek(moment.map_or(start, |moment| moment.at.into()));
        player.play(play);
        let mut watching = Self {
            recording,
            asking: Asking::new(remote.clone()),
            remote,
            player,
            play,
            now: None,
            overlay: Overlay::default(),
            people: People::default(),
            problem: String::new(),
            size: (0, 0),
            area: None,
            rests_at: Some(Instant::now() + REST),
            timeline: Timeline::default(),
            beside: None,
            search: Search::default(),
            wants_focus: false,
            pointed_out: None,
            exporting: None,
        };
        if let Some(moment) = moment {
            watching.point_out(moment);
        }
        watching
    }

    pub fn is_of(&self, recording: &str) -> bool {
        self.recording.id == recording
    }

    pub fn complain(&mut self, reason: String) {
        self.problem = reason;
    }

    pub fn hear(&mut self, context: &Context, told: RecordingsTold) {
        match told {
            RecordingsTold::Found { words, moments } => {
                if self.search.hear(words, moments) {
                    self.timeline.found = self.search.found().iter().map(|one| one.at).collect();
                }
            }
            RecordingsTold::Apps {
                recording,
                stretches,
                icons,
                busy,
                ..
            } if self.is_of(recording) => {
                // It starts with what was in front already when that piece started.
                let start = stretches.first().map_or(u32::MAX, |stretch| stretch.at);
                self.timeline
                    .set_apps(context, start, stretches, icons, busy);
            }
            RecordingsTold::Answer {
                number,
                text,
                is_done,
                problem,
            } => {
                let recording = &self.recording;
                let time = |place: &Place| time(recording, place.at);
                self.asking.talk.hear(number, text, is_done, problem, time);
            }
            _ => {}
        }
    }

    /// For the player.
    pub fn pass_on(&self, message: Received) {
        self.player.hear(message);
    }

    /// Returns the picture, if that is what has come.
    pub fn watched(&mut self, context: &Context, news: News) -> Option<Frame> {
        match news {
            News::Now(now) => {
                self.play.is_on = now.is_playing;
                self.now = Some(now);
            }
            News::Over => self.overlay = Overlay::default(),
            News::Shown(shown) => self.show(shown),
            News::People(people) => {
                self.overlay.keep(&people);
                self.set_people(context, people);
            }
            News::Peek(at, picture) => self.timeline.set_picture(context, at, picture),
            News::Frame(frame) => {
                self.size = (frame.width, frame.height);
                return Some(frame);
            }
        }
        None
    }

    /// What was drawn over the desktop then. Everything is in pixels.
    pub fn overlay(&mut self, area: picture::Area, scale: f32) -> (&Overlay, View) {
        let corner = pos2(area.x, area.y) / scale;
        self.area = Some(Rect::from_min_size(
            corner,
            vec2(area.width, area.height) / scale,
        ));
        let view = View {
            area,
            size: self.size,
            scale,
            is_board: false,
        };
        (&self.overlay, view)
    }

    /// How much of the window the picture leaves free on the left, so that nothing hides what
    /// someone looks for.
    pub fn taken(&self, width: f32) -> f32 {
        if self.beside.is_some() && width >= NARROW {
            EDGE + BESIDE
        } else {
            0.0
        }
    }

    fn show(&mut self, mut shown: Shown) {
        if self.people.others().nth(1).is_none() {
            // Then it needs no name.
            for pointer in &mut shown.pointers {
                pointer.look = fae_protocol::Look::Arrow;
            }
        }
        self.overlay.add(shown);
    }

    fn set_people(&mut self, context: &Context, people: Vec<Person<'static>>) {
        self.people.set(context, people);
    }

    fn change(&mut self, play: Play) {
        if play != self.play {
            self.play = play;
            self.player.play(play);
        }
    }

    fn go_to(&mut self, at: i64) {
        if let Some(now) = &mut self.now {
            let at = at.clamp(now.start.into(), now.end.max(now.start).into());
            now.at = at as u32;
            self.player.seek(at);
        }
    }

    /// Shows where the words are, for a moment.
    fn point_out(&mut self, moment: &Moment) {
        self.pointed_out =
            (!moment.text.is_empty()).then(|| (moment.place, Instant::now() + POINT_OUT));
    }

    fn draw_pointed_out(&mut self, context: &Context) {
        self.pointed_out.take_if(|(_, end)| *end <= Instant::now());
        let Some((place, end)) = self.pointed_out else {
            return;
        };
        context.request_repaint_after(end.saturating_duration_since(Instant::now()));
        if let Some(area) = self.area
            && self.size.0 > 0
        {
            let scale = area.width() / self.size.0 as f32;
            let [left, top, width, height] = place.map(|part| f32::from(part) * scale);
            let corner = area.min + vec2(left, top);
            point_out(context, Rect::from_min_size(corner, vec2(width, height)));
        }
    }

    fn open_beside(&mut self, beside: Option<Beside>) {
        self.beside = beside;
        match beside {
            Some(Beside::Search) => self.wants_focus = true,
            Some(Beside::Asking) => self.asking.open(),
            None => {}
        }
        if beside != Some(Beside::Search) {
            self.timeline.found.clear();
            self.timeline.only = Only::default();
        } else if !self.search.words().is_empty() {
            self.search.look_again();
        }
    }

    /// All of it, or only the part that is chosen.
    fn ask_to_export(&mut self, is_all: bool) {
        let Some(now) = self.now else { return };
        let recording = &self.recording;
        let chosen = self.timeline.chosen().filter(|_| !is_all);
        let (since, until) = chosen.map_or((now.start, now.end), |part| {
            (part.from as u32, part.to.ceil() as u32)
        });
        let long = lasted(until.saturating_sub(since));
        let about = if is_all {
            format!("The whole recording, {long}.")
        } else {
            let [from, to] = [since, until].map(|at| time(recording, at));
            format!("{from} to {to}, {long}.")
        };
        let when = clock(recording.started, since, "%Y-%m-%d %H.%M");
        self.exporting = Some(Exporting {
            film: Film {
                recording: recording.id.to_string(),
                since,
                until,
            },
            // Such as ":32", for one without a name.
            name: match recording.title.strip_prefix(':') {
                Some(display) => format!("Desktop {display} {when}.mp4"),
                None => format!("{} {when}.mp4", recording.title),
            },
            about,
        });
    }

    /// Returns what someone wants to save, and the name for the file.
    pub fn draw_exporting(&mut self, context: &Context) -> Option<(Film, String)> {
        let exporting = self.exporting.as_ref()?;
        let shown = Modal::new(Id::unique("exporting"))
            .backdrop_color(Color32::TRANSPARENT)
            .frame(card(Colors::of(context), 28).inner_margin(24))
            .show(context, |ui| {
                ui.set_width(336.0);
                ui.spacing_mut().item_spacing = vec2(4.0, 0.0);
                let mut closes = false;
                row(ui, 32.0, |ui| {
                    ui.label(RichText::new("Export video").font(bold(26.0)));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        closes = cross(ui, "Close", true).clicked();
                    });
                });
                ui.add_space(16.0);
                ui.label(&exporting.about);
                ui.add_space(8.0);
                let warning =
                    "The video isn\u{2019}t encrypted. Anyone who has the file can watch it.";
                ui.label(RichText::new(warning).color(Colors::of(context).dim));
                ui.add_space(20.0);
                let size = vec2(ui.available_width(), 48.0);
                (closes, button(ui, "Export", true, size).clicked())
            });
        let (closes, saves) = shown.inner;
        if !saves {
            if closes || shown.should_close() {
                self.exporting = None;
            }
            return None;
        }
        self.exporting
            .take()
            .map(|exporting| (exporting.film, exporting.name))
    }

    /// `agents` are those that this person can ask. Returns whether it stays open.
    pub fn draw(
        &mut self,
        context: &Context,
        is_muted: bool,
        agents: &[String],
        may_export: bool,
    ) -> bool {
        let can = Can {
            ask: !agents.is_empty(),
            export: may_export,
        };
        let mut play = Play {
            is_heard: !is_muted,
            ..self.play
        };
        let is_typing = context.egui_wants_keyboard_input();
        let is_busy = context.memory(|memory| memory.focused().is_some());
        let (by, turns, mut closes, stirs) = context.input_mut(|input| {
            let stirs = input.pointer.delta() != Vec2::ZERO || !input.events.is_empty();
            let mut key = |key, may: bool| may && input.consume_key(Modifiers::NONE, key);
            let by = i64::from(key(Key::ArrowRight, !is_typing))
                - i64::from(key(Key::ArrowLeft, !is_typing));
            let turns = key(Key::Space, !is_busy);
            (by, turns, key(Key::Escape, true), stirs)
        });
        // Command on a Mac.
        if context.input_mut(|input| input.consume_key(Modifiers::COMMAND, Key::F)) {
            self.open_beside(Some(Beside::Search));
        }
        if by != 0
            && let Some(now) = self.now
        {
            self.go_to(i64::from(now.at) + by * STEP);
        }
        if closes && self.exporting.take().is_some() {
            closes = false;
        }
        if closes && self.beside.is_some() {
            self.open_beside(None);
            closes = false;
        }
        if agents.is_empty() && self.beside == Some(Beside::Asking) {
            self.open_beside(None);
        }
        let screen = context.content_rect();
        if !self.problem.is_empty() {
            let painter = context.layer_painter(egui::LayerId::background());
            let font = egui::FontId::proportional(16.0);
            let middle = Align2::CENTER_CENTER;
            painter.text(screen.center(), middle, &self.problem, font, Color32::WHITE);
        }
        self.draw_pointed_out(context);
        if stirs {
            self.rests_at = Some(Instant::now() + REST);
        }
        if self.beside.is_none() {
            self.rests_at.take_if(|time| *time <= Instant::now());
        }
        if self.rests_at.is_none() {
            self.change(play);
            return !closes;
        }
        closes |= self.draw_head(context, can);
        let colors = Colors::of(context);
        let foot = Area::new(Id::unique("recording's time"))
            .order(Order::Foreground)
            .anchor(Align2::CENTER_BOTTOM, vec2(0.0, -EDGE));
        let foot = foot.show(context, |ui| {
            card(colors, 26).inner_margin(8).show(ui, |ui| {
                ui.set_width((screen.width() - 2.0 * EDGE - 16.0).min(WIDTH));
                row(ui, timeline::HEIGHT, |ui| {
                    self.controls(ui, &mut play, can);
                });
            })
        });
        let wanted = self.draw_beside(context, agents, foot.response.rect.top() - EDGE);
        if let Some(at) = wanted {
            play.is_on = false;
            self.go_to(at.into());
        }
        if foot.response.contains_pointer() || is_busy {
            // Someone still needs them.
            self.rests_at = Some(Instant::now() + REST);
        }
        if turns {
            play.is_on = !play.is_on;
        }
        self.change(play);
        if let Some(rests_at) = self.rests_at {
            context.request_repaint_after(rests_at.saturating_duration_since(Instant::now()));
        }
        !closes
    }

    /// Returns whether to close it.
    fn draw_head(&mut self, context: &Context, can: Can) -> bool {
        let head = Area::new(Id::unique("recording's name"))
            .order(Order::Foreground)
            .anchor(Align2::CENTER_TOP, vec2(0.0, EDGE));
        let shown = head.show(context, |ui| {
            let frame = card(Colors::of(context), 22).inner_margin(8);
            frame
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        let recording = &self.recording;
                        let name = if recording.is_memory {
                            recording.title.clone().into_owned()
                        } else {
                            format!("{}, {}", recording.title, when(recording.started))
                        };
                        ui.add_space(8.0);
                        ui.label(RichText::new(name).font(bold(15.0)));
                        let buttons = [
                            (Beside::Asking, Icon::Chat, "Ask an agent", can.ask),
                            (Beside::Search, Icon::Search, "Search", true),
                        ];
                        for (beside, icon, label, _) in buttons.into_iter().filter(|one| one.3) {
                            let is_open = self.beside == Some(beside);
                            if switch_button(ui, icon, label, is_open) {
                                self.open_beside((!is_open).then_some(beside));
                            }
                        }
                        if can.export && icon_button(ui, Icon::Save, "Export video", 28.0).clicked()
                        {
                            self.ask_to_export(true);
                        }
                        cross(ui, "Close", true).clicked()
                    })
                    .inner
                })
                .inner
        });
        shown.inner
    }

    /// Returns the moment that someone wants to see.
    fn draw_beside(&mut self, context: &Context, agents: &[String], bottom: f32) -> Option<u32> {
        let beside = self.beside?;
        let area = Area::new(Id::unique("beside the recording"))
            .order(Order::Foreground)
            .fixed_pos(pos2(EDGE, EDGE));
        let shown = area.show(context, |ui| {
            let frame = card(Colors::of(context), 22).inner_margin(14);
            frame
                .show(ui, |ui| {
                    ui.set_width(BESIDE - 28.0);
                    // For what isn't in the list.
                    let most = (bottom - EDGE - 180.0).max(120.0);
                    match beside {
                        Beside::Search => self.draw_search(ui, most),
                        Beside::Asking => self.draw_asking(ui, agents, most),
                    }
                })
                .inner
        });
        shown.inner
    }

    fn draw_asking(&mut self, ui: &mut Ui, agents: &[String], most: f32) -> Option<u32> {
        let now = self.now?;
        let chosen = self.timeline.chosen();
        let (since, until) = chosen.map_or((now.start, now.end), |part| {
            (part.from as u32, part.to.ceil() as u32)
        });
        let recording = &self.recording;
        let [from, to] = [since, until].map(|at| time(recording, at));
        let about = About {
            recording: &recording.id,
            since,
            until,
            clock: &clock(recording.started, 0, "%A, %-d %B %Y, %H:%M:%S"),
            name: &format!("{from} to {to}"),
        };
        self.asking.draw(ui, agents, &about, most)
    }

    fn draw_search(&mut self, ui: &mut Ui, most: f32) -> Option<u32> {
        ui.spacing_mut().item_spacing.y = 10.0;
        let field = self.search.draw_field(ui, "Search this recording");
        if std::mem::take(&mut self.wants_focus) {
            field.request_focus();
        }
        if field.changed() && self.search.words().is_empty() {
            self.timeline.found.clear();
        }
        let (apps, kinds) = (self.timeline.apps(), self.timeline.kinds());
        let kinds = kinds.into_iter().map(|kind| Only {
            kind: kind.into(),
            ..Only::default()
        });
        let apps = apps.iter().map(|app| Only {
            app: app.clone(),
            ..Only::default()
        });
        let mut only = self.timeline.only.clone();
        for choices in [kinds.collect(), apps.collect::<Vec<_>>()] {
            // One is no choice.
            if choices.len() < 2 {
                continue;
            }
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = Vec2::splat(6.0);
                for one in choices {
                    let is_on = only == one;
                    if draw_choice(ui, &self.timeline, &one, is_on) {
                        only = if is_on { Only::default() } else { one };
                    }
                }
            });
        }
        if only != self.timeline.only {
            self.timeline.only = only;
            self.search.look_again();
        }
        (self.search).ask(ui, &self.remote, &self.recording.id, &self.timeline.only);
        let recording = &self.recording;
        let timeline = &self.timeline;
        let most = most - 60.0;
        // The space that there is otherwise is what it needed the last time.
        let list = ScrollArea::vertical()
            .max_height(most)
            .min_scrolled_height(most);
        let wanted = list.show(ui, |ui| {
            let time = |moment: &Moment| time(recording, moment.at);
            let wanted = self.search.draw_found(ui, time, Some(timeline)).cloned();
            self.search.draw_last(ui);
            wanted
        });
        let moment = wanted.inner?;
        self.search.remember(ui.ctx());
        self.point_out(&moment);
        Some(moment.at)
    }

    fn controls(&mut self, ui: &mut Ui, play: &mut Play, can: Can) {
        ui.spacing_mut().item_spacing.x = 14.0;
        let (icon, label) = if play.is_on {
            (Icon::Pause, "Pause")
        } else {
            (Icon::Play, "Play")
        };
        if main_icon_button(ui, icon, label, 36.0).clicked() {
            play.is_on = !play.is_on;
        }
        let Some(now) = self.now else {
            return;
        };
        ui.label(time(&self.recording, now.at));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let name = |speed: f32| format!("{speed}×");
            let list = ComboBox::from_id_salt("speed")
                .width(72.0)
                .selected_text(name(play.speed))
                .show_ui(ui, |ui| {
                    for speed in SPEEDS {
                        ui.selectable_value(&mut play.speed, speed, name(speed));
                    }
                });
            ring(ui, &list.response, 12.0);
            list.response.widget_info(|| {
                let mut info = WidgetInfo::labeled(Role::ComboBox, true, "Speed");
                info.current_text_value = Some(name(play.speed));
                info
            });
            let end = if now.is_on {
                "Now".to_owned()
            } else {
                time(&self.recording, now.end)
            };
            ui.label(RichText::new(end).color(Colors::of(ui.ctx()).dim));
            let recording = &self.recording;
            let time = |at| time(recording, at);
            match self.timeline.draw(ui, now, &time, can) {
                Some(Wish::Seek(at)) if at != now.at => self.go_to(at.into()),
                Some(Wish::Peek(at)) => self.player.peek(at),
                Some(Wish::Ask) => self.open_beside(Some(Beside::Asking)),
                Some(Wish::Export) => self.ask_to_export(false),
                _ => {}
            }
        });
    }
}

/// A round button that shows whether what it opens is open.
fn switch_button(ui: &mut Ui, icon: Icon, label: &str, is_on: bool) -> bool {
    let behind = ui.painter().add(egui::Shape::Noop);
    let response = icon_button(ui, icon, label, 28.0);
    response.widget_info(|| WidgetInfo::selected(Role::Button, true, is_on, label));
    if is_on && !response.hovered() {
        let fill = Colors::of(ui.ctx()).fill;
        let circle = egui::Shape::circle_filled(response.rect.center(), 14.0, fill);
        ui.painter().set(behind, circle);
    }
    response.clicked()
}

fn draw_choice(ui: &mut Ui, timeline: &Timeline, only: &Only, is_on: bool) -> bool {
    let has_badge = !only.app.is_empty();
    let name = if has_badge { &only.app } else { &only.kind };
    let (left, right) = if has_badge {
        (32.0, 10.0)
    } else {
        (12.0, 12.0)
    };
    let colors = Colors::of(ui.ctx());
    let (fill, ink) = if is_on {
        (colors.text, colors.panel)
    } else {
        (colors.fill, colors.text)
    };
    let mut job = egui::text::LayoutJob::simple_singleline(
        name.to_owned(),
        egui::FontId::proportional(14.0),
        ink,
    );
    job.wrap = egui::text::TextWrapping::truncate_at_width(200.0);
    let galley = ui.painter().layout_job(job);
    let size = vec2(galley.size().x + left + right, 30.0);
    let (area, response) = ui.allocate_exact_size(size, Sense::click());
    response.widget_info(|| WidgetInfo::selected(Role::Button, true, is_on, name));
    let fill = if response.hovered() {
        fill.lerp_to_gamma(ink, 0.12)
    } else {
        fill
    };
    ui.painter().rect_filled(area, 15.0, fill);
    if has_badge {
        let corner = area.left_center() + vec2(8.0, -9.0);
        timeline.badge(ui, name, Rect::from_min_size(corner, vec2(18.0, 18.0)));
    }
    let place = area.left_center() + vec2(left, -galley.size().y / 2.0);
    ui.painter().galley(place, galley, ink);
    ring(ui, &response, 15.0);
    response.clicked()
}
