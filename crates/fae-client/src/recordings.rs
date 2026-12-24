//! What the panel shows about recordings: that there is one, those that can be watched, and one of
//! them while someone watches it.

use crate::chat::when;
use crate::device::{self, round_button};
use crate::files::size;
use crate::overlay::{Overlay, View};
use crate::people::People;
use crate::player::{News, Play, Player, Watched};
use crate::session::Remote;
use crate::settings::{choice, switch};
use crate::sound::Speakers;
use crate::ui::{Colors, Icon, bold, button, card, cross, icon_button, ring, row};
use crate::window::Loader;
use egui::{
    Align, Align2, Area, Color32, ComboBox, Context, Id, Key, Layout, Modifiers, Order, Pos2, Rect,
    Response, RichText, Role, Sense, Ui, Vec2, WidgetInfo, pos2, vec2,
};
use fae_protocol::{
    Person, Received, Recorded, Recording, RecordingsTold, RecordingsWanted, Shown, ToClient,
    ToServer,
};
use std::time::{Duration, Instant};

/// How far before now time travel starts, and how far the arrow keys go, in milliseconds.
const BACK: i64 = 10_000;
const STEP: i64 = 5000;

/// How long the controls stay while nobody moves the mouse.
const REST: Duration = Duration::from_secs(3);

/// In minutes.
const REMEMBERS: [u32; 5] = [0, 60, 4 * 60, 8 * 60, 24 * 60];

const SPEEDS: [f32; 5] = [0.5, 1.0, 2.0, 4.0, 8.0];

const EDGE: f32 = 12.0;
const WIDTH: f32 = 896.0;

/// The red of the mark, in the light and in the dark.
const RED: [Color32; 2] = [
    Color32::from_rgb(0xd1, 0x20, 0x2f),
    Color32::from_rgb(0xff, 0x5a, 0x64),
];

pub struct Recordings {
    remote: Remote,
    sound: Speakers,
    loader: Loader,
    now: Recording<'static>,
    all: Option<Vec<Recorded<'static>>>,
    /// Why there is no list.
    problem: String,
    /// The one that a click would delete for good now.
    sure: Option<String>,
    /// Someone wants to see what the desktop remembers, once it is clear which one that is.
    goes_back: bool,
    watching: Option<Watching>,
    /// Counts them, because news of an old one can still be on its way.
    number: u64,
}

struct Watching {
    recording: Recorded<'static>,
    player: Player,
    play: Play,
    now: Option<Watched>,
    overlay: Overlay,
    people: People,
    problem: String,
    /// Of the desktop then.
    size: (u32, u32),
    /// When to hide the controls. None if they are hidden.
    rests_at: Option<Instant>,
}

impl Recordings {
    pub fn new(remote: Remote, sound: Speakers, loader: Loader) -> Self {
        Self {
            remote,
            sound,
            loader,
            now: Recording::default(),
            all: None,
            problem: String::new(),
            sure: None,
            goes_back: false,
            watching: None,
            number: 0,
        }
    }

    pub fn set_now(&mut self, now: Recording<'static>) {
        self.now = now;
        if self.all.is_some() {
            self.ask_for_list();
        }
    }

    pub fn is_useful(&self) -> bool {
        self.now.may_record || self.now.may_watch
    }

    fn ask_for_list(&self) {
        if self.now.may_watch {
            (self.remote).send(ToServer::Recordings(RecordingsWanted::List));
        }
    }

    /// Returns whether to show the player now, or something to say.
    pub fn hear(&mut self, message: Received) -> Result<bool, String> {
        let Ok(Some(ToClient::Recordings(told))) = message.to_client() else {
            return Ok(false);
        };
        match told {
            RecordingsTold::List(all) => {
                self.problem.clear();
                self.sure = None;
                let mut all: Vec<_> = all.into_iter().map(Recorded::into_owned).collect();
                if std::mem::take(&mut self.goes_back) {
                    let memory = all.into_iter().find(|one| one.is_on && one.is_memory);
                    return Ok(memory.is_some_and(|memory| self.watch(memory)));
                }
                // The newest is what most people look for.
                all.reverse();
                self.all = Some(all);
            }
            RecordingsTold::Problem { recording, reason } => {
                let reason = reason.to_owned();
                self.goes_back = false;
                match &mut self.watching {
                    Some(watching) if watching.recording.id == recording => {
                        watching.problem = reason;
                    }
                    _ if self.all.is_some() => self.problem = reason,
                    _ => return Err(reason),
                }
            }
            RecordingsTold::Found { .. }
            | RecordingsTold::Apps { .. }
            | RecordingsTold::Answer { .. } => {}
            RecordingsTold::Opened { .. } | RecordingsTold::Piece { .. } => {
                if let Some(watching) = &self.watching {
                    watching.player.hear(message);
                }
            }
        }
        Ok(false)
    }

    fn watch(&mut self, recording: Recorded<'static>) -> bool {
        self.number += 1;
        self.sound.take_over(true);
        let (loader, number) = (self.loader.clone(), self.number);
        let player = Player::start(
            recording.id.clone().into_owned(),
            self.remote.clone(),
            self.sound.clone(),
            move |news| loader.watched(number, news),
        );
        // Whoever goes back looks around first.
        player.seek(if recording.is_memory { -BACK } else { 0 });
        let play = Play {
            is_on: !recording.is_memory,
            speed: 1.0,
            is_heard: true,
        };
        player.play(play);
        self.watching = Some(Watching {
            recording,
            player,
            play,
            now: None,
            overlay: Overlay::default(),
            people: People::default(),
            problem: String::new(),
            size: (0, 0),
            rests_at: Some(Instant::now() + REST),
        });
        true
    }

    /// Nobody watches any more.
    pub fn close(&mut self) {
        if self.watching.take().is_some() {
            self.sound.take_over(false);
        }
    }

    pub fn is_watching(&self) -> bool {
        self.watching.is_some()
    }

    /// Nobody looks at the list any more.
    pub fn forget_list(&mut self) {
        self.all = None;
        self.sure = None;
        self.problem.clear();
    }

    /// Returns the picture, if that is what has come.
    pub fn watched(
        &mut self,
        context: &Context,
        number: u64,
        news: News,
    ) -> Option<crate::session::Frame> {
        let watching = self.watching.as_mut().filter(|_| self.number == number)?;
        match news {
            News::Now(now) => {
                watching.play.is_on = now.is_playing;
                watching.now = Some(now);
            }
            News::Over => watching.overlay = Overlay::default(),
            News::Shown(shown) => watching.show(shown),
            News::People(people) => watching.set_people(context, people),
            News::Frame(frame) => {
                watching.size = (frame.width, frame.height);
                return Some(frame);
            }
        }
        None
    }

    /// What was drawn over the desktop then.
    pub fn overlay(&self, area: crate::picture::Area, scale: f32) -> Option<(&Overlay, View)> {
        let watching = self.watching.as_ref()?;
        let view = View {
            area,
            size: watching.size,
            scale,
            is_board: false,
        };
        Some((&watching.overlay, view))
    }

    /// How many buttons there are.
    pub fn buttons(&self) -> usize {
        usize::from(!self.now.by.is_empty()) + usize::from(self.now.remembers > 0)
    }

    /// What everyone sees next to the panel. Returns whether to show the settings, or
    /// something to say.
    pub fn draw_buttons(&mut self, context: &Context, mut place: Pos2) -> Result<bool, String> {
        let mut result = Ok(false);
        if !self.now.by.is_empty() {
            let label = format!(
                "{} is recording this desktop and what people say in it",
                self.now.by
            );
            let red = RED[usize::from(context.theme() == egui::Theme::Dark)];
            if round_button(context, "recorded", place, Icon::Record, &label, red, None) {
                result = if self.now.may_record {
                    Ok(true)
                } else {
                    Err(format!("{label}."))
                };
            }
            place.x += device::SIZE + device::GAP;
        }
        if self.now.remembers > 0 {
            let last = hours(self.now.remembers);
            let label = if self.now.may_watch {
                format!("Go back in time, up to the last {last}")
            } else {
                format!("This desktop keeps what was seen and heard in the last {last}")
            };
            let color = Colors::of(context).dim;
            if round_button(context, "past", place, Icon::Past, &label, color, None) {
                if self.now.may_watch {
                    self.goes_back = true;
                    self.ask_for_list();
                } else {
                    result = Err(format!("{label}."));
                }
            }
        }
        result
    }

    /// The page in the settings. Returns whether to show the player.
    pub fn page(&mut self, ui: &mut Ui) -> bool {
        if self.now.may_record {
            let mut is_on = !self.now.by.is_empty();
            let about = "With voices. Everyone here sees that it’s on";
            switch(ui, "Record this desktop", about, &mut is_on);
            if is_on == self.now.by.is_empty() {
                self.remote.send(ToServer::Record(is_on));
            }
            let most = self.now.most_remembered;
            let mut minutes = self.now.remembers;
            let all = REMEMBERS.into_iter().filter(|minutes| *minutes <= most);
            let name = |minutes| match minutes {
                0 => "Off".to_owned(),
                minutes => capital(&hours(minutes)),
            };
            choice(ui, "Time travel", &mut minutes, all, name);
            if minutes != self.now.remembers {
                self.remote.send(ToServer::Remember(minutes));
            }
        }
        if !self.now.may_watch {
            return false;
        }
        ui.add_space(10.0);
        let colors = Colors::of(ui.ctx());
        let Some(all) = &self.all else {
            self.all = Some(Vec::new());
            self.ask_for_list();
            return false;
        };
        ui.label(RichText::new("Recordings").font(bold(15.0)));
        let about = if !self.problem.is_empty() {
            &self.problem
        } else if all.is_empty() {
            "There are none yet."
        } else {
            ""
        };
        if !about.is_empty() {
            ui.label(RichText::new(about).color(colors.dim));
        }
        let (mut watch, mut delete) = (None, None);
        let may_record = self.now.may_record;
        for recording in all {
            let is_sure = self.sure.as_deref() == Some(&recording.id);
            ui.push_id(&recording.id, |ui| {
                match recording_row(ui, recording, is_sure, may_record) {
                    Some(Click::Watch) => watch = Some(recording.clone()),
                    Some(Click::Delete) => delete = Some(recording.id.clone().into_owned()),
                    None => {}
                }
            });
        }
        if let Some(id) = delete {
            // Nothing brings it back.
            if self.sure.as_deref() == Some(&id) {
                (self.remote).send(ToServer::Recordings(RecordingsWanted::Delete(&id)));
            } else {
                self.sure = Some(id);
            }
        }
        watch.is_some_and(|recording| self.watch(recording))
    }

    /// The controls over the recording. Returns whether it stays open.
    pub fn draw(&mut self, context: &Context, is_muted: bool) -> bool {
        let Some(watching) = &mut self.watching else {
            return false;
        };
        let stays = watching.draw(context, is_muted);
        if let Some(rests_at) = watching.rests_at {
            context.request_repaint_after(rests_at.saturating_duration_since(Instant::now()));
        }
        stays
    }
}

/// Such as "4 hours", after "the last".
fn hours(minutes: u32) -> String {
    match minutes {
        60 => "hour".into(),
        minutes if minutes % 60 == 0 => format!("{} hours", minutes / 60),
        minutes => format!("{minutes} minutes"),
    }
}

/// The same for a choice of its own.
fn capital(hours: &str) -> String {
    if hours == "hour" { "1 hour" } else { hours }.to_owned()
}

/// Such as 1:02:09.
fn length(milliseconds: u32) -> String {
    let seconds = milliseconds / 1000;
    let (hours, minutes, seconds) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    if hours > 0 {
        format!("{hours}:{minutes:02}:{seconds:02}")
    } else {
        format!("{minutes}:{seconds:02}")
    }
}

/// The time of day.
fn clock(started: u64, milliseconds: u32) -> String {
    let milliseconds = started as i64 * 1000 + i64::from(milliseconds);
    let time = jiff::Timestamp::from_millisecond(milliseconds).unwrap_or_default();
    let time = time.to_zoned(jiff::tz::TimeZone::system());
    time.strftime("%H:%M:%S").to_string()
}

enum Click {
    Watch,
    Delete,
}

fn recording_row(
    ui: &mut Ui,
    recording: &Recorded,
    is_sure: bool,
    may_delete: bool,
) -> Option<Click> {
    let colors = Colors::of(ui.ctx());
    let title = if recording.is_memory {
        format!("Time travel in {}", recording.title)
    } else {
        recording.title.clone().into_owned()
    };
    let how_long = if recording.is_on {
        "still on".to_owned()
    } else {
        length(recording.milliseconds)
    };
    let started = when(recording.started);
    let about = format!("{started}, {how_long}, {}", size(recording.bytes));
    let (area, response) = ui.allocate_exact_size(vec2(ui.available_width(), 52.0), Sense::click());
    response.widget_info(|| WidgetInfo::labeled(Role::Button, true, format!("{title}, {about}")));
    if response.hovered() {
        let wide = area.expand2(vec2(10.0, 0.0));
        ui.painter().rect_filled(wide, 12.0, colors.fill);
    }
    let left = area.left_center();
    let font = egui::FontId::proportional;
    let painter = ui.painter().with_clip_rect(area);
    let above = Align2::LEFT_BOTTOM;
    painter.text(left + vec2(0.0, 1.0), above, title, font(15.0), colors.text);
    let below = Align2::LEFT_TOP;
    painter.text(left + vec2(0.0, 2.0), below, about, font(13.0), colors.dim);
    ring(ui, &response, 12.0);
    let mut click = response.clicked().then_some(Click::Watch);
    if may_delete && !recording.is_on {
        let layout = Layout::right_to_left(Align::Center);
        ui.scope_builder(egui::UiBuilder::new().max_rect(area).layout(layout), |ui| {
            let text = if is_sure {
                "Delete for good?"
            } else {
                "Delete"
            };
            if button(ui, text, is_sure, vec2(0.0, 32.0)).clicked() {
                click = Some(Click::Delete);
            }
        });
    }
    click
}

impl Watching {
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
        self.overlay.keep(&people);
        self.people.set(context, people);
    }

    /// Someone who goes back in time knows the time of day.
    fn time(&self, at: u32) -> String {
        if self.recording.is_memory {
            clock(self.recording.started, at)
        } else {
            length(at)
        }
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

    fn draw(&mut self, context: &Context, is_muted: bool) -> bool {
        let mut play = Play {
            is_heard: !is_muted,
            ..self.play
        };
        let is_busy = context.memory(|memory| memory.focused().is_some());
        let (by, turns, closes, stirs) = context.input_mut(|input| {
            let stirs = input.pointer.delta() != Vec2::ZERO || !input.events.is_empty();
            let mut key = |key| input.consume_key(Modifiers::NONE, key);
            let by = i64::from(key(Key::ArrowRight)) - i64::from(key(Key::ArrowLeft));
            (by, !is_busy && key(Key::Space), key(Key::Escape), stirs)
        });
        if by != 0
            && let Some(now) = self.now
        {
            self.go_to(i64::from(now.at) + by * STEP);
        }
        let background = egui::LayerId::background();
        let screen = context.content_rect();
        if !self.problem.is_empty() {
            let painter = context.layer_painter(background);
            let font = egui::FontId::proportional(16.0);
            let middle = Align2::CENTER_CENTER;
            painter.text(screen.center(), middle, &self.problem, font, Color32::WHITE);
        }
        if stirs {
            self.rests_at = Some(Instant::now() + REST);
        }
        self.rests_at.take_if(|time| *time <= Instant::now());
        if self.rests_at.is_none() {
            self.change(play);
            return !closes;
        }
        let colors = Colors::of(context);
        let head = Area::new(Id::unique("recording's name"))
            .order(Order::Foreground)
            .anchor(Align2::CENTER_TOP, vec2(0.0, EDGE));
        let is_closed = head.show(context, |ui| {
            card(colors, 22).inner_margin(8).show(ui, |ui| {
                ui.horizontal(|ui| {
                    let recording = &self.recording;
                    let name = if recording.is_memory {
                        recording.title.clone().into_owned()
                    } else {
                        format!("{}, {}", recording.title, when(recording.started))
                    };
                    ui.add_space(8.0);
                    ui.label(RichText::new(name).font(bold(15.0)));
                    cross(ui, "Close", true).clicked()
                })
                .inner
            })
        });
        let foot = Area::new(Id::unique("recording's time"))
            .order(Order::Foreground)
            .anchor(Align2::CENTER_BOTTOM, vec2(0.0, -EDGE));
        let foot = foot.show(context, |ui| {
            card(colors, 26).inner_margin(8).show(ui, |ui| {
                ui.set_width((screen.width() - 2.0 * EDGE - 16.0).min(WIDTH));
                row(ui, 36.0, |ui| self.controls(ui, &mut play));
            })
        });
        if foot.response.contains_pointer() || is_busy {
            // Someone still needs them.
            self.rests_at = Some(Instant::now() + REST);
        }
        if turns {
            play.is_on = !play.is_on;
        }
        self.change(play);
        !(closes || is_closed.inner.inner)
    }

    fn controls(&mut self, ui: &mut Ui, play: &mut Play) {
        ui.spacing_mut().item_spacing.x = 14.0;
        let (icon, label) = if play.is_on {
            (Icon::Pause, "Pause")
        } else {
            (Icon::Play, "Play")
        };
        if icon_button(ui, icon, label, 36.0).clicked() {
            play.is_on = !play.is_on;
        }
        let Some(now) = self.now else {
            return;
        };
        ui.label(self.time(now.at));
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
                self.time(now.end)
            };
            ui.label(RichText::new(end).color(Colors::of(ui.ctx()).dim));
            let size = vec2(ui.available_width(), 36.0);
            let (area, response) = ui.allocate_exact_size(size, Sense::click_and_drag());
            self.bar(ui, area, &response, now);
        });
    }

    fn bar(&mut self, ui: &Ui, area: Rect, response: &Response, now: Watched) {
        let colors = Colors::of(ui.ctx());
        let whole = now.end.saturating_sub(now.start).max(1) as f32;
        let place =
            |at: u32| area.left() + at.saturating_sub(now.start) as f32 / whole * area.width();
        let time = |x: f32| {
            let share = ((x - area.left()) / area.width()).clamp(0.0, 1.0);
            now.start + (share * whole) as u32
        };
        let at = place(now.at.min(now.end));
        let line = |from: f32, to: f32, color| {
            let line =
                Rect::from_x_y_ranges(from..=to, area.center().y - 2.0..=area.center().y + 2.0);
            ui.painter().rect_filled(line, 2.0, color);
        };
        line(area.left(), area.right(), colors.fill_more);
        line(area.left(), at, colors.text);
        (ui.painter()).circle_filled(pos2(at, area.center().y), 7.0, colors.text);
        ring(ui, response, 12.0);
        response.widget_info(|| {
            let mut info = WidgetInfo::labeled(Role::Slider, true, "Time");
            info.current_text_value = Some(self.time(now.at));
            info
        });
        if let Some(pointer) = response.hover_pos() {
            // The time where the mouse is.
            let painter = ui
                .ctx()
                .layer_painter(egui::LayerId::new(Order::Tooltip, response.id));
            let font = egui::FontId::proportional(14.0);
            let text = painter.layout_no_wrap(self.time(time(pointer.x)), font, colors.text);
            let middle = pos2(pointer.x, area.top() - 26.0);
            let around = Rect::from_center_size(middle, text.size() + vec2(20.0, 8.0));
            painter.rect_filled(around, 12.0, colors.panel);
            painter.galley(middle - text.size() / 2.0, text, colors.text);
        }
        let is_chosen = response.clicked() || response.dragged();
        if is_chosen
            && let Some(pointer) = response.interact_pointer_pos()
            && time(pointer.x) != now.at
        {
            self.go_to(time(pointer.x).into());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lengths_read_like_on_any_player() {
        assert_eq!(
            [0, 61_500, 3_725_000].map(length),
            ["0:00", "1:01", "1:02:05"]
        );
        assert_eq!(hours(60), "hour");
        assert_eq!(hours(240), "4 hours");
        assert_eq!(hours(90), "90 minutes");
    }
}
