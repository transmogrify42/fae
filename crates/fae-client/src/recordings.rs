//! What the panel shows about recordings: that there is one, those that can be watched, and one of
//! them while someone watches it.

use crate::asking::{About, Place, Talk};
use crate::chat::{day, time, when};
use crate::device::{self, round_button};
use crate::exporting::{Answer, Exporting};
use crate::files::size;
use crate::finding::Search;
use crate::overlay::{Overlay, View};
use crate::player::{News, Player};
use crate::session::Remote;
use crate::settings::{choice, switch};
use crate::sound::Speakers;
use crate::timeline::Only;
use crate::ui::{Colors, Icon, bold, button, field, ring};
use crate::watching::{Watching, clock};
use crate::window::Loader;
use egui::{
    Align, Align2, Color32, Context, Key, Layout, Modifiers, Pos2, RichText, Role, Sense, Ui,
    WidgetInfo, vec2,
};
use fae_protocol::{
    Moment, Received, Recorded, Recording, RecordingsTold, RecordingsWanted, ToClient, ToServer,
};
use std::collections::HashMap;
use std::time::{SystemTime, UNIX_EPOCH};

/// In minutes.
const REMEMBERS: [u32; 9] = [
    0,
    60,
    4 * 60,
    8 * 60,
    DAY,
    7 * DAY,
    30 * DAY,
    365 * DAY,
    FOREVER,
];

/// It means that nothing expires.
const FOREVER: u32 = u32::MAX;

/// Someone wants to type the days. Nobody gets this much.
const OTHER: u32 = FOREVER - 1;

const DAY: u32 = 24 * 60;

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
    /// When each one started. An answer can still come while there is no list.
    starts: HashMap<String, u64>,
    /// Why there is no list.
    problem: String,
    /// The one that a click would delete for good now.
    sure: Option<String>,
    /// Someone wants to see what the desktop remembers, once it is clear which one that is.
    goes_back: bool,
    /// How many days to keep, while someone types that.
    days: Option<String>,
    /// In all of them.
    search: Search,
    /// About all of them.
    talk: Talk,
    /// Those that this person can ask.
    pub agents: Vec<String>,
    /// Whether they can have recordings as videos.
    pub may_export: bool,
    /// What someone may want as a video, if they still do after reading about it.
    exporting: Option<Exporting>,
    watching: Option<Watching>,
    /// Counts them, because news of an old one can still be on its way.
    number: u64,
}

impl Recordings {
    pub fn new(remote: Remote, sound: Speakers, loader: Loader) -> Self {
        Self {
            talk: Talk::new(remote.clone()),
            remote,
            sound,
            loader,
            now: Recording::default(),
            all: None,
            starts: HashMap::new(),
            problem: String::new(),
            sure: None,
            goes_back: false,
            days: None,
            search: Search::default(),
            agents: Vec::new(),
            may_export: false,
            exporting: None,
            watching: None,
            number: 0,
        }
    }

    /// What people should know before they say something in a call.
    pub fn warning(&self) -> Option<&'static str> {
        if self.is_on() {
            Some("This desktop is being recorded, and calls are too.")
        } else if self.now.remembers > 0 {
            Some("This desktop keeps what was heard lately, and calls are part of that.")
        } else {
            None
        }
    }

    pub fn set_now(&mut self, now: Recording<'static>) {
        self.now = now;
        if self.all.is_some() {
            self.ask_for_list();
        }
    }

    #[cfg(target_os = "macos")]
    pub fn may_record(&self) -> bool {
        self.now.may_record
    }

    pub fn is_on(&self) -> bool {
        !self.now.by.is_empty()
    }

    #[cfg(target_os = "macos")]
    pub fn switch(&self) {
        self.remote.send(ToServer::Record(!self.is_on()));
    }

    pub fn is_useful(&self) -> bool {
        self.now.may_record || self.now.may_watch
    }

    /// Shows what was on the screen before. Returns false if that isn't kept, or not for this person.
    pub fn go_back(&mut self) -> bool {
        let can = self.now.may_watch && self.now.remembers > 0;
        if can {
            self.goes_back = true;
            self.ask_for_list();
        }
        can
    }

    fn ask_for_list(&self) {
        if self.now.may_watch {
            (self.remote).send(ToServer::Recordings(RecordingsWanted::List));
        }
    }

    /// Returns whether to show the player now, or something to say.
    pub fn hear(&mut self, context: &Context, message: Received) -> Result<bool, String> {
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
                    return Ok(memory.is_some_and(|memory| self.watch(memory, None)));
                }
                let starts = all.iter().map(|one| (one.id.to_string(), one.started));
                self.starts = starts.collect();
                // The newest is what most people look for.
                all.reverse();
                self.all = Some(all);
            }
            RecordingsTold::Problem { recording, reason } => {
                let reason = reason.to_owned();
                self.goes_back = false;
                match &mut self.watching {
                    Some(watching) if watching.is_of(recording) => {
                        watching.complain(reason);
                    }
                    _ if self.all.is_some() => self.problem = reason,
                    _ => return Err(reason),
                }
            }
            RecordingsTold::Found { words, moments } if self.watching.is_none() => {
                self.search.hear(words, moments);
            }
            RecordingsTold::Answer {
                number,
                text,
                is_done,
                problem,
            } if self.talk.is_last(number) => {
                let time = |place: &Place| match self.starts.get(&place.recording) {
                    Some(started) => when(started + u64::from(place.at / 1000)),
                    None => "a deleted recording".into(),
                };
                self.talk.hear(number, text, is_done, problem, time);
            }
            told @ (RecordingsTold::Found { .. }
            | RecordingsTold::Apps { .. }
            | RecordingsTold::Answer { .. }) => {
                if let Some(watching) = &mut self.watching {
                    watching.hear(context, told);
                }
            }
            RecordingsTold::Opened { .. } | RecordingsTold::Piece { .. } => {
                if let Some(watching) = &self.watching {
                    watching.pass_on(message);
                }
            }
        }
        Ok(false)
    }

    /// `moment` is what was found in it, if that is where to start.
    fn watch(&mut self, recording: Recorded<'static>, moment: Option<Moment>) -> bool {
        self.number += 1;
        self.sound.take_over(true);
        let (loader, number) = (self.loader.clone(), self.number);
        let player = Player::start(
            recording.id.clone().into_owned(),
            self.remote.clone(),
            self.sound.clone(),
            move |news| loader.watched(number, news),
        );
        let remote = self.remote.clone();
        self.watching = Some(Watching::new(recording, moment.as_ref(), remote, player));
        true
    }

    /// Nobody watches any more.
    pub fn close(&mut self) {
        if self.watching.take().is_some() {
            self.exporting = None;
            self.sound.take_over(false);
        }
    }

    pub fn is_watching(&self) -> bool {
        self.watching.is_some()
    }

    /// Nobody wants to know any more.
    pub fn stop_asking(&mut self) {
        self.talk = Talk::new(self.remote.clone());
    }

    /// Nobody looks at the list any more.
    pub fn forget_list(&mut self) {
        self.search = Search::default();
        self.all = None;
        self.sure = None;
        self.exporting = None;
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
        watching.watched(context, news)
    }

    /// What was drawn over the desktop then.
    pub fn overlay(&mut self, area: crate::picture::Area, scale: f32) -> Option<(&Overlay, View)> {
        (self.watching.as_mut()).map(|watching| watching.overlay(area, scale))
    }

    /// How much of the window the picture leaves free on the left.
    pub fn taken(&self, width: f32) -> f32 {
        (self.watching.as_ref()).map_or(0.0, |watching| watching.taken(width))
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
            let is_forever = self.now.remembers == FOREVER;
            let last = hours(self.now.remembers);
            let label = match (self.now.may_watch, is_forever) {
                (true, true) => "Go back in time".into(),
                (true, false) => format!("Go back in time, up to the last {last}"),
                (false, true) => "This desktop keeps what was seen and heard".into(),
                (false, false) => {
                    format!("This desktop keeps what was seen and heard in the last {last}")
                }
            };
            let color = Colors::of(context).dim;
            if round_button(context, "past", place, Icon::Past, &label, color, None)
                && !self.go_back()
            {
                result = Err(format!("{label}."));
            }
        }
        result
    }

    /// The page in the settings. Returns whether to show the player.
    pub fn page(&mut self, ui: &mut Ui) -> bool {
        if self.now.may_record {
            let mut is_on = !self.now.by.is_empty();
            let about = "Records the screen and sound of the remote desktop";
            switch(ui, "Record this desktop", about, &mut is_on);
            if is_on == self.now.by.is_empty() {
                self.remote.send(ToServer::Record(is_on));
            }
            let most = self.now.most_remembered;
            let now = self.now.remembers;
            let before = if self.days.is_some() { OTHER } else { now };
            let mut minutes = before;
            let all = REMEMBERS.into_iter().filter(|minutes| *minutes <= most);
            let own = Some(now).filter(|now| !REMEMBERS.contains(now));
            let all = all.chain(own).chain([OTHER]);
            let name = |minutes| match minutes {
                0 => "Off".to_owned(),
                FOREVER => "Forever".to_owned(),
                OTHER => "Other".to_owned(),
                minutes => capital(&hours(minutes)),
            };
            let about = "Go back to any moment and find anything that was on your screen";
            choice(ui, "Time travel", about, &mut minutes, all, name);
            if minutes != before {
                self.days = (minutes == OTHER).then(String::new);
                if minutes != OTHER {
                    self.remote.send(ToServer::Remember(minutes));
                }
            }
            if let Some(days) = &mut self.days {
                let field = field(ui, days, "Days to keep", false);
                if field.lost_focus() {
                    // Without a number, it stays as it was.
                    let days = days.trim().parse().ok().filter(|days| *days > 0);
                    if let Some(days) = days {
                        let minutes = DAY.saturating_mul(days).min(most);
                        self.remote.send(ToServer::Remember(minutes));
                    }
                    self.days = None;
                } else if minutes != before {
                    field.request_focus();
                }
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
        ui.label(RichText::new("Saved recordings").font(bold(17.0)));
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
        let (mut watch, mut delete, mut export) = (None, None, None);
        if !all.is_empty() {
            let hint = if self.agents.is_empty() {
                "Search all recordings"
            } else {
                "Search, or ask a question"
            };
            let field = self.search.draw_field(ui, hint);
            let is_enter = field.lost_focus() && ui.input(|input| input.key_pressed(Key::Enter));
            let mut asked = self.agents.first().filter(|_| is_enter);
            if !self.search.words().is_empty() {
                ui.horizontal_wrapped(|ui| {
                    for agent in &self.agents {
                        if button(ui, &format!("Ask {agent}"), false, vec2(0.0, 32.0)).clicked() {
                            asked = Some(agent);
                        }
                    }
                });
            }
            if let Some(agent) = asked.filter(|_| !self.search.words().is_empty()) {
                let question = self.search.take();
                let now = SystemTime::now().duration_since(UNIX_EPOCH);
                let now = now.unwrap_or_default().as_secs();
                let about = About {
                    recording: "",
                    since: 0,
                    until: 0,
                    clock: &clock(now, 0, "%Y-%m-%dT%H:%M:%S%:z"),
                    name: "",
                };
                self.talk.ask(agent, question.trim(), &about, None);
                field.request_focus();
            }
            self.search.ask(ui, &self.remote, "", &Only::default());
        }
        let is_search = !self.search.words().is_empty();
        // The answers show until someone types again.
        if !is_search && !self.talk.is_empty() {
            let place = self.talk.draw(ui);
            ui.add_space(6.0);
            if button(ui, "Show all recordings", false, vec2(0.0, 32.0)).clicked() {
                self.talk = Talk::new(self.remote.clone());
            }
            let recording = place.and_then(|place| {
                let recording = find(all, &place.recording)?.clone();
                let at = place.at;
                Some((
                    recording,
                    Moment {
                        at,
                        ..Moment::default()
                    },
                ))
            });
            return recording
                .is_some_and(|(recording, moment)| self.watch(recording, Some(moment)));
        }
        if is_search {
            let of = |moment: &Moment| find(all, &moment.recording);
            let time = |moment: &Moment| {
                of(moment).map_or_else(String::new, |one| {
                    when(one.started + u64::from(moment.at / 1000))
                })
            };
            if let Some(moment) = self.search.draw_found(ui, time, None)
                && let Some(recording) = of(moment)
            {
                watch = Some((recording.clone(), Some(moment.clone())));
            }
        }
        let (may_record, may_export) = (self.now.may_record, self.may_export);
        for recording in all.iter().filter(|_| !is_search) {
            let is_sure = self.sure.as_deref() == Some(&recording.id);
            ui.push_id(&recording.id, |ui| {
                match recording_row(ui, recording, is_sure, may_record, may_export) {
                    Some(Click::Watch) => watch = Some((recording.clone(), None)),
                    Some(Click::Delete) => delete = Some(recording.id.clone().into_owned()),
                    Some(Click::Export) => {
                        export = Some(Exporting::whole(recording, 0, recording.milliseconds));
                    }
                    None => {}
                }
            });
        }
        self.exporting = export.or(self.exporting.take());
        self.draw_exporting(ui.ctx());
        if let Some(id) = delete {
            // Nothing brings it back.
            if self.sure.as_deref() == Some(&id) {
                (self.remote).send(ToServer::Recordings(RecordingsWanted::Delete(&id)));
            } else {
                self.sure = Some(id);
            }
        }
        watch.is_some_and(|(recording, moment)| self.watch(recording, moment))
    }

    /// The controls over the recording. Returns whether it stays open.
    pub fn draw(&mut self, context: &Context, is_muted: bool) -> bool {
        let Some(watching) = &mut self.watching else {
            return false;
        };
        // It only closes the question, if there is one.
        if self.exporting.is_some()
            && context.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Escape))
        {
            self.exporting = None;
        }
        let is_open = watching.draw(context, is_muted, &self.agents, self.may_export);
        self.exporting = watching.take_export().or(self.exporting.take());
        self.draw_exporting(context);
        is_open
    }

    fn draw_exporting(&mut self, context: &Context) {
        let answer = self.exporting.as_ref().and_then(|one| one.draw(context));
        let Some(answer) = answer else { return };
        if let (Answer::Yes, Some(one)) = (answer, self.exporting.take()) {
            self.loader.pick_video(one.film, &one.name);
        }
    }
}

fn find<'a>(all: &'a [Recorded<'static>], id: &str) -> Option<&'a Recorded<'static>> {
    all.iter().find(|one| one.id == id)
}

/// Such as "4 hours", after "the last".
fn hours(minutes: u32) -> String {
    match minutes {
        60 => "hour".into(),
        DAY => "day".into(),
        minutes if minutes == 7 * DAY => "week".into(),
        minutes if minutes == 30 * DAY => "month".into(),
        minutes if minutes == 365 * DAY => "year".into(),
        minutes if minutes % DAY == 0 => format!("{} days", minutes / DAY),
        minutes if minutes % 60 == 0 => format!("{} hours", minutes / 60),
        minutes => format!("{minutes} minutes"),
    }
}

/// The same for a choice of its own.
fn capital(hours: &str) -> String {
    let starts_with_number = hours.starts_with(|first: char| first.is_ascii_digit());
    if starts_with_number {
        hours.to_owned()
    } else {
        format!("1 {hours}")
    }
}

/// Such as "1 hour 5 minutes".
pub fn lasted(milliseconds: u32) -> String {
    let count = |number: u32, name: &str| match number {
        1 => format!("1 {name}"),
        number => format!("{number} {name}s"),
    };
    let seconds = milliseconds / 1000;
    match (seconds / 3600, seconds / 60 % 60) {
        (0, 0) => count(seconds.max(1), "second"),
        (0, minutes) => count(minutes, "minute"),
        (hours, 0) => count(hours, "hour"),
        (hours, minutes) => format!("{} {}", count(hours, "hour"), count(minutes, "minute")),
    }
}

enum Click {
    Watch,
    Export,
    Delete,
}

fn recording_row(
    ui: &mut Ui,
    recording: &Recorded,
    is_sure: bool,
    may_delete: bool,
    may_export: bool,
) -> Option<Click> {
    let colors = Colors::of(ui.ctx());
    let title = if recording.is_memory {
        format!("Time travel in {}", recording.title)
    } else {
        recording.title.clone().into_owned()
    };
    let how_long = if recording.is_on {
        ", still on".to_owned()
    } else {
        format!(" for {}", lasted(recording.milliseconds))
    };
    let day = day(recording.started).unwrap_or_else(|| "Today".into());
    let bytes = size(recording.bytes);
    let about = format!("{day} at {}{how_long}, {bytes}", time(recording.started));
    let (area, response) = ui.allocate_exact_size(vec2(ui.available_width(), 52.0), Sense::click());
    response.widget_info(|| WidgetInfo::labeled(Role::Button, true, format!("{title}, {about}")));
    // Over its buttons, too.
    let wide = area.expand2(vec2(10.0, 0.0));
    let is_pointed_at = ui.rect_contains_pointer(wide);
    if is_pointed_at {
        ui.painter().rect_filled(wide, 12.0, colors.fill);
    }
    ring(ui, &response, 12.0);
    let mut click = response.clicked().then_some(Click::Watch);
    let mut words = area;
    if (may_delete || may_export) && !recording.is_on {
        // The buttons only show when someone may want them, which nothing tells on a touch screen.
        let id = response.id.with("buttons");
        let has_focus = ui.data(|data| data.get_temp(id).unwrap_or(false));
        let is_touch = ui.input(|input| input.has_touch_screen());
        let shows = is_pointed_at || is_sure || is_touch || has_focus || response.has_focus();
        let mut takes_focus = false;
        let layout = Layout::right_to_left(Align::Center);
        let buttons =
            ui.scope_builder(egui::UiBuilder::new().max_rect(area).layout(layout), |ui| {
                if !shows {
                    ui.set_opacity(0.0);
                }
                // They would all sound the same.
                let when = format!("{day} at {}", time(recording.started));
                let mut offer = |ui: &mut Ui, text, is_main, does| {
                    let button = button(ui, text, is_main, vec2(0.0, 32.0));
                    let name = format!("{text} {when}");
                    button.widget_info(|| WidgetInfo::labeled(Role::Button, true, name.clone()));
                    takes_focus |= button.has_focus();
                    if button.clicked() {
                        click = Some(does);
                    }
                };
                if may_delete {
                    let text = if is_sure {
                        "Delete for good?"
                    } else {
                        "Delete"
                    };
                    offer(ui, text, is_sure, Click::Delete);
                }
                if may_export && !is_sure {
                    offer(ui, "Export", false, Click::Export);
                }
            });
        if shows {
            words.max.x = buttons.response.rect.left() - 8.0;
        }
        if takes_focus != has_focus {
            ui.data_mut(|data| data.insert_temp(id, takes_focus));
            ui.ctx().request_repaint();
        }
    }
    let left = area.left_center();
    let font = egui::FontId::proportional;
    let painter = ui.painter().with_clip_rect(words);
    let above = Align2::LEFT_BOTTOM;
    painter.text(left + vec2(0.0, 1.0), above, title, font(15.0), colors.text);
    let below = Align2::LEFT_TOP;
    painter.text(left + vec2(0.0, 2.0), below, about, font(13.0), colors.dim);
    click
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::watching::length;

    #[test]
    fn lengths_read_like_on_any_player() {
        assert_eq!(
            [0, 61_500, 3_725_000].map(length),
            ["0:00", "1:01", "1:02:05"]
        );
        assert_eq!(
            [200, 31_000, 61_500, 3_600_000, 3_900_000].map(lasted),
            [
                "1 second",
                "31 seconds",
                "1 minute",
                "1 hour",
                "1 hour 5 minutes"
            ]
        );
        assert_eq!(hours(60), "hour");
        assert_eq!(hours(240), "4 hours");
        assert_eq!(hours(90), "90 minutes");
        assert_eq!(hours(7 * DAY), "week");
        assert_eq!(hours(3 * DAY), "3 days");
        assert_eq!(capital("month"), "1 month");
        assert_eq!(capital("4 hours"), "4 hours");
    }
}
