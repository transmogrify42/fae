//! What floats over the desktop. It takes the shape of what there is to do: the faces of who is
//! there, an answer to someone, the list of people, the chat, what to draw with, or the settings.

use crate::another_device::AnotherDevice;
use crate::call::Call;
use crate::camera::{self, Filming};
use crate::cards::Cards;
use crate::chat::{Chat, Leaves, News, Room};
use crate::connecting::Connecting;
use crate::courier;
use crate::device::{self, Device, GAP, Kind};
use crate::files::{Done, Files};
use crate::history;
#[cfg(target_os = "macos")]
use crate::menu::{Choice, State};
use crate::pen::{Pen, Surface};
use crate::people::{self, Offer, People, Wish};
use crate::player;
use crate::recordings::Recordings;
use crate::security_keys::SecurityKeys;
use crate::session::{Frame as Picture, Remote, ServerProblem};
use crate::settings::{ChatPlace, Choices, Page, Parts, Place, Settings};
use crate::sound::{self, For};
use crate::start::Helpers;
use crate::strip::Strip;
use crate::ui::{Colors, Icon, Layer, Screen, bold, button, card, ring};
use crate::window::{Happened, Loaded, Loader};
use egui::text::{LayoutJob, TextWrapping};
use egui::{
    Align2, Area, ColorImage, FontId, Frame, Id, Margin, Order, Pos2, Rect, Response, Role, Sense,
    Stroke, Ui, Vec2, WidgetInfo, pos2, vec2,
};
use egui_winit::accesskit_winit;
use fae_load::Load;
use fae_protocol::{Caller, Code, Fit, MayCall, Person, Quality, Received, Recording, Said, Shown};
use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};
use winit::dpi::{LogicalPosition, PhysicalPosition};
use winit::event::{ElementState, WindowEvent};
use winit::event_loop::{ActiveEventLoop, EventLoopProxy, OwnedDisplayHandle};
use winit::window::{CursorIcon, Window};

/// How long it shows itself after connecting and when someone joins, so that people know where it
/// is.
const HELLO: Duration = Duration::from_secs(4);

/// How long the mouse has to rest at the top edge before it comes out, so that it isn't in the way
/// of someone who only passes.
const REST: Duration = Duration::from_millis(400);

/// How far down that can be. In full screen the mouse stops at the edge by itself. In a window it goes
/// on into the title bar, and what is right at the edge is hard to hit.
const TOP: f32 = 1.0;
const TOP_OF_WINDOW: f32 = 8.0;

/// How far from it that can be, and how far down the mouse is gone again.
const REACH: f32 = 100.0;
const GONE: f32 = 90.0;

/// A finger can't rest there without touching something. It pulls the panel out of the top edge:
/// from at most this far below it, to at least that far.
const PULL: (f32, f32) = (16.0, 40.0);

/// How long it says something.
const NOTICE: Duration = Duration::from_secs(6);

/// How high the strip is that it can be in, and how far it stays from the edges.
const STRIP: f32 = 48.0;
const EDGE: f32 = 8.0;

const LINE: Vec2 = vec2(36.0, 12.0);
const WIDTH: f32 = 352.0;

/// How high the chat is below the desktop.
const CHAT: f32 = 288.0;

/// In a narrower window than this, the chat is over the desktop.
const NARROW: f32 = 768.0;

/// What someone has opened.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Open {
    List,
    Settings,
    Files,
    /// What someone has copied.
    Clipboard,
    /// A recording, instead of the desktop.
    Player,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Shape {
    /// The buttons for someone who is alone.
    Alone,
    Pen,
    Line,
    Faces,
    Question,
    /// Whether an app may hear or see this person.
    Device,
    News,
    /// How to join a call.
    Call,
    List,
}

pub struct Panel {
    screen: Screen,
    remote: Remote,
    loader: Loader,
    settings: Settings,
    pub files: Files,
    /// The history of the clipboard.
    pub strip: Strip,
    pub people: People,
    pub chat: Chat,
    pub pen: Pen,
    microphone: Device,
    camera: Device,
    /// The size that the app wants from the camera.
    filmed_size: Rc<Cell<(u16, u16)>>,
    /// The number of the last picture from the camera that the desktop has.
    filming: Arc<Filming>,
    pub call: Call,
    cards: Cards,
    keys: SecurityKeys,
    connecting: Connecting,
    pub another_device: AnotherDevice,
    pub recordings: Recordings,
    pub choices: Choices,
    /// The desktop shows only one app, which stays on one monitor.
    pub is_one_app: bool,
    open: Option<Open>,
    has_chat: bool,
    /// Something has changed since it was drawn.
    is_stale: bool,
    /// It shows until then, even if nobody looks for it.
    until: Option<Instant>,
    is_near: bool,
    resting: Option<Instant>,
    /// Whether a finger has started at the top edge there.
    is_pulled: bool,
    pointer: Pos2,
    /// Whether the last click was here. Then the keyboard is too.
    was_clicked: bool,
    /// Someone who is alone has called it up with a key, and has the keyboard there.
    is_called: bool,
    /// The first thing in it gets the keyboard next.
    focuses: bool,
    /// What to say, and until when.
    notice: Option<(String, Instant)>,
    /// From the administrator. It stays until the person has read it.
    announcement: Option<String>,
    problem: Option<ServerProblem>,
    is_command_copied: bool,
    /// Where it was, for the next frame and the mouse.
    area: Rect,
}

impl Panel {
    /// `window` must not be visible yet.
    pub fn new(
        events: &ActiveEventLoop,
        display: &OwnedDisplayHandle,
        window: &Arc<Window>,
        proxy: EventLoopProxy<Happened>,
        remote: Remote,
        helpers: Helpers,
        choices: Choices,
    ) -> Self {
        let loader = Loader::new(proxy.clone(), Arc::clone(window));
        let failed = |kind| {
            let loader = loader.clone();
            move || loader.device_failed(kind)
        };
        let microphone = Device::new(Kind::Microphone, {
            let (remote, failed) = (remote.clone(), failed(Kind::Microphone));
            let speakers = helpers.sound.clone();
            move || sound::record(For::Apps, remote.clone(), &speakers, failed.clone())
        });
        let filmed_size = Rc::new(Cell::default());
        let filming = Arc::new(Filming::default());
        let camera = Device::new(Kind::Camera, {
            let (remote, failed) = (remote.clone(), failed(Kind::Camera));
            let (size, filming) = (Rc::clone(&filmed_size), Arc::clone(&filming));
            move || {
                camera::film(
                    For::Apps,
                    remote.clone(),
                    size.get(),
                    Arc::clone(&filming),
                    |_| {},
                    failed.clone(),
                )
            }
        });
        Self {
            screen: Screen::new(events, display, window, proxy),
            pen: Pen::new(remote.clone()),
            files: Files::new(remote.clone(), helpers.files),
            strip: Strip::default(),
            microphone,
            camera,
            filmed_size,
            filming,
            call: Call::new(remote.clone(), helpers.sound.clone(), loader.clone()),
            cards: Cards::new(remote.clone(), {
                let loader = loader.clone();
                move || loader.cards_are_gone()
            }),
            keys: SecurityKeys::new(remote.clone()),
            connecting: Connecting::new(remote.clone(), helpers.devices, {
                let loader = loader.clone();
                move |number| loader.is_unplugged(number)
            }),
            another_device: AnotherDevice::new(remote.clone()),
            recordings: Recordings::new(remote.clone(), helpers.sound, loader.clone()),
            remote,
            loader,
            settings: Settings::default(),
            people: People::default(),
            chat: Chat::default(),
            choices,
            open: None,
            has_chat: false,
            is_one_app: false,
            is_stale: true,
            until: Some(Instant::now() + HELLO),
            is_near: false,
            resting: None,
            is_pulled: false,
            pointer: Pos2::ZERO,
            was_clicked: false,
            is_called: false,
            focuses: false,
            notice: None,
            announcement: None,
            problem: None,
            is_command_copied: false,
            area: Rect::NOTHING,
        }
    }

    // What the desktop tells.

    pub fn set_people(&mut self, people: Vec<Person<'static>>) {
        let count = self.people.others().count();
        self.pen.set_people(&people);
        let agents = people.iter().filter(|person| person.is_agent);
        self.recordings.agents = agents.map(|agent| agent.name.to_string()).collect();
        let news = self.people.set(&self.screen.context, people);
        if self.people.others().count() > count {
            self.until = Some(Instant::now() + HELLO);
        }
        if let Some(news) = news {
            self.tell(news.into());
        }
        self.chat.has_others = self.has_others();
        self.call.set_has_others(self.has_others());
        self.chat.set_people(&self.people);
        self.is_stale = true;
    }

    /// Returns whether the desktop needs another size now.
    pub fn set_fit(&mut self, fit: Fit) -> bool {
        self.is_stale = true;
        self.people.set_fit(fit)
    }

    pub fn set_desktop(&mut self, size: (u32, u32)) {
        self.is_stale |= self.people.desktop != size;
        self.people.desktop = size;
        self.pen.set_desktop(size);
    }

    pub fn set_size_stays(&mut self, stays: bool) {
        self.is_stale |= self.people.size_stays != stays;
        self.people.size_stays = stays;
    }

    pub fn set_may_chat(&mut self, may: bool) {
        self.chat.is_allowed = may;
        self.is_stale = true;
    }

    /// Returns whether someone has written something new.
    pub fn add_said(&mut self, said: Vec<Said<'static>>) -> bool {
        self.is_stale = true;
        self.chat.add(said, &self.people)
    }

    pub fn set_writing(&mut self, writing: Vec<u64>) {
        self.chat.set_writing(writing);
        self.is_stale = true;
    }

    pub fn show_code(&mut self, code: Code<'static>) {
        self.another_device.hear(code);
        self.is_stale = true;
    }

    pub fn set_may_listen(&mut self, may: bool) {
        self.settings.may_listen = may;
    }

    /// An app in the desktop records. Without a name, none does any more.
    pub fn set_recorder(&mut self, app: String) {
        self.microphone.set_app(app);
        self.is_stale = true;
    }

    /// The same for one that films, and the size that it wants.
    pub fn set_filmer(&mut self, app: String, size: (u16, u16)) {
        // That also comes again after the connection was lost.
        self.filming.start_over();
        if self.filmed_size.replace(size) != size && !app.is_empty() {
            self.camera.restart();
        }
        self.camera.set_app(app);
        self.is_stale = true;
    }

    /// The desktop has this picture from the camera.
    pub fn has_filmed(&self, number: u64) {
        self.filming.has_arrived(number);
    }

    pub fn set_wants_cards(&mut self, are_wanted: bool) {
        self.cards.set_wanted(are_wanted);
        self.is_stale = true;
    }

    /// An app does something with a smart card.
    pub fn call_card(&mut self, message: Received) {
        self.cards.call(message);
        self.is_stale = true;
    }

    /// No reader has one any more.
    pub fn cards_are_gone(&mut self) {
        self.cards.are_gone();
        self.is_stale = true;
    }

    pub fn set_wants_keys(&mut self, are_wanted: bool) {
        self.keys.set_wanted(are_wanted);
        self.is_stale = true;
    }

    /// An app does something with a security key.
    pub fn call_key(&mut self, message: Received) {
        self.keys.call(message);
        self.is_stale = true;
    }

    pub fn set_may_connect(&mut self, may: bool) {
        self.connecting.set_may_connect(may);
        self.is_stale = true;
    }

    pub fn is_unplugged(&mut self, device: u8) {
        self.connecting.is_gone(device);
        self.is_stale = true;
    }

    pub fn device_failed(&mut self, kind: Kind) {
        for device in self.devices_mut() {
            if device.kind == kind {
                device.has_failed();
            }
        }
        self.tell_of_problem(kind);
    }

    fn tell_of_problem(&mut self, kind: Kind) {
        let name = kind.name();
        self.tell(format!(
            "The {name} couldn’t be used. Check that it’s connected and not in use elsewhere"
        ));
    }

    pub fn call_failed(&mut self, kind: Kind) {
        self.call.has_failed(kind);
        self.tell_of_problem(kind);
    }

    pub fn set_may_call(&mut self, may: MayCall) {
        self.call.set_may(may);
        self.is_stale = true;
    }

    /// Returns whether someone has just started a call.
    pub fn set_callers(&mut self, callers: Vec<Caller>) -> bool {
        let asked = self.call.asks();
        self.call.set_callers(callers);
        self.is_stale = true;
        !asked && self.call.asks()
    }

    /// A picture from someone's camera. None for this person's own.
    pub fn see(&mut self, person: Option<u64>, picture: ColorImage) {
        self.call.see(&self.screen.context, person, picture);
        self.is_stale = true;
    }

    fn devices_mut(&mut self) -> [&mut Device; 4] {
        [
            &mut self.microphone,
            &mut self.camera,
            &mut self.cards.device,
            &mut self.keys.device,
        ]
    }

    fn devices(&self) -> [&Device; 4] {
        [
            &self.microphone,
            &self.camera,
            &self.cards.device,
            &self.keys.device,
        ]
    }

    /// How many buttons there are next to the panel.
    fn buttons(&self) -> usize {
        let devices = self.devices();
        devices.iter().filter(|device| device.has_button()).count() + self.recordings.buttons()
    }

    pub fn set_recording(&mut self, now: Recording<'static>) {
        self.recordings.set_now(now);
        let warning = self.recordings.warning();
        if self.call.is_in()
            && self.call.warning != warning
            && let Some(warning) = warning
        {
            self.tell(warning.into());
        }
        self.call.warning = warning;
        self.is_stale = true;
    }

    pub fn hear_recordings(&mut self, window: &Window, message: Received) {
        match self.recordings.hear(&self.screen.context, message) {
            Ok(true) => self.show(window, Some(Open::Player)),
            Ok(false) => {}
            Err(reason) => self.tell(reason),
        }
        self.is_stale = true;
    }

    /// Returns the picture, if that is what has come.
    pub fn watched(&mut self, number: u64, news: player::News) -> Option<Picture> {
        self.is_stale = true;
        let context = &self.screen.context;
        self.recordings.watched(context, number, news)
    }

    /// The desktop is gone, and what someone watched there too.
    pub fn stop_watching(&mut self, window: &Window) {
        if self.open == Some(Open::Player) {
            self.show(window, None);
        }
    }

    pub fn set_may_use_board(&mut self, may: bool) {
        self.pen.set_may_use_board(may);
        self.is_stale = true;
    }

    /// Something that it shows is different.
    pub fn change(&mut self) {
        self.is_stale = true;
    }

    /// What others show over the desktop.
    pub fn show_drawings(&mut self, shown: Shown) {
        self.pen.show(shown);
        self.is_stale = true;
    }

    pub fn show_on_board(&mut self, shown: Shown) {
        if let Some(person) = self.pen.show_on_board(shown)
            && let Some(name) = self.people.name_of(person)
        {
            self.chat.news = Some(News::board(person, name));
        }
        self.is_stale = true;
    }

    pub fn has_loaded(&mut self, loaded: Loaded) {
        self.chat.has_loaded(&self.screen.context, loaded);
        self.is_stale = true;
    }

    pub fn hear_history(&mut self, news: history::News) {
        if let Some(problem) = self.strip.hear(news) {
            self.tell(problem);
        }
        self.is_stale = true;
    }

    pub fn hear_files(&mut self, news: courier::News) {
        if let courier::News::MayUse(may) = &news {
            self.recordings.may_export = may.videos;
        }
        self.files.hear(news);
        self.is_stale = true;
    }

    /// Someone drags files over the window, or doesn't any more.
    pub fn set_dropping(&mut self, is_dropping: bool) {
        self.files.is_dropping = is_dropping;
        self.is_stale = true;
    }

    pub fn set_quality(&mut self, quality: Quality, round_trip: Option<Duration>, own: Load) {
        self.settings.set_quality(quality, round_trip, own);
        self.is_stale = true;
    }

    /// Another frame has come.
    pub fn count(&mut self, frame: &Picture) {
        self.settings.full_color = frame.has_full_color();
        self.settings.count(frame.bytes, frame.decoding);
    }

    pub fn has_gpu(&mut self, has_one: bool) {
        self.settings.numbers.has_glass = has_one;
    }

    /// One of the frames hasn't been shown.
    pub fn count_dropped(&mut self) {
        self.settings.count_dropped();
    }

    /// Says something for a moment.
    pub fn announce(&mut self, text: String) {
        self.announcement = Some(text);
        self.is_stale = true;
    }

    /// Until it is over, or the person has read it.
    pub fn set_problem(&mut self, problem: Option<ServerProblem>) {
        self.problem = problem;
        self.is_command_copied = false;
        self.is_stale = true;
    }

    pub fn tell(&mut self, notice: String) {
        self.notice = Some((notice, Instant::now() + NOTICE));
        self.is_stale = true;
    }

    // What the person does.

    /// Whether the desktop waits for it to close.
    pub fn has_window(&self) -> bool {
        matches!(
            self.open,
            Some(Open::Settings | Open::Files | Open::Clipboard | Open::Player)
        )
    }

    fn show(&mut self, window: &Window, what: Option<Open>) {
        if what == self.open {
            return;
        }
        self.recordings.forget_list();
        // An answer is still there after someone has looked at a moment in it.
        if self.open == Some(Open::Settings) && what != Some(Open::Player) {
            self.recordings.stop_asking();
        }
        if what != Some(Open::Player) {
            self.recordings.close();
        }
        if self.open == Some(Open::Clipboard) {
            self.strip.close();
        }
        self.open = what;
        self.files.is_open = what == Some(Open::Files);
        self.was_clicked = what.is_some();
        self.is_called = false;
        self.is_stale = true;
        match what {
            Some(Open::Settings) => {
                self.choices.full_screen = window.fullscreen().is_some();
                self.settings.scale = window.scale_factor();
                self.settings.has_several = self.may_use_several(window);
                self.settings.open();
                self.connecting.look();
            }
            Some(Open::Files) => self.files.open(),
            Some(Open::Clipboard) => {
                self.pen.put_down();
                self.strip.open();
            }
            Some(Open::List | Open::Player) => {}
            None => self.give_up_keyboard(),
        }
        if what.is_some() {
            window.set_cursor_visible(true);
            window.set_cursor(CursorIcon::Default);
        }
    }

    pub fn screen(&self) -> &Screen {
        &self.screen
    }

    fn open_chat(&mut self, window: &Window) {
        self.show(window, None);
        self.has_chat = true;
        self.is_stale = true;
        self.chat.open();
        self.was_clicked = !self.has_chat_window();
    }

    pub fn close_chat(&mut self) {
        self.has_chat = false;
        self.is_stale = true;
        self.chat.close();
        self.give_up_keyboard();
    }

    /// Whether the chat wants a window of its own.
    pub fn has_chat_window(&self) -> bool {
        self.has_chat && self.choices.chat == ChatPlace::Window
    }

    /// Where the chat is in a window of this size, if it is there.
    fn dock(&self, size: Vec2) -> Option<Rect> {
        if !self.has_chat || self.has_chat_window() || self.open == Some(Open::Player) {
            return None;
        }
        let all = Rect::from_min_size(Pos2::ZERO, size);
        if size.x < NARROW {
            let width = WIDTH.min(size.x - 2.0 * EDGE);
            let top = self.strip() + EDGE;
            let size = vec2(width, (size.y - top - EDGE).min(544.0));
            return Some(Align2::CENTER_TOP.anchor_size(pos2(all.center().x, top), size));
        }
        Some(match self.choices.chat {
            ChatPlace::Left => all.with_max_x(WIDTH),
            ChatPlace::Bottom => all.with_min_y(size.y - CHAT.min(size.y * 0.45)),
            _ => all.with_min_x(size.x - WIDTH),
        })
    }

    /// The part of a window of this size that the desktop gets.
    pub fn free(&self, size: Vec2) -> Rect {
        let mut free = Rect::from_min_size(Pos2::ZERO, size);
        if let Some(dock) = self.dock(size).filter(|_| size.x >= NARROW) {
            match self.choices.chat {
                ChatPlace::Left => free.min.x = dock.right(),
                ChatPlace::Bottom => free.max.y = dock.top(),
                _ => free.max.x = dock.left(),
            }
        }
        free.min.y += self.strip();
        free
    }

    pub fn open_settings(&mut self, window: &Window) {
        self.show(window, Some(Open::Settings));
    }

    /// The same keys close it again.
    pub fn switch_clipboard(&mut self, window: &Window) {
        let is_open = self.open == Some(Open::Clipboard);
        self.show(window, (!is_open).then_some(Open::Clipboard));
    }

    #[cfg(target_os = "macos")]
    fn open_settings_at(&mut self, window: &Window, page: Page) {
        self.open_settings(window);
        self.settings.turn_to(page);
        self.is_stale = true;
    }

    /// Whether full screen can cover more than one monitor. A single app stays on one.
    pub fn may_use_several(&self, window: &Window) -> bool {
        !self.is_one_app && window.available_monitors().nth(1).is_some()
    }

    /// What the menus can do with it.
    #[cfg(target_os = "macos")]
    pub fn menus(&self) -> State {
        let recordings = &self.recordings;
        let has_others = self.has_others();
        let mut can = vec![
            Choice::Settings(None),
            Choice::Disconnect,
            Choice::Mute,
            Choice::ShowPanel,
            Choice::FullScreen,
            Choice::OneMonitor,
            Choice::Numbers,
        ];
        let some = [
            (recordings.may_record(), Choice::Record),
            (recordings.is_useful(), Choice::Past),
            (self.files.is_allowed(), Choice::Files),
            (self.pen.may_use_board, Choice::Board),
            (self.chat.is_useful(), Choice::Chat),
            (has_others, Choice::People),
            (self.call.may_join() && !self.call.is_in(), Choice::Join),
            (self.call.is_in(), Choice::Leave),
            (self.call.is_in(), Choice::MuteCall),
            (self.call.may_show_camera(), Choice::Camera),
            (has_others, Choice::Draw),
            (has_others, Choice::Panel(Place::Float)),
            (has_others, Choice::Panel(Place::Dock)),
            (has_others, Choice::Panel(Place::Hide)),
        ];
        can.extend(
            some.into_iter()
                .filter(|(is_there, _)| *is_there)
                .map(|(_, choice)| choice),
        );
        let is_owner = self.people.is_owner();
        let pages = (self.settings).pages(&self.connecting, &self.strip, recordings, is_owner);
        can.extend(pages.into_iter().map(|page| Choice::Settings(Some(page))));

        let mut on = vec![Choice::Panel(self.choices.place)];
        let some = [
            (recordings.is_on(), Choice::Record),
            (self.choices.is_muted, Choice::Mute),
            (self.call.is_in() && self.call.is_muted(), Choice::MuteCall),
            (self.call.shows_camera(), Choice::Camera),
            (self.choices.shows_numbers, Choice::Numbers),
        ];
        on.extend(
            some.into_iter()
                .filter(|(is_on, _)| *is_on)
                .map(|(_, choice)| choice),
        );
        State { can, on }
    }

    /// Does what someone has chosen in the menus, if it is something in here.
    #[cfg(target_os = "macos")]
    pub fn choose(&mut self, window: &Window, choice: Choice) {
        if matches!(choice, Choice::Settings(_) | Choice::Past | Choice::Files) {
            self.pen.put_down();
        }
        match choice {
            Choice::Settings(None) => self.open_settings(window),
            Choice::Settings(Some(page)) => self.open_settings_at(window, page),
            Choice::Record => self.recordings.switch(),
            Choice::Past if self.open == Some(Open::Player) || self.recordings.go_back() => {}
            // It can be turned on there.
            Choice::Past => self.open_settings_at(window, Page::Recording),
            Choice::Files => self.show(window, Some(Open::Files)),
            Choice::ShowPanel => {
                self.pen.put_down();
                self.show(window, None);
                self.come_out();
            }
            Choice::Chat => self.open_chat(window),
            Choice::Board => self.draw_on(window, Surface::Board),
            Choice::Draw => self.draw_on(window, Surface::Desktop),
            Choice::Join | Choice::Leave => {
                self.show(window, None);
                self.call.press();
            }
            Choice::MuteCall => self.call.switch_microphone(),
            Choice::Camera => self.call.switch_camera(),
            Choice::Mute => self.choices.is_muted ^= true,
            Choice::Numbers => self.choices.shows_numbers ^= true,
            Choice::Panel(place) => self.choices.place = place,
            _ => {}
        }
        self.is_stale = true;
    }

    fn draw_on(&mut self, window: &Window, surface: Surface) {
        self.show(window, None);
        self.chat.news = None;
        self.pen.take(surface);
        self.is_stale = true;
    }

    /// For someone who uses the keyboard. Tab goes on from its first button.
    pub fn call_up(&mut self, window: &Window) {
        self.pen.put_down();
        self.show(window, self.has_others().then_some(Open::List));
        self.come_out();
    }

    fn come_out(&mut self) {
        self.is_called = self.open.is_none();
        self.focuses = true;
        self.is_stale = true;
    }

    fn give_up_keyboard(&mut self) {
        self.was_clicked = false;
        self.is_called = false;
        self.screen.context.memory_mut(|memory| {
            if let Some(focused) = memory.focused() {
                memory.surrender_focus(focused);
            }
        });
    }

    fn has_others(&self) -> bool {
        self.people.others().next().is_some()
    }

    /// Whether someone looks for it, or it has something new.
    fn is_wanted(&self) -> bool {
        self.is_near || self.is_called || self.until.is_some() || self.screen.is_read
    }

    fn shape(&self) -> Option<Shape> {
        if self.call.asks() {
            return Some(Shape::Call);
        }
        if self.pen.is_up() {
            return Some(Shape::Pen);
        }
        let asks = self.devices().iter().any(|device| device.asks());
        if asks && self.open != Some(Open::List) {
            return Some(Shape::Device);
        }
        let is_alone = !self.has_others();
        if is_alone && self.chat.news.is_none() {
            return self.is_wanted().then_some(Shape::Alone);
        }
        Some(match self.open {
            Some(Open::List) => Shape::List,
            _ if self.people.has_question() => Shape::Question,
            _ if self.chat.news.is_some() => Shape::News,
            _ if self.choices.place == Place::Hide && !self.is_wanted() => Shape::Line,
            _ => Shape::Faces,
        })
    }

    /// Whether there is anything to draw.
    pub fn is_visible(&self) -> bool {
        self.has_window()
            || self.pen.has_letters()
            || self.files.is_visible()
            || self.notice.is_some()
            || self.announcement.is_some()
            || self.problem.is_some()
            || self.buttons() > 0
            || self.call.is_in()
            || self.choices.shows_numbers
            || self.has_chat && !self.has_chat_window()
            || self.shape().is_some()
    }

    /// Nothing of it shows, so there is nothing to draw either.
    pub fn rest(&mut self) {
        self.is_stale = false;
    }

    /// Whether the mouse is on it, and not on the desktop.
    pub fn has_pointer(&self) -> bool {
        self.is_at(LogicalPosition::new(self.pointer.x, self.pointer.y))
    }

    /// Whether it covers the desktop there.
    pub fn is_at(&self, place: LogicalPosition<f32>) -> bool {
        self.has_window()
            || self.is_visible()
                && (place.y < self.strip()
                    || (self.screen.context.layer_id_at(pos2(place.x, place.y)))
                        .is_some_and(|layer| layer.order != Order::Background))
    }

    /// Whether what the person types is for it.
    pub fn has_keyboard(&self) -> bool {
        (self.open.is_some() || self.has_chat) && self.was_clicked
            || self.is_called
            || self.has_window()
            || self.pen.has_keyboard()
    }

    /// How much of the window it takes away from the desktop.
    pub fn strip(&self) -> f32 {
        // For someone alone it comes and goes, and the desktop shouldn't change its size with that.
        if self.choices.place == Place::Dock && self.has_others() {
            STRIP
        } else {
            0.0
        }
    }

    pub fn hear(&mut self, window: &Window, event: &WindowEvent) {
        let was_visible = self.is_visible();
        let had_pointer = self.has_pointer();
        match event {
            WindowEvent::CursorMoved { position, .. } => self.moved(window, *position),
            WindowEvent::CursorLeft { .. } => self.left(window),
            WindowEvent::MouseInput {
                state: ElementState::Pressed,
                ..
            } => self.pressed(window),
            _ => {}
        }
        let is_for_desktop = match event {
            WindowEvent::KeyboardInput { .. } | WindowEvent::Ime(_) => !self.has_keyboard(),
            WindowEvent::CursorMoved { .. } => {
                let is_held = self.screen.context.input(|input| input.pointer.any_down());
                !had_pointer && !self.has_pointer() && !is_held
            }
            // It hears that someone clicks elsewhere, but not what they scroll there.
            WindowEvent::MouseWheel { .. } => !self.has_pointer(),
            _ => false,
        };
        let draws = !is_for_desktop && self.screen.hear(window, event);
        if self.is_visible() {
            self.is_stale |= draws;
        } else {
            // Nobody else looks at them.
            self.screen.ignore();
        }
        self.is_stale |= was_visible != self.is_visible();
    }

    fn pressed(&mut self, window: &Window) {
        self.was_clicked = self.has_pointer();
        if !self.was_clicked {
            self.give_up_keyboard();
            if self.open == Some(Open::List) {
                self.show(window, None);
            }
        }
    }

    /// A finger is there. It can pull the panel out of the top edge.
    pub fn touched(&mut self, window: &Window, position: PhysicalPosition<f64>, starts: bool) {
        let place = position.to_logical::<f32>(window.scale_factor());
        let was_near = self.is_near;
        if starts && self.is_at(place) {
            self.is_pulled = false;
        } else if starts {
            self.is_pulled = place.y <= PULL.0 && self.is_beside(window, place.x);
            self.is_near = false;
        } else if self.is_pulled && place.y >= PULL.1 {
            self.is_pulled = false;
            self.is_near = true;
        }
        self.is_stale |= was_near != self.is_near;
    }

    /// Whether someone there means the panel.
    fn is_beside(&self, window: &Window, x: f32) -> bool {
        (x - self.middle(window)).abs() - self.area.width().max(LINE.x) / 2.0 < REACH
    }

    fn moved(&mut self, window: &Window, position: PhysicalPosition<f64>) {
        let place = position.to_logical::<f32>(window.scale_factor());
        self.pointer = pos2(place.x, place.y);
        let is_there = self.is_beside(window, place.x);
        let is_at_top = place.y <= TOP || place.y <= TOP_OF_WINDOW && window.fullscreen().is_none();
        if !is_at_top || !is_there {
            self.resting = None;
        } else if !self.is_near {
            self.resting.get_or_insert_with(|| Instant::now() + REST);
        }
        // It has shown itself for a moment, and stays for a mouse that comes to it.
        self.is_near |= self.until.is_some() && self.has_pointer();
        self.is_near &= is_there && place.y < GONE;
    }

    /// The mouse isn't in the window any more. Whoever overshoots the top edge wants the panel too.
    fn left(&mut self, window: &Window) {
        let is_above = self.pointer.y < GONE
            && self.is_beside(window, self.pointer.x)
            && window.fullscreen().is_none();
        if is_above {
            // Nobody hears where the mouse goes from here, so it can't stay until that is far away.
            self.until = self.until.max(Some(Instant::now() + HELLO));
            self.is_stale = true;
        }
        (self.is_near, self.resting) = (false, None);
    }

    /// Where its middle is, from the left. It always stays inside.
    fn middle(&self, window: &Window) -> f32 {
        let room = self.free(size_of(window));
        let free = (room.width() - self.area.width().max(0.0) - 2.0 * EDGE).max(0.0);
        room.center().x + self.choices.side * free / 2.0
    }

    /// Does what is due. Returns whether to ask the desktop how the picture arrives.
    pub fn wait(&mut self) -> bool {
        let now = Instant::now();
        let is_due = |time: &mut Option<Instant>| time.take_if(|time| *time <= now).is_some();
        let is_near = is_due(&mut self.resting);
        self.is_near |= is_near;
        let is_over = self.notice.take_if(|(_, until)| *until <= now).is_some();
        self.is_stale |= is_near | is_over | is_due(&mut self.until);
        self.is_stale |=
            self.chat.fade() | self.screen.is_due() | self.pen.wait() | self.files.wait();
        let has_settings = self.open == Some(Open::Settings);
        let asks = (has_settings || self.choices.shows_numbers) && self.settings.asks();
        // Someone may plug in a device while they look there.
        if asks && has_settings && self.connecting.look() {
            self.is_stale = true;
        }
        asks
    }

    /// When to call `wait` again.
    pub fn next(&self) -> Option<Instant> {
        let settings = self
            .settings
            .next()
            .filter(|_| self.open == Some(Open::Settings) || self.choices.shows_numbers);
        let notice = self.notice.as_ref().map(|(_, until)| *until);
        let screen = self.screen.next();
        let pen = self.pen.next();
        let files = self.files.next();
        let times = [
            self.resting,
            self.until,
            settings,
            notice,
            screen,
            pen,
            files,
        ];
        times
            .into_iter()
            .flatten()
            .chain(self.chat.next_fade())
            .min()
    }

    pub fn read(&mut self, event: accesskit_winit::WindowEvent) {
        self.screen.read(event);
        self.is_stale = true;
    }

    /// Whether it has to be drawn again.
    pub fn is_stale(&self) -> bool {
        self.is_stale
    }

    /// Lays everything out, and changes the choices to what this person does with it.
    pub fn draw(&mut self, window: &Window) -> Layer {
        self.is_stale = false;
        let input = self.screen.start(window);
        let context = self.screen.context.clone();
        let mut next = self.open;
        let mut surface = None;
        let mut opens_chat = false;
        let mut leaves = Leaves::Nothing;
        let free = self.free(size_of(window));
        let scale = window.scale_factor() as f32;
        self.pen.flush(&context);
        // A recording is dark for everyone, so that nobody takes it for the desktop.
        context.set_theme(if self.open == Some(Open::Player) {
            egui::ThemePreference::Dark
        } else {
            egui::ThemePreference::System
        });
        let output = context.run_ui(input, |ui| {
            let context = ui.ctx().clone();
            if self.has_chat_window() {
                Screen::keep_beside(&context);
            }
            if std::mem::take(&mut self.focuses) {
                context.memory_mut(|memory| memory.move_focus(egui::FocusDirection::Next));
            }
            if self.open == Some(Open::Player) {
                if !self.recordings.draw(&context, self.choices.is_muted) {
                    next = None;
                }
                // Above the timeline.
                self.files.draw_going(&context, 72.0);
                return;
            }
            self.pen.paint(&context, &self.people, scale);
            if self.strip() > 0.0 && !self.pen.is_on_board() {
                draw_strip(ui, free);
            }
            if self.choices.shows_numbers {
                let chosen = &mut self.choices.metrics;
                self.settings.numbers.draw(&context, free, chosen);
            }
            if let Some(shape) = self.shape() {
                self.float(
                    &context,
                    window,
                    shape,
                    &mut next,
                    &mut surface,
                    &mut opens_chat,
                );
            }
            let mut place = self.beside(window);
            self.call.draw_buttons(&context, place);
            if self.call.is_in() {
                place.x += self.call.width() + GAP;
            }
            for device in self.devices_mut() {
                if device.has_button() {
                    device.draw(&context, place);
                    place.x += device::SIZE + GAP;
                }
            }
            match self.recordings.draw_buttons(&context, place) {
                Ok(false) => {}
                Ok(true) => {
                    self.settings.turn_to(Page::Recording);
                    next = Some(Open::Settings);
                }
                Err(reason) => self.tell(reason),
            }
            let top = (EDGE + device::SIZE).max(free.top()) + EDGE;
            let room = free.with_min_y(top);
            (self.call).draw_faces(&context, &self.people, room, &mut self.choices.corner);
            if let Some(dock) = self.dock(context.content_rect().size()) {
                leaves = self.draw_chat(&context, dock);
            }
            self.pen.draw_note(&context, scale);
            self.files.draw_over(&context);
            if self.open == Some(Open::Files) {
                match self.files.draw(&context) {
                    Done::Nothing => {}
                    Done::Closed => next = None,
                    Done::Upload(choice) => self.loader.pick_uploads(choice),
                    Done::Download { path, size } => self.loader.pick_place(path, size),
                }
            }
            if self.open == Some(Open::Clipboard) && !self.strip.draw(&context) {
                next = None;
            }
            if self.open == Some(Open::Settings) {
                let parts = Parts {
                    choices: &mut self.choices,
                    can_resize: self.people.can_resize(),
                    is_owner: self.people.is_owner(),
                    connecting: &mut self.connecting,
                    another_device: &mut self.another_device,
                    recordings: &mut self.recordings,
                    strip: &mut self.strip,
                };
                if !self.settings.draw(&context, parts) {
                    next = None;
                }
                if self.settings.watches() {
                    next = Some(Open::Player);
                }
            }
            if let Some(notice) = self.connecting.take_notice() {
                self.tell(notice);
            }
            if self.notice.is_some() || self.announcement.is_some() || self.problem.is_some() {
                let mut below = if self.shape().is_some() {
                    self.area.bottom()
                } else if self.buttons() > 0 || self.call.is_in() {
                    EDGE + device::SIZE
                } else {
                    0.0
                };
                below += EDGE;
                if let Some((notice, _)) = &self.notice {
                    below += draw_notice(&context, notice, below, free) + GAP;
                }
                // One after the other, because both can be high.
                if let Some(text) = &self.announcement {
                    if draw_announcement(&context, text, below, free) {
                        self.announcement = None;
                    }
                } else if let Some(problem) = &self.problem
                    && draw_problem(&context, problem, &mut self.is_command_copied, below, free)
                {
                    self.problem = None;
                }
            }
        });
        self.pen.follow_keys(&context);
        self.cards.update();
        self.keys.update();
        if let Some(surface) = surface {
            next = None;
            self.draw_on(window, surface);
        }
        let escapes = context.input(|input| input.key_pressed(egui::Key::Escape));
        if escapes && next == Some(Open::List) {
            next = None;
        }
        if escapes && self.is_called {
            self.give_up_keyboard();
            self.is_stale = true;
        }
        next = next.filter(|open| match open {
            Open::List => self.has_others(),
            Open::Files => self.files.is_allowed(),
            Open::Clipboard => self.strip.state.is_useful(),
            Open::Settings => true,
            Open::Player => self.recordings.is_watching(),
        });
        self.show(window, next);
        if opens_chat {
            self.open_chat(window);
        }
        match leaves {
            Leaves::Nothing => {}
            Leaves::Keyboard if window_is_wide(window) => {
                self.give_up_keyboard();
                self.is_stale = true;
            }
            Leaves::Keyboard | Leaves::Chat => self.close_chat(),
        }
        if self.has_chat && !self.chat.is_useful() {
            self.close_chat();
        }
        self.is_stale |= next != self.open;
        let mut layer = self.screen.finish(window, output);
        layer.panes.clone_from(&self.strip.panes);
        if self.choices.shows_numbers {
            layer.panes.extend(&self.settings.numbers.panes);
        }
        layer
    }

    /// The chat beside the desktop, or over it.
    fn draw_chat(&mut self, context: &egui::Context, dock: Rect) -> Leaves {
        let was = self.choices.chat;
        let colors = Colors::of(context);
        let is_over = context.content_rect().width() < NARROW;
        let mut frame = Frame::NONE.fill(colors.panel);
        if is_over {
            frame = card(colors, 22);
        }
        let area = Area::new(Id::unique("chat"))
            .order(Order::Middle)
            .fixed_pos(dock.min)
            .constrain(false);
        let room = Room {
            width: dock.width(),
            height: dock.height(),
            fills: !is_over,
        };
        let is_read = self.screen.is_read;
        let shown = area.show(context, |ui| {
            let place = (!is_over).then_some(&mut self.choices.chat);
            let (people, chat) = (&self.people, &mut self.chat);
            let (remote, loader) = (&self.remote, &self.loader);
            let shown = frame.show(ui, |ui| {
                chat.draw(ui, room, place, people, remote, loader, is_read)
            });
            if !is_over {
                let line = Stroke::new(1.0, colors.fill_more);
                let kind = egui::StrokeKind::Outside;
                ui.painter().rect_stroke(dock, 0.0, line, kind);
            }
            shown.inner
        });
        if was != self.choices.chat {
            // Someone who has moved it goes on writing there.
            self.chat.open();
            self.is_stale = true;
        }
        shown.inner
    }

    /// The same in a window of its own.
    pub fn draw_chat_in(&mut self, screen: &mut Screen, window: &Window) -> Layer {
        let (news, was) = (self.chat.unread, self.choices.chat);
        let input = screen.start(window);
        let context = screen.context.clone();
        let mut leaves = Leaves::Nothing;
        let output = context.run_ui(input, |ui| {
            let area = ui.ctx().content_rect();
            let colors = Colors::of(ui.ctx());
            ui.painter().rect_filled(area, 0.0, colors.panel);
            let room = Room {
                width: area.width(),
                height: area.height(),
                fills: true,
            };
            let place = Some(&mut self.choices.chat);
            let (people, chat) = (&self.people, &mut self.chat);
            let (remote, loader) = (&self.remote, &self.loader);
            leaves = chat.draw(ui, room, place, people, remote, loader, screen.is_read);
        });
        if leaves == Leaves::Chat {
            self.close_chat();
        }
        if was != self.choices.chat {
            // It goes back into the main window.
            self.chat.open();
        }
        // What the main window shows can use them too.
        self.is_stale |= !output.textures_delta.is_empty()
            || news != self.chat.unread
            || was != self.choices.chat;
        screen.finish(window, output)
    }

    fn float(
        &mut self,
        context: &egui::Context,
        window: &Window,
        shape: Shape,
        next: &mut Option<Open>,
        surface: &mut Option<Surface>,
        opens_chat: &mut bool,
    ) {
        let colors = Colors::of(context);
        let is_large = shape == Shape::List;
        let is_docked = self.strip() > 0.0;
        // It comes out of the edge, so there is no gap where the mouse would lose it.
        let is_at_edge = self.choices.place == Place::Hide && self.has_others();
        let top = match shape {
            Shape::Line => 0.0,
            _ if is_at_edge => 0.0,
            _ if is_docked && !is_large => (STRIP - people::BUTTON) / 2.0,
            _ => EDGE,
        };
        let mut frame = card(colors, if is_large { 22 } else { 18 });
        if is_at_edge {
            (frame.corner_radius.nw, frame.corner_radius.ne) = (0, 0);
        }
        if shape == Shape::Line {
            frame = Frame::NONE;
        }
        let area = Area::new(Id::unique("panel"))
            .pivot(Align2::CENTER_TOP)
            .fixed_pos(pos2(self.middle(window), top))
            .constrain(false);
        let shown = area.show(context, |ui| {
            frame.show(ui, |ui| self.fill(ui, shape, next, surface, opens_chat));
        });
        let area = shown.response.rect;
        if (area.width() - self.area.width()).abs() > 0.5 {
            // Its place depends on that.
            context.request_discard("the panel has another width");
            // If that was one time too many for this picture, the next one has it right.
            context.request_repaint();
        }
        self.area = area;
    }

    /// Where the first button for a microphone, camera, smart card or security key is: next to the panel, or in its place.
    fn beside(&self, window: &Window) -> Pos2 {
        let top = if self.strip() > 0.0 {
            (STRIP - device::SIZE) / 2.0
        } else {
            EDGE
        };
        let count = self.buttons() as f32;
        let mut wide = count * (device::SIZE + GAP) - GAP;
        if self.call.is_in() {
            wide += self.call.width() + GAP;
        }
        if self.shape().is_none() {
            return pos2(self.middle(window) - wide / 2.0, top);
        }
        let right = self.area.right() + GAP;
        let end = self.free(size_of(window)).right();
        let left = self.area.left() - GAP - wide;
        let is_inside = right + wide + EDGE <= end;
        pos2(if is_inside { right } else { left }, top)
    }

    fn fill(
        &mut self,
        ui: &mut Ui,
        shape: Shape,
        next: &mut Option<Open>,
        surface: &mut Option<Surface>,
        opens_chat: &mut bool,
    ) {
        match shape {
            Shape::Alone => {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    if labeled_button(ui, Icon::Gear, "Settings").clicked() {
                        *next = Some(Open::Settings);
                    }
                    if self.pen.may_use_board
                        && labeled_button(ui, Icon::Board, "Whiteboard").clicked()
                    {
                        *surface = Some(Surface::Board);
                    }
                    if self.chat.is_useful() {
                        let label = match self.chat.unread {
                            0 => "Chat".to_owned(),
                            unread => format!("Chat ({unread})"),
                        };
                        if labeled_button(ui, Icon::Chat, &label).clicked() {
                            *opens_chat = true;
                        }
                    }
                    if self.strip.state.is_useful()
                        && labeled_button(ui, Icon::Clipboard, "Clipboard").clicked()
                    {
                        *next = Some(Open::Clipboard);
                    }
                    if self.files.is_allowed()
                        && labeled_button(ui, Icon::Folder, "Files").clicked()
                    {
                        *next = Some(Open::Files);
                    }
                });
            }
            Shape::Pen => {
                ui.horizontal(|ui| self.pen.bar(ui));
            }
            Shape::Line => {
                let (area, response) = ui.allocate_exact_size(LINE, Sense::click());
                response.widget_info(|| WidgetInfo::labeled(Role::Button, true, "People"));
                draw_line(ui, area, self.chat.unread > 0);
                if response.clicked() {
                    *next = Some(Open::List);
                }
            }
            Shape::Faces => {
                let response = (self.people).faces(ui, self.chat.unread, self.call.callers());
                self.follow_drag(ui, &response);
                if response.clicked() {
                    *next = Some(Open::List);
                }
            }
            Shape::Question => {
                ui.horizontal(|ui| self.people.question(ui, &self.remote));
            }
            Shape::Call => {
                ui.horizontal(|ui| self.call.question(ui, &self.people));
            }
            Shape::Device => {
                let device = self.devices_mut().into_iter().find(|device| device.asks());
                if let Some(device) = device {
                    ui.horizontal(|ui| device.question(ui));
                }
            }
            Shape::News => {
                let is_board = self.chat.news.as_ref().is_some_and(|news| news.is_board);
                if self.draw_news(ui).clicked() {
                    if is_board {
                        *surface = Some(Surface::Board);
                    } else {
                        *opens_chat = true;
                    }
                }
            }
            Shape::List => {
                let margin = Margin {
                    left: 18,
                    right: 18,
                    top: 8,
                    bottom: 16,
                };
                Frame::new().inner_margin(margin).show(ui, |ui| {
                    ui.set_width(WIDTH - 36.0);
                    let had = self.choices.place;
                    let offer = Offer {
                        chat: self.chat.is_useful(),
                        unread: self.chat.unread,
                        board: self.pen.may_use_board,
                        clipboard: self.strip.state.is_useful(),
                        files: self.files.is_allowed(),
                        call: self.call.label(),
                        clear: self.pen.can_clear_desktop(),
                    };
                    let list = &mut self.people;
                    let callers = self.call.callers();
                    let wish = list.list(ui, &self.remote, &mut self.choices, offer, callers);
                    if self.choices.place != had && self.choices.place == Place::Hide {
                        // Someone who hides it wants to see that.
                        *next = None;
                    }
                    match wish {
                        Some(Wish::Settings) => *next = Some(Open::Settings),
                        Some(Wish::Clipboard) => *next = Some(Open::Clipboard),
                        Some(Wish::Files) => *next = Some(Open::Files),
                        Some(Wish::Chat) => *opens_chat = true,
                        Some(Wish::Call) => {
                            *next = None;
                            self.call.press();
                        }
                        Some(Wish::Draw) => *surface = Some(Surface::Desktop),
                        Some(Wish::Board) => *surface = Some(Surface::Board),
                        Some(Wish::Clear) => self.pen.clear(),
                        None => {}
                    }
                });
            }
        }
    }

    /// People can move it to the side.
    fn follow_drag(&mut self, ui: &Ui, response: &Response) {
        let free =
            self.free(ui.ctx().content_rect().size()).width() - self.area.width() - 2.0 * EDGE;
        if response.dragged() && free > 0.0 {
            let side = self.choices.side + 2.0 * response.drag_delta().x / free;
            self.choices.side = side.clamp(-1.0, 1.0);
        }
    }

    /// What someone has just written.
    fn draw_news(&self, ui: &mut Ui) -> Response {
        let Some(news) = &self.chat.news else {
            return ui.allocate_response(Vec2::ZERO, Sense::click());
        };
        let colors = Colors::of(ui.ctx());
        let line = |text: &str, font: FontId, width: f32| {
            let mut job = LayoutJob::simple_singleline(text.to_owned(), font, colors.text);
            job.wrap = TextWrapping::truncate_at_width(width);
            ui.painter().layout_job(job)
        };
        let name = line(&news.name, bold(15.0), 160.0);
        let text = line(
            &news.text,
            FontId::proportional(15.0),
            280.0 - name.size().x / 2.0,
        );
        // The face, the name and the text, and what is between them.
        let size = vec2(
            42.0 + name.size().x + 6.0 + text.size().x + 16.0,
            people::BUTTON,
        );
        let (area, response) = ui.allocate_exact_size(size, Sense::click());
        response.widget_info(|| {
            let label = format!("{}: {}", news.name, news.text);
            WidgetInfo::labeled(Role::Button, true, label)
        });
        let picture = Rect::from_min_size(area.min + Vec2::splat(4.0), Vec2::splat(28.0));
        let face = self.people.face(news.person, &news.name, news.is_agent);
        face.paint(ui.painter(), picture);
        let mut place = pos2(area.left() + 42.0, area.center().y - name.size().y / 2.0);
        let width = name.size().x;
        ui.painter().galley(place, name, colors.text);
        place.x += width + 6.0;
        ui.painter().galley(place, text, colors.text);
        ring(ui, &response, people::BUTTON / 2.0);
        response
    }
}

fn size_of(window: &Window) -> Vec2 {
    let size = window.inner_size().to_logical(window.scale_factor());
    vec2(size.width, size.height)
}

fn window_is_wide(window: &Window) -> bool {
    size_of(window).x >= NARROW
}

/// Above the free part of the window.
fn draw_strip(ui: &Ui, free: Rect) {
    let context = ui.ctx();
    let area = free.with_min_y(0.0).with_max_y(free.top());
    let painter = context.layer_painter(egui::LayerId::background());
    let colors = Colors::of(context);
    painter.rect_filled(area, 0.0, colors.panel.lerp_to_gamma(colors.fill_more, 0.6));
}

/// Dark on bright desktops, with a bright edge on dark ones.
fn draw_line(ui: &Ui, area: Rect, has_news: bool) {
    let mut line = area.with_max_y(area.top() + 4.0);
    let round = egui::CornerRadius {
        nw: 0,
        ne: 0,
        sw: 4,
        se: 4,
    };
    let bright = egui::Color32::from_white_alpha(217);
    ui.painter().rect_filled(line.expand(1.0), round, bright);
    line.min.y -= 1.0;
    let color = if has_news {
        egui::Color32::from_rgb(0x2f, 0x80, 0xff)
    } else {
        egui::Color32::from_rgb(0x1d, 0x1d, 0x1f)
    };
    ui.painter().rect_filled(line, round, color);
}

/// Returns whether the person has read it.
fn draw_announcement(context: &egui::Context, text: &str, top: f32, free: Rect) -> bool {
    const TITLE: &str = "Message from your administrator";
    let colors = Colors::of(context);
    let area = Area::new(Id::unique("announcement"))
        .anchor(Align2::CENTER_TOP, vec2(0.0, top))
        .constrain_to(free.with_min_y(0.0));
    let shown = area.show(context, |ui| {
        let frame = card(colors, 18).inner_margin(Margin::same(16));
        frame
            .show(ui, |ui| {
                ui.set_max_width(400.0);
                ui.label(egui::RichText::new(TITLE).font(bold(15.0)));
                let response = ui.label(text);
                let label = format!("{TITLE}: {text}");
                response.widget_info(|| WidgetInfo::labeled(Role::Alert, true, &label));
                ui.add_space(8.0);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
                    button(ui, "OK", true, vec2(72.0, 32.0)).clicked()
                })
                .inner
            })
            .inner
    });
    shown.inner
}

/// Returns whether the person has read it.
fn draw_problem(
    context: &egui::Context,
    problem: &ServerProblem,
    is_copied: &mut bool,
    top: f32,
    free: Rect,
) -> bool {
    let colors = Colors::of(context);
    let area = Area::new(Id::unique("problem"))
        .anchor(Align2::CENTER_TOP, vec2(0.0, top))
        .constrain_to(free.with_min_y(0.0));
    let shown = area.show(context, |ui| {
        let frame = card(colors, 18).inner_margin(Margin::same(16));
        let content = frame.show(ui, |ui| {
            ui.set_max_width(400.0);
            ui.label(egui::RichText::new(&problem.title).font(bold(15.0)));
            let response = ui.label(&problem.text);
            let label = format!("{}: {}", problem.title, problem.text);
            response.widget_info(|| WidgetInfo::labeled(Role::Alert, true, &label));
            let command = egui::RichText::new(&problem.command).monospace().size(13.0);
            let field = egui::Frame::new().fill(colors.fill).corner_radius(8);
            field.inner_margin(Margin::symmetric(10, 8)).show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.add(egui::Label::new(command).wrap());
            });
            ui.add_space(8.0);
            let buttons = egui::Layout::right_to_left(egui::Align::Min);
            let buttons = ui.with_layout(buttons, |ui| {
                let copy = if *is_copied { "Copied" } else { "Copy" };
                if button(ui, copy, true, vec2(80.0, 32.0)).clicked() {
                    ui.ctx().copy_text(problem.command.clone());
                    *is_copied = true;
                }
                button(ui, "Close", false, vec2(80.0, 32.0)).clicked()
            });
            buttons.inner
        });
        content.inner
    });
    shown.inner
}

/// Returns how high it is.
fn draw_notice(context: &egui::Context, notice: &str, top: f32, free: Rect) -> f32 {
    let colors = Colors::of(context);
    Area::new(Id::unique("notice"))
        .anchor(Align2::CENTER_TOP, vec2(0.0, top))
        .constrain_to(free.with_min_y(0.0))
        .interactable(false)
        .show(context, |ui| {
            let frame = card(colors, 18).inner_margin(Margin::symmetric(16, 8));
            frame.show(ui, |ui| {
                ui.set_max_width(480.0);
                let response = ui.label(notice);
                response.widget_info(|| WidgetInfo::labeled(Role::Alert, true, notice));
            });
        })
        .response
        .rect
        .height()
}

/// How far what lights up in the toolbar stays from its border.
const INSET: f32 = 4.0;

fn labeled_button(ui: &mut Ui, icon: Icon, label: &str) -> Response {
    let colors = Colors::of(ui.ctx());
    let galley = (ui.painter()).layout_no_wrap(label.to_owned(), bold(15.0), colors.text);
    let size = vec2(galley.size().x + 56.0, people::BUTTON);
    let (area, response) = ui.allocate_exact_size(size, Sense::click());
    response.widget_info(|| WidgetInfo::labeled(Role::Button, true, label));
    let painter = ui.painter();
    if response.hovered() {
        painter.rect_filled(area.shrink(INSET), 18.0 - INSET, colors.fill);
    }
    let middle = pos2(area.left() + 23.0, area.center().y);
    icon.paint(painter, middle, 20.0, Stroke::new(1.5, colors.text));
    let place = pos2(area.left() + 40.0, area.center().y - galley.size().y / 2.0);
    painter.galley(place, galley, colors.text);
    ring(ui, &response, 18.0);
    response
}
