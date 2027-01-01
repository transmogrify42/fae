//! The window that shows a desktop.

use crate::Options;
use crate::browser;
use crate::capture;
use crate::channels::ForChannel;
use crate::chat_window::ChatWindow;
use crate::clipboard::{self, Change};
use crate::courier::{Film, News, Wish as FilesWish, safe_name};
use crate::device;
use crate::drops::Drops;
use crate::files::Choice;
use crate::fingers::Fingers;
use crate::gamepads;
use crate::history;
use crate::images;
use crate::kept;
use crate::keys;
use crate::layout::{Known, Layout};
#[cfg(target_os = "macos")]
use crate::menu;
use crate::monitors::{self, Beside, Monitors};
use crate::mouse3d;
use crate::one_app::{self, OneApp};
use crate::panel::Panel;
use crate::pen::Pen;
use crate::picture::Painter;
use crate::player;
use crate::session::{CursorImage, Event, Frame, Remote, Running};
use crate::settings::{ChatPlace, Choices};
use crate::shortcuts::Shortcuts;
use crate::start::{self, Begun, FindLocal, Found, Helpers, StartWindow, Step, Wish};
use crate::turns::Turns;
use crate::ui::Layer;
use egui::ColorImage;
use egui_winit::accesskit_winit;
use fae_protocol::saving::downloads;
use fae_protocol::{Access, Monitor, Person, Received, STILL_DOWN, ToServer, Told, VideoRate};
use image::{ImageFormat, RgbaImage};
use std::collections::HashSet;
use std::io::Cursor;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::Arc;
use std::sync::mpsc::{Sender, channel};
use std::time::{Duration, Instant};
use tokio::runtime::Runtime;
use winit::application::ApplicationHandler;
use winit::dpi::{LogicalSize, PhysicalPosition};
#[cfg(target_os = "linux")]
use winit::event::DeviceEvent;
use winit::event::{
    ElementState, Ime, KeyEvent, MouseButton, MouseScrollDelta, Touch, TouchPhase, WindowEvent,
};
use winit::event_loop::{
    ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy, OwnedDisplayHandle,
};
use winit::keyboard::PhysicalKey;
use winit::window::{
    CursorIcon, CustomCursor, Fullscreen, UserAttentionType, Window, WindowAttributes, WindowId,
};

/// Shows the desktop that `found` leads to, until the person closes the window or the
/// session ends. Must be called on the program's main thread.
pub fn show(found: Found, options: Options) -> Result<(), String> {
    run(Some(found), None, None, options)
}

/// Lets someone choose a desktop in a window, and shows it.
pub fn start(find_local: FindLocal, link: Option<String>) -> Result<(), String> {
    run(None, Some(find_local), link, Options::default())
}

fn run(
    found: Option<Found>,
    find_local: Option<FindLocal>,
    offered: Option<String>,
    options: Options,
) -> Result<(), String> {
    #[cfg(all(unix, not(target_os = "macos")))]
    check_x11_keyboard()?;
    let mut events = EventLoop::with_user_event();
    // Fae has its own.
    #[cfg(target_os = "macos")]
    winit::platform::macos::EventLoopBuilderExtMacOS::with_default_menu(&mut events, false);
    let events = events
        .build()
        .map_err(|reason| format!("Can't open a window: {reason}"))?;
    let kept = kept::choices();
    let mut program = Program {
        proxy: events.create_proxy(),
        display: events.owned_display_handle(),
        choices: Choices {
            limit: options.limit.unwrap_or(kept.limit),
            less_data: options.less_data || kept.less_data,
            ..kept
        },
        find_local,
        channels: options.channels,
        address: options.address,
        offered,
        is_remembered: false,
        wheel_comes_up: false,
        start: None,
        desktop: None,
        number: 0,
        #[cfg(target_os = "macos")]
        menus: None,
        result: Ok(()),
    };
    if let Some(found) = found {
        program.begin(found)?;
    }
    #[cfg(target_os = "macos")]
    let _links = crate::links::Links::listen({
        let proxy = program.proxy.clone();
        move |link| drop(proxy.send_event(Happened::Link(link)))
    });
    let ran = events.run_app(&mut program);
    program.leave();
    ran.map_err(|reason| format!("The window failed: {reason}"))?;
    program.result
}

/// winit panics if it needs this library for X11 and can't load it, so look first.
#[cfg(all(unix, not(target_os = "macos")))]
fn check_x11_keyboard() -> Result<(), String> {
    // The same order as in winit: Wayland first, and empty variables don't count.
    let is_set = |name| std::env::var(name).is_ok_and(|value| !value.is_empty());
    if is_set("WAYLAND_DISPLAY") || is_set("WAYLAND_SOCKET") || !is_set("DISPLAY") {
        return Ok(());
    }
    let names = ["libxkbcommon-x11.so.0", "libxkbcommon-x11.so"];
    // SAFETY: winit loads the same library right after this.
    if names
        .iter()
        .any(|name| unsafe { libloading::Library::new(*name) }.is_ok())
    {
        return Ok(());
    }
    Err(
        "Can't open a window: the library libxkbcommon-x11 is missing. Install the package \
         libxkbcommon-x11-0 on Debian and Ubuntu, or libxkbcommon-x11 on Red Hat, Rocky and Fedora."
            .into(),
    )
}

/// What can happen apart from the windows' own events.
pub enum Happened {
    /// In the session with this number.
    Session(u64, Event),
    /// In the attempt with this number to find a desktop.
    Start(u64, Step),
    Reader(accesskit_winit::Event),
    #[cfg(target_os = "macos")]
    Menu(menu::Choice),
    /// Someone has clicked this link elsewhere.
    #[cfg(target_os = "macos")]
    Link(String),
    /// This can't be used, or not any more.
    NoDevice(device::Kind),
    /// The same during a call.
    NoCall(device::Kind),
    /// This person's own camera sees this.
    SeenOwn(ColorImage),
    /// No reader has a smart card any more.
    NoCards,
    /// Someone has unplugged the device with this number.
    Unplugged(u8),
    Loaded(Loaded),
    /// In the recording with this number that someone watches.
    Watched(u64, player::News),
    /// In the session with this number.
    Files(u64, News),
    History(u64, history::News),
    /// Someone drags files over this window, or drops them there.
    Dragged(WindowId, WindowEvent),
    /// Someone has chosen these files or folders to upload.
    Upload(Vec<PathBuf>),
    /// Someone has chosen where to put a file.
    Download(FilesWish),
}

/// What another thread has read. None if it isn't an image.
pub enum Loaded {
    /// The one in the message with this number, small and large.
    Small(u64, Option<ColorImage>),
    Large(u64, Option<ColorImage>),
    /// The file that someone wants to send.
    Attached(Option<Vec<u8>>),
}

/// Asks for files and reads images, both on other threads, because that can take a while.
#[derive(Clone)]
pub struct Loader {
    proxy: EventLoopProxy<Happened>,
    window: Arc<Window>,
}

impl Loader {
    pub fn new(proxy: EventLoopProxy<Happened>, window: Arc<Window>) -> Self {
        Self { proxy, window }
    }

    pub fn load(&self, read: impl FnOnce() -> Loaded + Send + 'static) {
        let proxy = self.proxy.clone();
        std::thread::spawn(move || {
            // This only fails after the window has closed.
            let _ = proxy.send_event(Happened::Loaded(read()));
        });
    }

    pub fn device_failed(&self, kind: device::Kind) {
        // This only fails after the window has closed.
        let _ = self.proxy.send_event(Happened::NoDevice(kind));
    }

    pub fn call_failed(&self, kind: device::Kind) {
        // This only fails after the window has closed.
        let _ = self.proxy.send_event(Happened::NoCall(kind));
    }

    /// This person's own camera sees this.
    pub fn see_own(&self, picture: ColorImage) {
        // This only fails after the window has closed.
        let _ = self.proxy.send_event(Happened::SeenOwn(picture));
    }

    pub fn watched(&self, number: u64, news: player::News) {
        // This only fails after the window has closed.
        let _ = self.proxy.send_event(Happened::Watched(number, news));
    }

    pub fn cards_are_gone(&self) {
        // This only fails after the window has closed.
        let _ = self.proxy.send_event(Happened::NoCards);
    }

    pub fn is_unplugged(&self, number: u8) {
        // This only fails after the window has closed.
        let _ = self.proxy.send_event(Happened::Unplugged(number));
    }

    /// Lets the person choose what to upload.
    pub fn pick_uploads(&self, choice: Choice) {
        let dialog = dialog(&self.window);
        type Chosen = Pin<Box<dyn Future<Output = Option<Vec<rfd::FileHandle>>> + Send>>;
        // macOS wants this on the main thread.
        let chosen: Chosen = match choice {
            #[cfg(target_os = "macos")]
            Choice::Both => Box::pin(dialog.pick_files_or_folders()),
            Choice::Folders => Box::pin(dialog.pick_folders()),
            _ => Box::pin(dialog.pick_files()),
        };
        let proxy = self.proxy.clone();
        std::thread::spawn(move || {
            let files = pollster::block_on(chosen).unwrap_or_default();
            let files = files.iter().map(|file| file.path().to_owned());
            let _ = proxy.send_event(Happened::Upload(files.collect()));
        });
    }

    /// Lets the person choose where to put a file from the desktop.
    pub fn pick_place(&self, path: String, size: u64) {
        let name = path.rsplit('/').next().unwrap_or_default().to_owned();
        self.pick_target(&name, move |to| FilesWish::Download { path, size, to });
    }

    fn pick_target(&self, name: &str, wish: impl FnOnce(PathBuf) -> FilesWish + Send + 'static) {
        let mut dialog = dialog(&self.window).set_file_name(safe_name(name, cfg!(windows)));
        if let Some(folder) = downloads().filter(|folder| folder.is_dir()) {
            dialog = dialog.set_directory(folder);
        }
        // macOS wants this on the main thread.
        let choice = dialog.save_file();
        let proxy = self.proxy.clone();
        std::thread::spawn(move || {
            if let Some(place) = pollster::block_on(choice) {
                let wish = wish(place.path().to_owned());
                let _ = proxy.send_event(Happened::Download(wish));
            }
        });
    }

    /// Lets the person choose where to put a video.
    pub fn pick_video(&self, film: Film, name: &str) {
        self.pick_target(name, move |to| FilesWish::ExportVideo { film, to });
    }

    /// Lets the person choose an image.
    pub fn pick(&self) {
        // macOS wants this on the main thread.
        let choice = dialog(&self.window)
            .add_filter("Images", &["png", "jpg", "jpeg", "webp"])
            .pick_file();
        let proxy = self.proxy.clone();
        std::thread::spawn(move || {
            pollster::block_on(async {
                if let Some(file) = choice.await {
                    let image = images::shrink(&file.read().await);
                    let _ = proxy.send_event(Happened::Loaded(Loaded::Attached(image)));
                }
            });
        });
    }
}

impl From<accesskit_winit::Event> for Happened {
    fn from(event: accesskit_winit::Event) -> Self {
        Self::Reader(event)
    }
}

/// Goes from the start window to a desktop.
struct Program {
    proxy: EventLoopProxy<Happened>,
    display: OwnedDisplayHandle,
    /// From the settings, or from the command line.
    choices: Choices,
    /// None without a start window.
    find_local: Option<FindLocal>,
    channels: Arc<[ForChannel]>,
    /// What the person has typed there, or on the command line.
    address: String,
    /// A link that another program has opened, and nobody has been asked about.
    offered: Option<String>,
    /// The desktop that shows is in the list of recent ones.
    is_remembered: bool,
    /// It stays until the desktop shows.
    start: Option<StartWindow>,
    desktop: Option<Desktop>,
    /// Counts attempts. What comes late from an old one doesn't matter.
    number: u64,
    /// The next step of the wheel is a button that comes up, and not a step.
    wheel_comes_up: bool,
    #[cfg(target_os = "macos")]
    menus: Option<menu::Menus>,
    result: Result<(), String>,
}

struct Desktop {
    app: App,
    running: Running,
    /// The connection belongs to it, if it is older than the session.
    _runtime: Option<Runtime>,
}

#[cfg(target_os = "macos")]
const HOME: &str = "https://github.com/transmogrify42/fae";

impl Program {
    fn begin(&mut self, found: Found) -> Result<(), String> {
        // They are for the desktop that they were named with, and not for others after it.
        let channels = std::mem::take(&mut self.channels);
        let Begun { running, helpers } =
            (found.begin)(self.proxy.clone(), self.number, channels)
                .map_err(|reason| format!("Can't start a session: {reason}"))?;
        let app = App::new(
            running.remote.clone(),
            helpers,
            self.proxy.clone(),
            self.display.clone(),
            self.choices,
            self.number,
        );
        self.desktop = Some(Desktop {
            app,
            running,
            _runtime: found.runtime,
        });
        Ok(())
    }

    /// Ends the session, if there is one.
    fn leave(&mut self) {
        self.number += 1;
        if let Some(mut desktop) = self.desktop.take() {
            if self.is_remembered {
                desktop.app.keep_preview(&self.address);
            }
            self.is_remembered = false;
            desktop.running.leave();
        }
    }

    fn finish(&mut self, events: &ActiveEventLoop, result: Result<(), String>) {
        self.result = result;
        events.exit();
    }

    /// Shows the start window, and what went wrong.
    fn choose_again(&mut self, events: &ActiveEventLoop, problem: Option<String>) {
        self.leave();
        if let Some(start) = &mut self.start {
            start.go_back(problem);
        } else {
            match StartWindow::open(events, self.proxy.clone(), self.address.clone(), problem) {
                Ok(start) => self.start = Some(start),
                Err(reason) => return self.finish(events, Err(reason)),
            }
        }
        if let (Some(link), Some(start)) = (self.offered.take(), &mut self.start) {
            start.offer(link);
        }
    }

    /// Asks for the desktop's password in the start window, which someone who came from a terminal
    /// doesn't have yet.
    fn ask(&mut self, events: &ActiveEventLoop, remote: Remote, text: String) {
        if self.start.is_none() {
            match StartWindow::open(events, self.proxy.clone(), self.address.clone(), None) {
                Ok(start) => self.start = Some(start),
                Err(reason) => return self.finish(events, Err(reason)),
            }
        }
        let Some(start) = &mut self.start else { return };
        let (answers, given) = channel();
        std::thread::spawn(move || {
            if let Ok(start::Answer::Text(text)) = given.recv() {
                remote.send(ToServer::Answer(&text));
            }
        });
        start.wait_for(answers);
        start.ask(start::Question::Text {
            text,
            is_secret: true,
        });
    }

    fn do_wish(&mut self, events: &ActiveEventLoop, wish: Wish) {
        if self.find_local.is_none() {
            return self.finish(events, Ok(()));
        }
        let (Wish::Connect(address), Some(find_local)) = (wish, self.find_local) else {
            return self.choose_again(events, None);
        };
        self.leave();
        self.address = address;
        match self.address.parse() {
            Ok(address) => {
                let answers = start::find(address, find_local, self.number, self.proxy.clone());
                if let Some(start) = &mut self.start {
                    start.wait_for(answers);
                }
            }
            Err(reason) => {
                let reason: String = reason;
                let problem = format!("Fae doesn't understand this address: {reason}");
                self.choose_again(events, Some(problem));
            }
        }
    }

    fn step(&mut self, events: &ActiveEventLoop, step: Step) {
        let found = match step {
            Step::Asks(question) => {
                if let Some(start) = &mut self.start {
                    start.ask(question);
                }
                return;
            }
            Step::Found(found) => found,
        };
        if let Err(reason) = found.and_then(|found| self.begin(found)) {
            self.choose_again(events, Some(reason));
        }
    }

    /// What the menus offer depends on the desktop.
    #[cfg(target_os = "macos")]
    fn update_menus(&mut self) {
        let shown = self.desktop.as_ref().and_then(|it| it.app.shown.as_ref());
        let state = shown.map_or_else(menu::State::default, |shown| shown.panel.menus());
        if let Some(menus) = &mut self.menus {
            menus.follow(state);
        }
    }

    #[cfg(target_os = "macos")]
    fn list_recent(&mut self) {
        if let Some(menus) = &mut self.menus {
            menus.list_recent();
        }
    }

    #[cfg(target_os = "macos")]
    fn choose(&mut self, events: &ActiveEventLoop, choice: menu::Choice) {
        match choice {
            menu::Choice::Recent(place) => {
                let recent = self.menus.as_ref().and_then(|menus| menus.recent(place));
                let Some(address) = recent.map(|recent| recent.address.clone()) else {
                    return;
                };
                self.leave();
                self.address.clone_from(&address);
                self.choose_again(events, None);
                self.do_wish(events, Wish::Connect(address));
            }
            menu::Choice::Disconnect if self.find_local.is_some() => {
                self.choose_again(events, None)
            }
            menu::Choice::Disconnect => self.finish(events, Ok(())),
            menu::Choice::Help => crate::browser::open(HOME),
            menu::Choice::Problem => crate::browser::open(&format!("{HOME}/issues")),
            menu::Choice::Minimize => {
                if let Some(start) = &self.start {
                    start.minimize();
                } else if let Some(Desktop { app, .. }) = &self.desktop
                    && let Some(shown) = &app.shown
                {
                    shown.window.set_minimized(true);
                }
            }
            _ => {
                if let Some(Desktop { app, .. }) = &mut self.desktop {
                    app.choose(choice);
                }
            }
        }
    }

    /// Does what has to follow after something has happened in the desktop's window.
    fn follow(&mut self, events: &ActiveEventLoop) {
        let Some(Desktop { app, .. }) = &mut self.desktop else {
            return;
        };
        if let Some(text) = app.asks.take() {
            let remote = app.remote.clone();
            return self.ask(events, remote, text);
        }
        if app.shown.is_some() && !app.is_lost {
            if let Some(start) = self.start.take() {
                start.address().clone_into(&mut self.address);
                self.is_remembered = false;
            }
            if !self.is_remembered && !self.address.is_empty() {
                kept::remember(&self.address, &app.name);
                #[cfg(target_os = "macos")]
                if let Some(menus) = &mut self.menus {
                    menus.list_recent();
                }
            }
            self.is_remembered = true;
        }
        if std::mem::take(&mut app.wakes) {
            match &mut self.start {
                Some(start) => start.wake(),
                None => eprintln!("Waking the computer. This can take a minute"),
            }
        }
        if app.choices != self.choices {
            self.choices = app.choices;
            kept::keep_choices(&self.choices);
        }
        match app.result.take() {
            None => {}
            Some(Err(reason)) if self.find_local.is_some() => {
                self.choose_again(events, Some(reason));
            }
            Some(result) => self.finish(events, result),
        }
    }
}

impl ApplicationHandler<Happened> for Program {
    fn resumed(&mut self, events: &ActiveEventLoop) {
        #[cfg(target_os = "macos")]
        if self.menus.is_none() {
            let proxy = self.proxy.clone();
            let tell = move |choice| drop(proxy.send_event(Happened::Menu(choice)));
            match menu::Menus::show(tell) {
                Ok(menus) => {
                    self.menus = Some(menus);
                    self.list_recent();
                }
                Err(reason) => eprintln!("{reason}"),
            }
        }
        if self.desktop.is_none() && self.start.is_none() {
            self.choose_again(events, None);
        }
    }

    /// On macOS, nothing comes after this if someone quits.
    fn exiting(&mut self, _: &ActiveEventLoop) {
        self.leave();
    }

    fn about_to_wait(&mut self, events: &ActiveEventLoop) {
        #[cfg(target_os = "macos")]
        self.update_menus();
        let mut next = None;
        if let Some(start) = &mut self.start {
            start.wait();
            next = start.next();
        }
        if let Some(desktop) = &mut self.desktop {
            next = next.into_iter().chain(desktop.app.wait(events)).min();
        }
        events.set_control_flow(next.map_or(ControlFlow::Wait, ControlFlow::WaitUntil));
    }

    fn user_event(&mut self, events: &ActiveEventLoop, event: Happened) {
        match event {
            Happened::Session(number, event) if number == self.number => {
                if let Some(desktop) = &mut self.desktop {
                    desktop.app.happen(events, event);
                }
            }
            Happened::Start(number, step) if number == self.number => self.step(events, step),
            Happened::Files(number, news) if number == self.number => {
                if let Some(Desktop { app, .. }) = &mut self.desktop {
                    app.hear_files(news);
                }
            }
            Happened::History(number, news) if number == self.number => {
                if let Some(Desktop { app, .. }) = &mut self.desktop {
                    app.hear_history(news);
                }
            }
            Happened::Session(..)
            | Happened::Start(..)
            | Happened::Files(..)
            | Happened::History(..) => {}
            #[cfg(target_os = "macos")]
            Happened::Menu(choice) => self.choose(events, choice),
            #[cfg(target_os = "macos")]
            Happened::Link(link) => {
                self.offered = Some(link);
                self.choose_again(events, None);
            }
            Happened::NoDevice(kind) => {
                if let Some(Desktop { app, .. }) = &mut self.desktop
                    && let Some(shown) = &mut app.shown
                {
                    shown.panel.device_failed(kind);
                    shown.window.request_redraw();
                }
            }
            Happened::Unplugged(number) => {
                if let Some(Desktop { app, .. }) = &mut self.desktop
                    && let Some(shown) = &mut app.shown
                {
                    shown.panel.is_unplugged(number);
                    shown.window.request_redraw();
                }
            }
            Happened::NoCall(kind) => {
                if let Some(Desktop { app, .. }) = &mut self.desktop
                    && let Some(shown) = &mut app.shown
                {
                    shown.panel.call_failed(kind);
                    shown.window.request_redraw();
                }
            }
            Happened::SeenOwn(picture) => {
                if let Some(Desktop { app, .. }) = &mut self.desktop {
                    app.see(None, picture);
                }
            }
            Happened::NoCards => {
                if let Some(Desktop { app, .. }) = &mut self.desktop
                    && let Some(shown) = &mut app.shown
                {
                    shown.panel.cards_are_gone();
                    shown.window.request_redraw();
                }
            }
            Happened::Watched(number, news) => {
                if let Some(Desktop { app, .. }) = &mut self.desktop
                    && let Some(shown) = &mut app.shown
                {
                    if let Some(frame) = shown.panel.watched(number, news) {
                        shown.painter.set(&frame);
                    }
                    shown.window.request_redraw();
                }
            }
            Happened::Dragged(id, event) => return self.window_event(events, id, event),
            Happened::Upload(files) => {
                if let Some(Desktop { app, .. }) = &mut self.desktop
                    && let Some(shown) = &app.shown
                {
                    shown.panel.files.upload(files);
                }
            }
            Happened::Download(wish) => {
                if let Some(Desktop { app, .. }) = &self.desktop
                    && let Some(shown) = &app.shown
                {
                    shown.panel.files.wish(wish);
                }
            }
            Happened::Loaded(loaded) => {
                if let Some(Desktop { app, .. }) = &mut self.desktop {
                    app.has_loaded(loaded);
                }
            }
            Happened::Reader(event) => {
                if let Some(start) = &mut self.start
                    && start.id() == event.window_id
                {
                    start.read(event.window_event);
                } else if let Some(shown) =
                    (self.desktop.as_mut()).and_then(|desktop| desktop.app.shown.as_mut())
                {
                    let chat = shown.chat.as_mut();
                    if let Some(chat) = chat.filter(|chat| chat.id() == event.window_id) {
                        chat.read(event.window_event);
                    } else {
                        shown.panel.read(event.window_event);
                        shown.window.request_redraw();
                    }
                }
            }
        }
        self.follow(events);
    }

    /// Some X11 screens have a wheel that is made of buttons, as with VNC. For those, winit 0.30 tells of a
    /// step when the button goes down, and of another when it comes up. This comes right before each.
    #[cfg(target_os = "linux")]
    fn device_event(&mut self, _: &ActiveEventLoop, _: winit::event::DeviceId, event: DeviceEvent) {
        if let DeviceEvent::Button {
            button: 4..=7,
            state,
        } = event
        {
            self.wheel_comes_up = state == ElementState::Released;
        }
    }

    fn window_event(&mut self, events: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        if matches!(event, WindowEvent::MouseWheel { .. })
            && std::mem::take(&mut self.wheel_comes_up)
        {
            return;
        }
        if let Some(start) = &mut self.start
            && start.id() == id
        {
            if matches!(event, WindowEvent::CloseRequested | WindowEvent::Destroyed) {
                self.finish(events, Ok(()));
            } else if let Some(wish) = start.hear(&event) {
                self.do_wish(events, wish);
            }
            // Someone can forget a desktop there.
            #[cfg(target_os = "macos")]
            if matches!(
                event,
                WindowEvent::MouseInput { .. } | WindowEvent::Focused(_)
            ) {
                self.list_recent();
            }
            return;
        }
        if let Some(desktop) = &mut self.desktop {
            if desktop.app.has_window(id) {
                desktop.app.hear(event);
            } else if !desktop.app.hear_chat(id, &event) {
                desktop.app.hear_beside(id, event);
            }
        }
        self.follow(events);
    }
}

/// How long the window must keep its size before the desktop gets it. While someone drags
/// an edge, the picture is only scaled.
const SETTLED: Duration = Duration::from_millis(150);

/// How often to look for new monitors while the desktop is on all of them. Nothing tells about
/// them.
const LOOK: Duration = Duration::from_secs(2);

/// How often to look whether the window is on another screen now. Not all systems tell.
const SCREEN: Duration = Duration::from_secs(2);

/// How many pictures per second a screen shows if it doesn't say.
const USUAL_RATE: u16 = 60;

struct App {
    remote: Remote,
    helpers: Helpers,
    clipboard: Sender<Change>,
    history: Sender<history::Change>,
    /// For a screen reader.
    proxy: EventLoopProxy<Happened>,
    /// What this person has chosen in the settings, or when starting this.
    choices: Choices,
    /// What the desktop's cursor looks like. None if it is hidden.
    cursor: Option<CustomCursor>,
    layout: Layout,
    /// The keyboard layout that the desktop knows about.
    sent_layout: Option<Known>,
    /// How many pictures per second the screen shows, as the desktop knows it.
    sent_rate: u16,
    /// Pictures that come too early wait here.
    turns: Turns<Frame>,
    /// When to look whether that is still true.
    rate_at: Instant,
    /// The window opens once there is a desktop to show.
    shown: Option<Shown>,
    /// This computer's monitors, if the desktop should be on all of them, and when to look again.
    monitors: Monitors,
    look_at: Option<Instant>,
    /// How busy this computer is.
    meter: fae_load::Meter,
    /// Where the desktop's own ones are. Empty if there is only one.
    parts: Vec<Monitor>,
    /// What the desktop calls itself.
    name: String,
    /// What came for the panel before there was a window.
    early: Vec<Event>,
    early_files: Vec<News>,
    early_history: Vec<history::News>,
    may_upload: bool,
    /// Who else is connected, for the title.
    others: String,
    /// Otherwise this person can only watch. The desktop makes sure of it.
    can_control: bool,
    one_app: OneApp,
    /// What someone is writing with an input method, until it is done.
    composing: String,
    /// There is no connection at the moment.
    is_lost: bool,
    only_ssh: bool,
    /// The computer is waking up, and the person doesn't know yet.
    /// The desktop's password that has to be asked for.
    asks: Option<String>,
    wakes: bool,
    /// Whether the last picture had a color for each pixel.
    full_color: bool,
    /// When to give the desktop the window's size.
    fit_at: Option<Instant>,
    /// The desktop's size in pixels.
    desktop: (u32, u32),
    /// The keys and mouse buttons that are down.
    held: HashSet<Held>,
    fingers: Fingers,
    gamepads: Sender<gamepads::Change>,
    mouse3d: mouse3d::Mouse,
    /// One that does what the mouse does, because it isn't for programs in the desktop.
    as_mouse: Option<u64>,
    /// The keys that are down, also those that the desktop doesn't get.
    down: HashSet<u16>,
    /// When to tell the desktop again that they are.
    confirm_at: Instant,
    /// Scrolling that is too small to send yet.
    scrolled: (f64, f64),
    /// Where the pointer is in the window.
    pointer: PhysicalPosition<f64>,
    /// Whether other programs may not capture the window.
    blocks_capture: bool,
    /// Set once it is over.
    result: Option<Result<(), String>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Held {
    Key(u16),
    Button(u16),
}

impl Held {
    fn message(self, down: bool) -> ToServer<'static> {
        match self {
            Self::Key(code) => ToServer::Key { code, down },
            Self::Button(code) => ToServer::Button { code, down },
        }
    }
}

struct Shown {
    /// Must be given back before the window closes, and so comes first.
    shortcuts: Shortcuts,
    window: Arc<Window>,
    painter: Painter,
    panel: Panel,
    /// The windows on other monitors.
    beside: Vec<Beside>,
    chat: Option<ChatWindow>,
    drops: Drops,
    /// How many messages the title says are new.
    unread: usize,
    /// The part of the window that the desktop has.
    free: egui::Rect,
    /// What the panel looks like now.
    layer: Option<Layer>,
    /// The desktop's last picture.
    live: Option<Frame>,
    /// A recording shows instead.
    is_watching: bool,
}

impl Shown {
    fn is_full_screen(&self) -> bool {
        self.window.fullscreen().is_some()
    }

    fn set_full_screen(&self, is_wanted: bool) {
        let wanted = is_wanted.then_some(Fullscreen::Borderless(None));
        self.window.set_fullscreen(wanted);
    }
}

impl App {
    fn new(
        remote: Remote,
        helpers: Helpers,
        proxy: EventLoopProxy<Happened>,
        display: OwnedDisplayHandle,
        choices: Choices,
        number: u64,
    ) -> Self {
        let (history, changes) = channel();
        let clipboard = clipboard::start(remote.clone(), history.clone());
        let tell = {
            let proxy = proxy.clone();
            // This only fails after the window has closed.
            move |news| drop(proxy.send_event(Happened::History(number, news)))
        };
        history::start(
            remote.clone(),
            clipboard.clone(),
            helpers.identity.clone(),
            changes,
            tell,
        );
        Self {
            helpers,
            clipboard,
            history,
            gamepads: gamepads::start(remote.clone()),
            mouse3d: mouse3d::start(remote.clone()),
            remote,
            proxy,
            choices,
            cursor: None,
            is_lost: false,
            only_ssh: false,
            asks: None,
            wakes: false,
            full_color: true,
            layout: Layout::watch(display),
            sent_layout: None,
            sent_rate: 0,
            turns: Turns::new(USUAL_RATE),
            rate_at: Instant::now(),
            shown: None,
            monitors: Monitors::default(),
            meter: fae_load::Meter::default(),
            look_at: None,
            parts: Vec::new(),
            name: String::new(),
            early: Vec::new(),
            early_files: Vec::new(),
            early_history: Vec::new(),
            may_upload: false,
            others: String::new(),
            can_control: true,
            one_app: OneApp::default(),
            composing: String::new(),
            fit_at: None,
            desktop: (0, 0),
            held: HashSet::new(),
            fingers: Fingers::default(),
            as_mouse: None,
            down: HashSet::new(),
            confirm_at: Instant::now(),
            scrolled: (0.0, 0.0),
            pointer: PhysicalPosition::default(),
            blocks_capture: false,
            result: None,
        }
    }

    /// Puts the desktop on all monitors, or back on one, if that is due.
    fn spread(&mut self, events: &ActiveEventLoop) -> Result<(), String> {
        let is_due = self.look_at.is_some_and(|time| time <= Instant::now());
        let Some(shown) = self.shown.as_mut().filter(|_| is_due) else {
            return Ok(());
        };
        let is_wanted =
            !self.choices.one_monitor && !self.one_app.is_shown() && shown.is_full_screen();
        let monitors = if is_wanted {
            Monitors::find(events)
        } else {
            Monitors::default()
        };
        self.look_at = is_wanted.then(|| Instant::now() + LOOK);
        if monitors != self.monitors {
            self.monitors = monitors;
            self.fit_at = Some(Instant::now());
        }
        monitors::spread(
            events,
            &self.monitors,
            &self.parts,
            (&shown.window, &mut shown.painter),
            &mut shown.beside,
            self.blocks_capture,
        )?;
        shown.window.request_redraw();
        self.show_cursor();
        Ok(())
    }

    fn spread_now(&mut self) {
        self.look_at = Some(Instant::now());
    }

    /// Opens or closes the window of the chat.
    fn place_chat(&mut self, events: &ActiveEventLoop) {
        let Some(shown) = &mut self.shown else { return };
        if !shown.panel.has_chat_window() {
            shown.chat = None;
            return;
        }
        if shown.chat.is_some() {
            return;
        }
        let proxy = self.proxy.clone();
        let blocks = self.blocks_capture;
        match ChatWindow::open(events, &shown.panel, &shown.painter, proxy, blocks) {
            Ok(chat) => shown.chat = Some(chat),
            Err(reason) => {
                shown.panel.choices.chat = ChatPlace::Right;
                self.tell(reason);
            }
        }
    }

    /// Returns whether this is the window of the chat.
    fn hear_chat(&mut self, id: WindowId, event: &WindowEvent) -> bool {
        let Some(shown) = &mut self.shown else {
            return false;
        };
        let chat = shown.chat.as_mut().filter(|chat| chat.id() == id);
        let Some(chat) = chat else { return false };
        if chat.hear(event, &mut shown.panel) {
            shown.panel.close_chat();
        }
        if shown.panel.is_stale() {
            shown.window.request_redraw();
        }
        true
    }

    /// Takes in what happens in a window on another monitor, as if it were in the main one.
    fn hear_beside(&mut self, id: WindowId, mut event: WindowEvent) {
        let Some(shown) = &mut self.shown else { return };
        let Some(beside) = shown.beside.iter_mut().find(|one| one.window.id() == id) else {
            return;
        };
        let main = shown.painter.area();
        match &mut event {
            WindowEvent::RedrawRequested => {
                beside.paint(&mut shown.painter, &shown.panel.pen, &shown.panel.people);
                return;
            }
            WindowEvent::Resized(_) => {
                beside.resize();
                self.fit_at = Some(Instant::now() + SETTLED);
                return;
            }
            WindowEvent::CursorMoved { position, .. } => {
                *position = main.map_or(*position, |main| beside.in_main(*position, main));
            }
            WindowEvent::Touch(touch) => {
                touch.location =
                    main.map_or(touch.location, |main| beside.in_main(touch.location, main));
            }
            // These are about the window itself.
            WindowEvent::ScaleFactorChanged { .. }
            | WindowEvent::ThemeChanged(_)
            | WindowEvent::Occluded(_)
            | WindowEvent::Moved(_)
            | WindowEvent::Destroyed => return,
            _ => {}
        }
        self.hear(event);
    }

    /// Keeps a small picture of the desktop for the list of recent ones, unless nobody may have
    /// pictures of it.
    fn keep_preview(&mut self, address: &str) {
        if self.blocks_capture {
            return kept::forget_preview(address);
        }
        let shown = self.shown.as_mut().filter(|shown| !shown.is_watching);
        let picture = shown.and_then(|shown| shown.painter.shown());
        if let Some(file) = picture.and_then(images::preview) {
            kept::keep_preview(address, &file);
        }
    }

    fn has_window(&self, id: WindowId) -> bool {
        self.shown
            .as_ref()
            .is_some_and(|shown| shown.window.id() == id)
    }

    fn open(&mut self, events: &ActiveEventLoop) -> Result<(), String> {
        let mut size: LogicalSize<f64> = self.desktop.into();
        let monitor = events
            .primary_monitor()
            .or_else(|| events.available_monitors().next());
        // The desktop's own size, unless this screen is smaller.
        if let Some(monitor) = monitor {
            size = one_app::shrink(size, &monitor);
        }
        let options = attributes(&self.full_title())
            .with_inner_size(size)
            .with_min_inner_size(LogicalSize::new(320, 200))
            // Screen readers have to know it before it shows.
            .with_visible(false);
        let window = events
            .create_window(options)
            .map_err(|reason| format!("Can't open a window: {reason}"))?;
        // Without this, input methods stay off.
        window.set_ime_allowed(true);
        capture::block(&window, self.blocks_capture)?;
        let window = Arc::new(window);
        let display = events.owned_display_handle();
        let proxy = self.proxy.clone();
        let remote = self.remote.clone();
        let helpers = self.helpers.clone();
        let choices = self.choices;
        let mut panel = Panel::new(events, &display, &window, proxy, remote, helpers, choices);
        for news in std::mem::take(&mut self.early_files) {
            panel.hear_files(news);
        }
        for news in std::mem::take(&mut self.early_history) {
            panel.hear_history(news);
        }
        for event in std::mem::take(&mut self.early) {
            tell_panel(&mut panel, event);
        }
        panel.set_desktop(self.desktop);
        let painter = Painter::new(Arc::clone(&window), display)?;
        panel.has_gpu(painter.has_gpu());
        if let Some(gpu) = painter.decoder() {
            self.remote.decode_on(gpu);
        }
        window.set_visible(true);
        let proxy = self.proxy.clone();
        let drops = Drops::watch(events.owned_display_handle(), move |id, event| {
            // This only fails after the window has closed.
            let _ = proxy.send_event(Happened::Dragged(id, event));
        });
        self.shown = Some(Shown {
            shortcuts: Shortcuts::default(),
            window,
            painter,
            panel,
            beside: Vec::new(),
            chat: None,
            drops,
            unread: 0,
            free: egui::Rect::ZERO,
            layer: None,
            live: None,
            is_watching: false,
        });
        self.fit_at = Some(Instant::now() + SETTLED);
        Ok(())
    }

    /// Also says what is worse than usual.
    fn full_title(&self) -> String {
        let mut title = match self.one_app.title() {
            Some(title) => title.to_owned(),
            None => format!("{} - Fae", self.name),
        };
        let unread = (self.shown.as_ref()).map_or(0, |shown| shown.panel.chat.unread);
        if unread > 0 {
            title = format!("({unread}) {title}");
        }
        if !self.composing.is_empty() {
            title = format!("{} - {title}", self.composing);
        }
        title.push_str(&self.others);
        if !self.can_control {
            title.push_str(" (watching)");
        }
        if self.only_ssh {
            title.push_str(" (over SSH)");
        }
        if !self.full_color {
            title.push_str(" (reduced color)");
        }
        title
    }

    fn show_title(&self) {
        if let Some(shown) = &self.shown {
            shown.window.set_title(&self.full_title());
        }
    }

    fn finish(&mut self, result: Result<(), String>) {
        self.result = Some(result);
        self.share_shortcuts(false);
    }

    /// Gives the desktop the window's size, in units that this computer's own apps use, so
    /// that text is as large as it is in those. Or in pixels, for someone who wants them all.
    fn fit_desktop(&self) {
        let Some(shown) = &self.shown else { return };
        let window = &shown.window;
        let all = logical(window);
        let free = shown.panel.free(all).size();
        let size = (free.x as u16, free.y as u16);
        if self.monitors.are_several() {
            let wanted = (self.monitors).wanted(window, (all - free).into(), &shown.beside);
            self.remote.send(ToServer::Arrange(wanted));
            return;
        }
        let mut percent = 100;
        let (width, height) = match self.choices.size {
            Some(size) => size,
            None if self.choices.all_pixels => {
                let scale = window.scale_factor() as f32;
                percent = (scale * 100.0).round() as u16;
                let pixels = free * scale;
                (pixels.x.round() as u16, pixels.y.round() as u16)
            }
            None => size,
        };
        // Some systems do this to a window that is minimized.
        if width > 0 && height > 0 {
            self.remote.send(ToServer::Resize {
                width,
                height,
                percent,
            });
        }
    }

    fn show_frame(&mut self, frame: Frame) {
        self.set_desktop((frame.width, frame.height));
        if self.full_color != frame.has_full_color() {
            self.full_color = frame.has_full_color();
            self.show_title();
        }
        if let Some(shown) = &mut self.shown {
            if !shown.is_watching && shown.painter.set(&frame) {
                shown.panel.count_dropped();
            }
            shown.live = Some(frame);
            shown.window.request_redraw();
        }
    }

    /// Tells the desktop how many pictures per second the fastest screen here can show.
    fn send_rate(&mut self) {
        self.rate_at = Instant::now() + SCREEN;
        let Some(shown) = &self.shown else {
            return;
        };
        let beside = shown.beside.iter().map(|beside| &beside.window);
        let windows = beside.chain([&shown.window]);
        let rates = windows.filter_map(|window| {
            let rate = window.current_monitor()?.refresh_rate_millihertz()?;
            // Some screens don't know, and say 0.
            u16::try_from((rate + 500) / 1000)
                .ok()
                .filter(|rate| *rate > 0)
        });
        if let Some(rate) = rates.max().filter(|rate| *rate != self.sent_rate) {
            self.sent_rate = rate;
            self.turns.set_rate(rate);
            self.remote.send(ToServer::ScreenRate(rate));
        }
    }

    fn send_layout(&mut self) {
        let layout = self.layout.now();
        if layout == self.sent_layout {
            return;
        }
        match &layout {
            Some(Known::Name(name)) => self.remote.send(ToServer::Layout(name)),
            Some(Known::Keymap(keymap, number)) => {
                let is_there =
                    matches!(&self.sent_layout, Some(Known::Keymap(sent, _)) if sent == keymap);
                if !is_there {
                    self.remote.send(ToServer::Keymap(keymap));
                }
                self.remote.send(ToServer::LayoutInKeymap(*number));
            }
            // The desktop keeps the one it has.
            None => return,
        }
        self.sent_layout = layout;
    }

    fn key(&mut self, event: &KeyEvent) {
        let PhysicalKey::Code(code) = event.physical_key else {
            return;
        };
        let down = event.state == ElementState::Pressed;
        let Some(code) = keys::key(code) else {
            return;
        };
        self.send_layout();
        self.press(Held::Key(code), down);
    }

    /// Does what the shortcuts of the window do, and returns whether this is one. They work
    /// wherever the keyboard is.
    fn is_shortcut(&mut self, event: &KeyEvent) -> bool {
        let PhysicalKey::Code(code) = event.physical_key else {
            return false;
        };
        let Some(code) = keys::key(code) else {
            return false;
        };
        if event.state == ElementState::Released {
            self.down.remove(&code);
            return false;
        }
        self.down.insert(code);
        if self.is_full_screen_shortcut(code) {
            if !event.repeat {
                let shift = [keys::LEFT_SHIFT, keys::RIGHT_SHIFT];
                self.switch_full_screen(shift.iter().any(|key| self.down.contains(key)));
            }
        } else if self.is_settings_shortcut(code) {
            self.open_settings();
        } else if self.is_clipboard_shortcut(code) {
            self.open_clipboard();
        } else if self.is_people_shortcut(code) {
            self.open_people();
        } else {
            return self.is_for_pen(code);
        }
        true
    }

    /// While someone draws over the desktop, it gets all keys but these.
    fn is_for_pen(&mut self, code: u16) -> bool {
        let command: &[u16] = if cfg!(target_os = "macos") {
            &[keys::LEFT_SUPER, keys::RIGHT_SUPER]
        } else {
            &[keys::LEFT_CONTROL, keys::RIGHT_CONTROL]
        };
        let undoes = code == keys::Z && command.iter().any(|key| self.down.contains(key));
        let Some(shown) = &mut self.shown else {
            return false;
        };
        let pen = &mut shown.panel.pen;
        if !pen.is_up() || pen.has_keyboard() {
            return false;
        }
        let is_used = if code == keys::ESCAPE {
            pen.put_down();
            self.show_cursor();
            true
        } else {
            undoes && pen.undo()
        };
        if is_used && let Some(shown) = &mut self.shown {
            shown.panel.change();
            shown.window.request_redraw();
        }
        is_used
    }

    /// Gives the pen what the mouse does, if someone has it. Returns whether they do.
    fn draw(&mut self, act: impl FnOnce(&mut Pen) -> bool) -> bool {
        let Some(shown) = &mut self.shown else {
            return false;
        };
        if !shown.panel.pen.is_up() {
            return false;
        }
        if act(&mut shown.panel.pen) {
            shown.panel.change();
            shown.window.request_redraw();
        }
        true
    }

    /// Control, Command and F on a Mac, as in its own apps. Elsewhere Control, Alt and Enter,
    /// because apps in the desktop use F11 themselves. With Shift, it stays on one monitor.
    fn is_full_screen_shortcut(&self, code: u16) -> bool {
        let last: &[u16] = if cfg!(target_os = "macos") {
            &[keys::F]
        } else {
            &[keys::ENTER, keys::KEYPAD_ENTER]
        };
        self.holds_shortcut_keys() && last.contains(&code)
    }

    /// Many programs open their settings with Control and a comma, so those in the desktop
    /// keep that.
    fn is_settings_shortcut(&self, code: u16) -> bool {
        self.holds_shortcut_keys() && code == keys::COMMA
    }

    /// The key next to it opens the panel, and Tab goes on from there.
    fn is_people_shortcut(&self, code: u16) -> bool {
        self.holds_shortcut_keys() && code == keys::PERIOD
    }

    /// What pastes, with one more key. Without a history, the desktop gets it.
    fn is_clipboard_shortcut(&self, code: u16) -> bool {
        let has_history = |shown: &Shown| shown.panel.strip.state.is_useful() && !shown.is_watching;
        self.holds_shortcut_keys()
            && code == keys::V
            && self.shown.as_ref().is_some_and(has_history)
    }

    fn holds_shortcut_keys(&self) -> bool {
        let holds = |keys: &[u16]| keys.iter().any(|key| self.down.contains(key));
        let command: &[u16] = if cfg!(target_os = "macos") {
            &[keys::LEFT_SUPER, keys::RIGHT_SUPER]
        } else {
            // The right one is often AltGr, which types characters.
            &[keys::LEFT_ALT]
        };
        holds(&[keys::LEFT_CONTROL, keys::RIGHT_CONTROL]) && holds(command)
    }

    fn open_settings(&mut self) {
        self.let_go();
        if let Some(shown) = &mut self.shown {
            shown.panel.open_settings(&shown.window);
            shown.window.request_redraw();
        }
    }

    fn open_clipboard(&mut self) {
        self.let_go();
        if let Some(shown) = &mut self.shown {
            shown.panel.switch_clipboard(&shown.window);
            shown.window.request_redraw();
        }
    }

    #[cfg(target_os = "macos")]
    fn choose(&mut self, choice: menu::Choice) {
        match choice {
            menu::Choice::FullScreen => return self.switch_full_screen(false),
            menu::Choice::OneMonitor => return self.switch_full_screen(true),
            _ => {}
        }
        self.let_go();
        if choice == menu::Choice::People {
            return self.open_people();
        }
        let Some(shown) = &mut self.shown else { return };
        shown.panel.choose(&shown.window, choice);
        shown.window.request_redraw();
    }

    fn open_people(&mut self) {
        self.let_go();
        if let Some(shown) = &mut self.shown {
            shown.panel.call_up(&shown.window);
            shown.window.request_redraw();
        }
    }

    /// Draws everything, and then does what this person has chosen in the settings.
    fn paint(&mut self) {
        let Some(shown) = &mut self.shown else { return };
        let had_pointer = shown.panel.has_pointer();
        let had_pen = shown.panel.pen.is_up();
        let had_unread = shown.unread;
        let scale = shown.window.scale_factor() as f32;
        let all = logical(&shown.window);
        let free = shown.panel.free(all);
        (shown.panel.pen).place(shown.painter.area(), free, scale);
        let taken = shown.panel.recordings.taken(all.x);
        if shown.panel.is_stale()
            && let Some(chat) = &mut shown.chat
        {
            chat.refresh();
        }
        if !shown.panel.is_visible() {
            shown.layer = None;
            shown.panel.rest();
        } else if shown.panel.is_stale() {
            shown.layer = Some(shown.panel.draw(&shown.window));
        }
        let has_moved =
            taken != shown.panel.recordings.taken(all.x) || free != shown.panel.free(all);
        let free = shown.panel.free(all);
        let sides = free.with_min_x(free.left() + taken) * scale;
        let [left, top] = sides.min.to_vec2().into();
        let [width, height] = sides.size().into();
        shown.painter.free = Some([left, top, width, height].map(|side| side.round() as u32));
        if std::mem::take(&mut shown.panel.pen.wants_picture)
            && let Some(picture) = shown.painter.save(shown.panel.pen.board())
        {
            keep_picture(picture, &shown.window);
        }
        let is_watching = shown.panel.recordings.is_watching();
        if shown.is_watching
            && !is_watching
            && let Some(live) = &shown.live
        {
            shown.painter.set(live);
        }
        shown.is_watching = is_watching;
        let layer = shown.layer.as_mut();
        let past =
            (shown.painter.area()).and_then(|area| shown.panel.recordings.overlay(area, scale));
        let tries_again = if let Some((overlay, view)) = past {
            let strokes = overlay.strokes(view);
            shown
                .painter
                .paint_with(&shown.window, &strokes, true, layer)
        } else {
            let pen = Some(&shown.panel.pen);
            shown.painter.paint(&shown.window, pen, layer)
        };
        if tries_again || has_moved || shown.panel.is_stale() {
            shown.window.request_redraw();
        }
        for beside in &shown.beside {
            beside.window.request_redraw();
        }
        if std::mem::replace(&mut shown.free, free) != free {
            self.fit_at = Some(Instant::now());
        }
        for wish in shown.panel.strip.wishes.drain(..) {
            // This only fails if the thread couldn't start, and then there is no history.
            let _ = self.history.send(history::Change::Wish(wish));
        }
        shown.unread = shown.panel.chat.unread;
        let has_read = shown.unread != had_unread;
        let changes_cursor = had_pointer || had_pen != shown.panel.pen.is_up();
        if shown.panel.has_keyboard() {
            // It may just have opened, and then the desktop doesn't hear when these go up.
            self.let_go();
        }
        if changes_cursor {
            self.show_cursor();
        }
        if has_read {
            self.show_title();
        }
        self.follow_choices();
    }

    fn follow_choices(&mut self) {
        let Some(shown) = &mut self.shown else { return };
        let new = shown.panel.choices;
        if new.size != self.choices.size {
            shown.panel.people.stop_fitting(&self.remote);
        }
        let is_full_screen = shown.is_full_screen();
        let old = std::mem::replace(&mut self.choices, new);
        if new.full_screen != old.full_screen && new.full_screen != is_full_screen {
            shown.set_full_screen(new.full_screen);
        }
        if (new.size, new.all_pixels) != (old.size, old.all_pixels) {
            self.fit_desktop();
        }
        if new.one_monitor != old.one_monitor {
            self.spread_now();
        }
        if new.limit != old.limit {
            self.remote.send(ToServer::Limit(new.limit));
        }
        if new.video != old.video {
            self.remote.send(ToServer::Video(new.video));
        }
        if new.less_data != old.less_data {
            self.remote.send(ToServer::LessData(new.less_data));
        }
        if new.is_muted != old.is_muted {
            self.remote.send(ToServer::Listen(!new.is_muted));
        }
        if new.look != old.look {
            self.remote.send(ToServer::PointAs(new.look));
        }
    }

    fn show_cursor(&self) {
        let Some(shown) = &self.shown else { return };
        if shown.panel.has_pointer() {
            return;
        }
        let beside = shown.beside.iter().map(|beside| &beside.window);
        for window in beside.chain([&shown.window]) {
            if shown.panel.pen.is_up() {
                window.set_cursor_visible(true);
                window.set_cursor(CursorIcon::Crosshair);
                continue;
            }
            window.set_cursor_visible(self.cursor.is_some());
            if let Some(cursor) = &self.cursor {
                window.set_cursor(cursor.clone());
            }
        }
    }

    /// In full screen, the desktop gets all of this computer's shortcuts, as if the person
    /// sat in front of it. A single app is just one of the windows here, and gets none.
    fn share_shortcuts(&mut self, are_wanted: bool) {
        let Some(shown) = &mut self.shown else { return };
        let fills_screen = are_wanted && !self.one_app.is_shown() && shown.is_full_screen();
        let beside = shown.beside.iter_mut();
        let beside = beside.map(|beside| (&beside.window, &mut beside.shortcuts));
        let main = (&shown.window, &mut shown.shortcuts);
        let mut all: Vec<_> = beside.chain([main]).collect();
        // One window has to give them back before another can take them.
        all.sort_by_key(|(window, _)| window.has_focus());
        for (window, shortcuts) in all {
            shortcuts.take(window, window.has_focus(), fills_screen);
        }
    }

    /// The same way again leaves full screen, and the other way changes to that. With only one
    /// monitor, both are the same.
    fn switch_full_screen(&mut self, one_monitor: bool) {
        // Another window may have the keyboard after this, and then the desktop doesn't hear when
        // these go up.
        self.let_go();
        let Some(shown) = &mut self.shown else { return };
        let is_same =
            self.choices.one_monitor == one_monitor || !shown.panel.may_use_several(&shown.window);
        let leaves = shown.is_full_screen() && is_same;
        shown.set_full_screen(!leaves);
        for choices in [&mut self.choices, &mut shown.panel.choices] {
            choices.full_screen = !leaves;
            choices.one_monitor = one_monitor;
        }
        // The settings may be open.
        shown.panel.change();
        shown.window.request_redraw();
        self.spread_now();
    }

    fn press(&mut self, what: Held, down: bool) {
        // The desktop repeats keys that are held by itself.
        let changed = if down {
            self.can_control && self.held.insert(what)
        } else {
            self.held.remove(&what)
        };
        if changed {
            self.remote.send(what.message(down));
        }
    }

    /// Without the window's attention, the end of a key press would be missed.
    fn let_go(&mut self) {
        for what in std::mem::take(&mut self.held) {
            self.remote.send(what.message(false));
        }
        for finger in self.fingers.all(false) {
            self.remote.send(finger);
        }
        self.fingers.clear();
    }

    fn touch(&mut self, touch: Touch) {
        let Touch { id, location, .. } = touch;
        let is_new = touch.phase == TouchPhase::Started;
        if let Some(shown) = &mut self.shown {
            shown.panel.touched(&shown.window, location, is_new);
            if shown.panel.is_stale() {
                shown.window.request_redraw();
            }
        }
        let is_only = self.as_mouse.is_none() && self.fingers.is_empty();
        if is_new && is_only && !self.is_for_desktop(location) {
            self.as_mouse = Some(id);
        }
        if self.as_mouse == Some(id) {
            let device_id = touch.device_id;
            self.hear(WindowEvent::CursorMoved {
                device_id,
                position: location,
            });
            let state = match touch.phase {
                TouchPhase::Moved => return,
                TouchPhase::Started => ElementState::Pressed,
                TouchPhase::Ended | TouchPhase::Cancelled => {
                    self.as_mouse = None;
                    ElementState::Released
                }
            };
            return self.hear(WindowEvent::MouseInput {
                device_id,
                state,
                button: MouseButton::Left,
            });
        }
        let place = self.place(location).filter(|_| self.can_control);
        let Some(place) = place.map(|(x, y)| ((x * 256.0) as i32, (y * 256.0) as i32)) else {
            return;
        };
        let message = match touch.phase {
            TouchPhase::Started => self.fingers.start(id, place),
            TouchPhase::Moved => self.fingers.go(id, place),
            TouchPhase::Ended | TouchPhase::Cancelled => self.fingers.end(id),
        };
        if let Some(message) = message {
            self.remote.send(message);
        }
    }

    /// Whether a finger there touches programs in the desktop.
    fn is_for_desktop(&self, place: PhysicalPosition<f64>) -> bool {
        let is_free = |shown: &Shown| {
            !shown.panel.pen.is_up()
                && !shown
                    .panel
                    .is_at(place.to_logical(shown.window.scale_factor()))
        };
        self.can_control && self.shown.as_ref().is_some_and(is_free)
    }

    fn compose(&mut self, event: Ime) {
        let composing = match event {
            Ime::Preedit(text, _) => text,
            Ime::Commit(text) => {
                if self.can_control {
                    self.remote.send(ToServer::Text(&text));
                }
                String::new()
            }
            Ime::Enabled | Ime::Disabled => String::new(),
        };
        if !composing.is_empty() {
            // The input method may keep the end of a key press for itself.
            self.let_go();
        }
        if composing != self.composing {
            self.composing = composing;
            self.show_title();
        }
    }

    /// Puts the input method's list of words near the last click, which is where most people
    /// want to write.
    fn write_here(&self) {
        if let Some(shown) = &self.shown {
            let line = LogicalSize::new(1, 20);
            shown.window.set_ime_cursor_area(self.pointer, line);
        }
    }

    fn point(&self, position: PhysicalPosition<f64>) {
        let Some((x, y)) = self.place(position) else {
            return;
        };
        if self.can_control || !self.others.is_empty() {
            self.remote.send(ToServer::Pointer {
                x: x.floor() as i32,
                y: y.floor() as i32,
            });
        }
    }

    /// Where that is in the desktop, which keeps it inside.
    fn place(&self, position: PhysicalPosition<f64>) -> Option<(f64, f64)> {
        let area = self.shown.as_ref()?.painter.area()?;
        let (x, y) = (
            (position.x - f64::from(area.x)) / f64::from(area.width),
            (position.y - f64::from(area.y)) / f64::from(area.height),
        );
        Some((x * f64::from(self.desktop.0), y * f64::from(self.desktop.1)))
    }

    fn scroll(&mut self, delta: MouseScrollDelta) {
        if !self.can_control {
            return;
        }
        let Some(shown) = &self.shown else { return };
        let (x, y) = match delta {
            MouseScrollDelta::LineDelta(x, y) => (f64::from(x) * 120.0, f64::from(y) * 120.0),
            // As many as in browsers, on any screen: sharp ones have more pixels for the same way.
            MouseScrollDelta::PixelDelta(by) => {
                let by = by.to_logical::<f64>(shown.window.scale_factor());
                (by.x * 3.0, by.y * 3.0)
            }
        };
        let factor = shown.panel.choices.scrolling.factor();
        let (x, y) = (x * factor, y * factor);
        // Here positive means that the content moves right or down. The protocol counts
        // which way the view moves.
        self.scrolled.0 -= x;
        self.scrolled.1 -= y;
        let (x, y) = (self.scrolled.0.trunc(), self.scrolled.1.trunc());
        if (x, y) != (0.0, 0.0) {
            self.scrolled.0 -= x;
            self.scrolled.1 -= y;
            self.remote.send(ToServer::Scroll {
                x: x as i32,
                y: y as i32,
            });
        }
    }

    fn tell_gamepads(&self, change: gamepads::Change) {
        // This only fails if this computer can't have any.
        let _ = self.gamepads.send(change);
    }

    /// Gamepads and 3D mice are for this window only while someone looks at it.
    fn play(&self) {
        let has_focus = (self.shown.as_ref()).is_some_and(|shown| shown.window.has_focus());
        let plays = has_focus && self.can_control;
        self.tell_gamepads(gamepads::Change::Plays(plays));
        self.mouse3d.tell(mouse3d::Change::Plays(plays));
    }

    fn tell_clipboard(&self, change: Change) {
        // This only fails if this computer has no clipboard.
        let _ = self.clipboard.send(change);
    }

    fn tell_history(&self, change: history::Change) {
        // This only fails if the thread couldn't start, and then there is no history.
        let _ = self.history.send(change);
    }

    fn hear_clippings(&self, message: &Received) {
        match history::told(message) {
            // These have to come in order with what is on the clipboard.
            Some((Told::Copied { number, source }, icon)) => {
                self.tell_clipboard(Change::Copied(number, source, icon));
            }
            Some((Told::Pasted { number }, _)) => self.tell_clipboard(Change::Pasted(number)),
            Some((told, data)) => self.tell_history(history::Change::Told(told, data)),
            None => {}
        }
    }

    fn hear_history(&mut self, news: history::News) {
        if let Some(shown) = &mut self.shown {
            shown.panel.hear_history(news);
            shown.window.request_redraw();
        } else {
            self.early_history.push(news);
        }
    }

    /// Says something for a moment.
    fn tell(&mut self, notice: String) {
        if let Some(shown) = &mut self.shown {
            shown.panel.tell(notice);
            shown.window.request_redraw();
        }
    }

    fn has_loaded(&mut self, loaded: Loaded) {
        if matches!(loaded, Loaded::Attached(None)) {
            self.tell("Only images work in the chat so far".into());
        } else if let Some(shown) = &mut self.shown {
            shown.panel.has_loaded(loaded);
            shown.window.request_redraw();
        }
    }

    fn hear_files(&mut self, news: News) {
        match &news {
            News::Printed(file) => browser::open_file(file),
            News::MayUse(may) => self.may_upload = may.send,
            _ => {}
        }
        if let Some(shown) = &mut self.shown {
            shown.panel.hear_files(news);
            shown.window.request_redraw();
        } else {
            self.early_files.push(news);
        }
    }

    /// Follows what someone drags over the window.
    fn drop_file(&mut self, file: Option<PathBuf>, is_dropping: bool) {
        if let Some(shown) = &mut self.shown {
            shown.panel.set_dropping(is_dropping);
            shown.panel.files.upload(file.into_iter().collect());
            shown.window.request_redraw();
        }
    }

    /// Gives the panel what it shows. It may come before there is a window.
    fn show_in_panel(&mut self, event: Event) {
        let Some(shown) = &mut self.shown else {
            self.early.push(event);
            return;
        };
        let wants_attention = tell_panel(&mut shown.panel, event);
        shown.window.request_redraw();
        if wants_attention && !shown.window.has_focus() {
            let how = UserAttentionType::Informational;
            shown.window.request_user_attention(Some(how));
        }
        self.show_title();
    }

    /// A camera sees this, or this person's own.
    fn see(&mut self, person: Option<u64>, picture: ColorImage) {
        if let Some(shown) = &mut self.shown {
            shown.panel.see(person, picture);
            shown.window.request_redraw();
        }
    }

    fn redraw(&self) {
        if let Some(shown) = &self.shown {
            shown.window.request_redraw();
        }
    }

    fn set_people(&mut self, people: &[Person]) {
        let you = people.iter().find(|person| person.is_you);
        self.can_control = you.is_none_or(|you| you.access > Access::Watching);
        if !self.can_control {
            self.held.clear();
            self.fingers.clear();
        }
        self.play();
        let others = people.iter().filter(|person| !person.is_you);
        let others: Vec<&str> = others.map(|person| &*person.name).collect();
        self.others = match others[..] {
            [] => String::new(),
            [one] => format!(" (with {one})"),
            [one, two] => format!(" (with {one} and {two})"),
            _ => format!(" (with {} others)", others.len()),
        };
        self.show_title();
    }

    fn set_cursor(&mut self, events: &ActiveEventLoop, mut cursor: CursorImage) {
        // The system would draw it as large as one that has half as many pixels.
        let scale = self.shown.as_ref().map(|shown| shown.window.scale_factor());
        if let Some(scale) = scale.filter(|scale| *scale > 1.0)
            && self.choices.size.is_none()
            && self.choices.all_pixels
            && !self.monitors.are_several()
            && monitors::counts_units(events)
        {
            cursor = images::shrink_cursor(cursor, scale);
        }
        let (width, height) = (cursor.width, cursor.height);
        let (x, y) = cursor.hotspot;
        // It fails for an empty one, which is hidden.
        let source = CustomCursor::from_rgba(cursor.pixels, width, height, x, y).ok();
        self.cursor = source.map(|source| events.create_custom_cursor(source));
        self.show_cursor();
    }
}

/// One of the system's own, which stays with the window.
/// What all of Fae's windows have.
pub fn attributes(title: &str) -> WindowAttributes {
    let attributes = Window::default_attributes().with_title(title);
    // Desktops know the app by it, for example when they remember what it may do.
    #[cfg(all(unix, not(target_os = "macos")))]
    let attributes = {
        use winit::platform::wayland::WindowAttributesExtWayland;
        attributes.with_name("fae", "fae")
    };
    attributes
}

/// The window's size in the units that apps use.
fn logical(window: &Window) -> egui::Vec2 {
    let size = window.inner_size().to_logical(window.scale_factor());
    egui::vec2(size.width, size.height)
}

fn dialog(window: &Window) -> rfd::AsyncFileDialog {
    rfd::AsyncFileDialog::new().set_parent(window)
}

/// Asks where to keep it, and writes it there.
fn keep_picture(picture: RgbaImage, window: &Window) {
    // macOS wants this on the main thread.
    let choice = dialog(window)
        .set_file_name("Whiteboard.png")
        .add_filter("PNG image", &["png"])
        .save_file();
    std::thread::spawn(move || {
        pollster::block_on(async {
            if let Some(file) = choice.await {
                let mut data = Cursor::new(Vec::new());
                let _ = picture.write_to(&mut data, ImageFormat::Png);
                let _ = file.write(data.get_ref()).await;
            }
        });
    });
}

/// Whether the desktop doesn't get it.
fn is_for_panel(panel: &Panel, event: &WindowEvent) -> bool {
    match event {
        WindowEvent::KeyboardInput { .. } | WindowEvent::Ime(_) => panel.has_keyboard(),
        WindowEvent::MouseWheel { .. } => panel.has_pointer(),
        WindowEvent::CursorMoved { .. } => panel.has_window(),
        _ => false,
    }
}

/// Returns whether that is something to look at.
fn tell_panel(panel: &mut Panel, event: Event) -> bool {
    match event {
        Event::People(people) => panel.set_people(people),
        Event::MayChat(may) => panel.set_may_chat(may),
        Event::Said(said) => return panel.add_said(said),
        Event::Writing(writing) => panel.set_writing(writing),
        Event::Shown(shown) => panel.show_drawings(shown),
        Event::MayUseBoard(may) => panel.set_may_use_board(may),
        Event::Code(code) => panel.show_code(code),
        Event::MayListen(may) => panel.set_may_listen(may),
        Event::WantMicrophone(app) => panel.set_recorder(app),
        Event::WantCamera(app, size) => panel.set_filmer(app, size),
        Event::WantCards(are_wanted) => panel.set_wants_cards(are_wanted),
        Event::CardCall(message) => panel.call_card(message),
        Event::WantKeys(are_wanted) => panel.set_wants_keys(are_wanted),
        Event::KeyCall(message) => panel.call_key(message),
        Event::MayConnect(may) => panel.set_may_connect(may),
        Event::Recording(now) => panel.set_recording(now),
        Event::Board(shown) => panel.show_on_board(shown),
        Event::MayCall(may) => panel.set_may_call(may),
        Event::Callers(callers) => return panel.set_callers(callers),
        _ => {}
    }
    false
}

impl App {
    fn set_desktop(&mut self, size: (u32, u32)) {
        self.desktop = size;
        if let Some(shown) = &mut self.shown {
            shown.panel.set_desktop(size);
        }
    }

    /// Does what is due, and returns when to call this again.
    fn wait(&mut self, events: &ActiveEventLoop) -> Option<Instant> {
        if let Err(reason) = self.spread(events) {
            // One window still shows everything.
            self.choices.one_monitor = true;
            if let Some(shown) = &mut self.shown {
                shown.panel.choices.one_monitor = true;
            }
            self.spread_now();
            self.tell(reason);
        }
        self.place_chat(events);
        if self.fit_at.is_some_and(|time| time <= Instant::now()) {
            self.fit_at = None;
            self.fit_desktop();
        }
        if self.rate_at <= Instant::now() {
            self.send_rate();
        }
        if let Some(frame) = self.turns.due(Instant::now()) {
            self.show_frame(frame);
        }
        let is_held = !self.held.is_empty() || !self.fingers.is_empty();
        if is_held && self.confirm_at <= Instant::now() {
            self.confirm_at = Instant::now() + STILL_DOWN;
            for what in &self.held {
                self.remote.send(what.message(true));
            }
            for finger in self.fingers.all(true) {
                self.remote.send(finger);
            }
        }
        let confirm_at = is_held.then_some(self.confirm_at);
        let (mut draws, mut asks, mut panel_next) = (false, false, None);
        if let Some(shown) = &mut self.shown {
            asks = shown.panel.wait();
            let windows = shown.beside.iter().map(|beside| &beside.window);
            let windows = windows.chain([&shown.window]).filter(|_| self.may_upload);
            shown.drops.allow(windows.map(|window| window.id()));
            draws = shown.panel.is_stale();
            panel_next = shown.panel.next();
            if let Some(chat) = &mut shown.chat {
                chat.wait();
                panel_next = panel_next.into_iter().chain(chat.next()).min();
            }
        }
        if draws {
            self.redraw();
        }
        if asks {
            self.remote.send(ToServer::AskForQuality);
        }
        let next = [
            panel_next,
            self.fit_at,
            confirm_at,
            self.look_at,
            self.turns.next(),
        ];
        next.into_iter().flatten().min()
    }

    fn happen(&mut self, events: &ActiveEventLoop, event: Event) {
        match event {
            Event::Connected {
                title,
                width,
                height,
                size_stays,
                reached,
            } => {
                self.name = title;
                self.is_lost = false;
                self.only_ssh = false;
                self.sent_layout = None;
                self.send_layout();
                self.sent_rate = 0;
                self.send_rate();
                self.tell_history(history::Change::Connected);
                self.tell_clipboard(Change::Connected);
                self.tell_gamepads(gamepads::Change::Connected);
                self.mouse3d.tell(mouse3d::Change::Connected);
                self.play();
                if self.choices.limit > 0 {
                    self.remote.send(ToServer::Limit(self.choices.limit));
                }
                if self.choices.video != VideoRate::default() {
                    self.remote.send(ToServer::Video(self.choices.video));
                }
                if self.choices.less_data {
                    self.remote.send(ToServer::LessData(true));
                }
                if !self.choices.is_muted {
                    self.remote.send(ToServer::Listen(true));
                }
                self.remote.send(ToServer::PointAs(self.choices.look));
                self.set_desktop((width.into(), height.into()));
                self.parts.clear();
                self.spread_now();
                if let Some(shown) = &mut self.shown {
                    shown.panel.pen.start_over();
                    self.show_title();
                    self.fit_at = Some(Instant::now());
                } else if let Err(reason) = self.open(events) {
                    self.finish(Err(reason));
                }
                if let Some(shown) = &mut self.shown {
                    shown.panel.set_size_stays(size_stays);
                    shown.panel.another_device.reached = reached;
                }
            }
            Event::Monitors(parts) => {
                self.parts = parts;
                self.spread_now();
            }
            Event::OnlySsh => {
                self.only_ssh = true;
                self.show_title();
            }
            Event::Asks(text) => self.asks = Some(text),
            Event::Wakes => self.wakes = true,
            Event::Lost => {
                self.is_lost = true;
                self.tell_history(history::Change::Lost);
                if let Some(shown) = &mut self.shown {
                    shown.panel.stop_watching(&shown.window);
                }
                if let Some(shown) = &self.shown {
                    let title = format!("Reconnecting - {}", self.full_title());
                    shown.window.set_title(&title);
                }
            }
            Event::Frame(frame) => {
                if let Some(shown) = &mut self.shown {
                    shown.panel.count(&frame);
                }
                if let Some(frame) = self.turns.take(frame, Instant::now()) {
                    self.show_frame(frame);
                }
            }
            Event::Cursor(cursor) => self.set_cursor(events, cursor),
            Event::People(people) => {
                self.set_people(&people);
                self.show_in_panel(Event::People(people));
            }
            Event::Fit(fit) => {
                let shown = self.shown.as_mut();
                if shown.is_some_and(|shown| shown.panel.set_fit(fit)) {
                    self.fit_desktop();
                }
                self.redraw();
            }
            Event::MayChat(_)
            | Event::Said(_)
            | Event::Writing(_)
            | Event::Shown(_)
            | Event::MayUseBoard(_)
            | Event::Code(_)
            | Event::MayListen(_)
            | Event::WantMicrophone(_)
            | Event::WantCamera(..)
            | Event::WantCards(_)
            | Event::CardCall(_)
            | Event::WantKeys(_)
            | Event::KeyCall(_)
            | Event::MayConnect(_)
            | Event::Recording(_)
            | Event::MayCall(_)
            | Event::Callers(_)
            | Event::Board(_) => self.show_in_panel(event),
            Event::Recordings(message) => {
                if let Some(shown) = &mut self.shown {
                    shown.panel.hear_recordings(&shown.window, message);
                    shown.window.request_redraw();
                }
            }
            // There is nothing to see.
            Event::Shake(shake) => self.tell_gamepads(gamepads::Change::Shake(shake)),
            Event::Filmed(number) => {
                if let Some(shown) = &self.shown {
                    shown.panel.has_filmed(number);
                }
            }
            Event::Seen(person, picture) => self.see(Some(person), picture),
            Event::FaceArrived(number) => {
                if let Some(shown) = &self.shown {
                    shown.panel.call.has_arrived(number);
                }
            }
            Event::WantFace => {
                if let Some(shown) = &self.shown {
                    shown.panel.call.send_whole();
                }
            }
            // Something else has it already.
            Event::Files(_) | Event::Sound(..) | Event::Face(_) | Event::AtDevice(_) => {}
            Event::Clippings(message) => self.hear_clippings(&message),
            Event::Clipboard(message) => self.tell_clipboard(Change::Heard(message)),
            Event::Quality(quality, round_trip) => {
                if let Some(shown) = &mut self.shown {
                    shown
                        .panel
                        .set_quality(quality, round_trip, self.meter.read());
                    shown.window.request_redraw();
                }
            }
            Event::Blocked(reason) => self.tell(reason),
            Event::Problem(problem) => {
                if let Some(shown) = &mut self.shown {
                    shown.panel.set_problem(problem);
                    shown.window.request_redraw();
                }
            }
            Event::Announcement(text) => {
                if let Some(shown) = &mut self.shown {
                    shown.panel.announce(text);
                    shown.window.request_redraw();
                }
            }
            Event::BlockCapture(is_on) => {
                self.blocks_capture = is_on;
                let blocked = self.shown.as_ref().map(|shown| {
                    let beside = shown.beside.iter().map(|beside| &beside.window);
                    let chat = shown.chat.iter().map(|chat| &chat.window);
                    let mut windows = beside.chain(chat).chain([&shown.window]);
                    windows.try_for_each(|window| capture::block(window, is_on))
                });
                if let Some(Err(reason)) = blocked {
                    self.finish(Err(reason));
                }
            }
            Event::App(app) => {
                if let Some(shown) = &mut self.shown {
                    shown.panel.is_one_app = true;
                    let all = logical(&shown.window);
                    let taken = all - shown.panel.free(all).size();
                    let size = self.one_app.hear(&app, &shown.window, taken.into());
                    self.show_title();
                    if let Some(size) = size {
                        self.hear(WindowEvent::Resized(size));
                    }
                }
            }
            Event::Ended(reason) => self.finish(if self.one_app.is_over() {
                Ok(())
            } else {
                Err(reason)
            }),
        }
    }

    /// The person closes the window.
    fn close(&mut self) {
        let is_owner = (self.shown.as_ref()).is_some_and(|shown| shown.panel.people.is_owner());
        let stays = is_owner && !self.is_lost && self.one_app.close(&self.remote);
        if !stays {
            self.finish(Ok(()));
        }
    }

    fn hear(&mut self, event: WindowEvent) {
        match &event {
            WindowEvent::KeyboardInput {
                event,
                is_synthetic: false,
                ..
            } if self.is_shortcut(event) => return,
            WindowEvent::Focused(_) => self.down.clear(),
            // Keys that were down before this window had the keyboard. Someone may keep holding
            // them after a shortcut has opened a window on another monitor.
            WindowEvent::KeyboardInput {
                event,
                is_synthetic: true,
                ..
            } => {
                if let PhysicalKey::Code(code) = event.physical_key
                    && event.state == ElementState::Pressed
                {
                    self.down.extend(keys::key(code));
                }
            }
            WindowEvent::Touch(touch) => return self.touch(*touch),
            // Some systems also move the mouse to where a finger is.
            WindowEvent::CursorMoved { .. } if !self.fingers.is_empty() => return,
            _ => {}
        }
        if let Some(shown) = &mut self.shown {
            let had_pointer = shown.panel.has_pointer();
            shown.panel.hear(&shown.window, &event);
            if shown.panel.is_stale() {
                shown.window.request_redraw();
            }
            if had_pointer != shown.panel.has_pointer() {
                self.show_cursor();
            }
        }
        if (self.shown.as_ref()).is_some_and(|shown| is_for_panel(&shown.panel, &event)) {
            return;
        }
        match event {
            WindowEvent::CloseRequested => self.close(),
            WindowEvent::Destroyed => self.finish(Ok(())),
            WindowEvent::Resized(size) => {
                if let Some(shown) = &mut self.shown {
                    shown.painter.resize(size);
                    shown.window.request_redraw();
                    // The system has its own ways into full screen and out of it.
                    let is_full_screen = shown.is_full_screen();
                    self.choices.full_screen = is_full_screen;
                    shown.panel.choices.full_screen = is_full_screen;
                    self.fit_at = Some(Instant::now() + SETTLED);
                    shown.panel.people.stop_fitting(&self.remote);
                    self.share_shortcuts(true);
                    // It may have begun or ended to fill the screen.
                    self.spread_now();
                }
            }
            WindowEvent::RedrawRequested => self.paint(),
            WindowEvent::HoveredFile(_) => self.drop_file(None, true),
            WindowEvent::HoveredFileCancelled => self.drop_file(None, false),
            WindowEvent::DroppedFile(file) => self.drop_file(Some(file), false),
            WindowEvent::Focused(has_focus) => {
                self.share_shortcuts(true);
                self.play();
                if has_focus {
                    self.tell_clipboard(Change::Returned);
                } else {
                    self.let_go();
                }
            }
            WindowEvent::KeyboardInput {
                event,
                is_synthetic: false,
                ..
            } => self.key(&event),
            WindowEvent::CursorMoved { position, .. } => {
                self.pointer = position;
                let place = [position.x as f32, position.y as f32];
                if !self.draw(|pen| pen.moved(place)) {
                    self.point(position);
                }
            }
            WindowEvent::Ime(event) => self.compose(event),
            WindowEvent::MouseInput { state, button, .. } => {
                // What starts there isn't for the desktop, but what ends there is.
                let is_on_panel =
                    (self.shown.as_ref()).is_some_and(|shown| shown.panel.has_pointer());
                let down = state == ElementState::Pressed && !is_on_panel;
                let place = [self.pointer.x as f32, self.pointer.y as f32];
                let is_drawn = self.draw(|pen| {
                    match (button, down) {
                        (MouseButton::Left, true) => pen.press(place),
                        (MouseButton::Left, false) => pen.release(),
                        _ => {}
                    }
                    true
                });
                let down = down && !is_drawn;
                self.press(Held::Button(keys::button(button)), down);
                self.write_here();
            }
            WindowEvent::MouseWheel { delta, .. } => {
                let steps = match delta {
                    MouseScrollDelta::LineDelta(_, y) => y,
                    MouseScrollDelta::PixelDelta(by) => by.y as f32 / 15.0,
                };
                let turns = |pen: &mut Pen| {
                    pen.turn(steps);
                    true
                };
                if !self.draw(turns) {
                    self.scroll(delta);
                }
            }
            _ => {}
        }
    }
}
