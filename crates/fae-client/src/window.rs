//! The window that shows a desktop.

use crate::Options;
use crate::capture;
use crate::clipboard::{self, Change};
use crate::keys;
use crate::layout::{Known, Layout};
use crate::overlay::Overlay;
use crate::panel::{Choices, Panel};
use crate::picture::Painter;
use crate::session::{self, CursorImage, Event, Remote, Route};
use crate::shortcuts::Shortcuts;
use egui_winit::accesskit_winit;
use fae_protocol::{Access, Person, STILL_DOWN, ToServer};
use std::collections::HashSet;
use std::sync::Arc;
use std::sync::mpsc::Sender;
use std::time::{Duration, Instant};
use winit::application::ApplicationHandler;
use winit::dpi::{LogicalSize, PhysicalPosition};
use winit::event::{ElementState, Ime, KeyEvent, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
use winit::keyboard::PhysicalKey;
use winit::window::{CustomCursor, Fullscreen, Window, WindowId};

/// Shows the desktop that `route` leads to, until the person closes the window or the
/// session ends. Must be called on the program's main thread.
pub fn show(route: impl Route + Send + 'static, options: Options) -> Result<(), String> {
    let events = EventLoop::with_user_event()
        .build()
        .map_err(|reason| format!("Can't open a window: {reason}"))?;
    let proxy = events.create_proxy();
    let for_reader = events.create_proxy();
    let session = session::start(route, move |event| {
        // This only fails after the window has closed.
        let _ = proxy.send_event(Happened::Session(event));
    })
    .map_err(|reason| format!("Can't start a session: {reason}"))?;
    let mut app = App {
        remote: session.remote.clone(),
        clipboard: clipboard::start(session.remote.clone()),
        notice: None,
        proxy: for_reader,
        choices: Choices {
            limit: options.limit.unwrap_or(0),
            less_data: options.less_data,
            ..Choices::default()
        },
        can_resize: true,
        cursor: None,
        only_ssh: false,
        full_color: true,
        layout: Layout::watch(events.owned_display_handle()),
        sent_layout: None,
        shown: None,
        title: String::new(),
        others: String::new(),
        asking: HashSet::new(),
        overlay: Overlay::default(),
        can_control: true,
        composing: String::new(),
        fit_at: None,
        desktop: (0, 0),
        held: HashSet::new(),
        confirm_at: Instant::now(),
        scrolled: (0.0, 0.0),
        pointer: PhysicalPosition::default(),
        blocks_capture: false,
        result: Ok(()),
    };
    let ran = events.run_app(&mut app);
    session.leave();
    ran.map_err(|reason| format!("The window failed: {reason}"))?;
    app.result
}

/// How long the window must keep its size before the desktop gets it. While someone drags
/// an edge, the picture is only scaled.
const SETTLED: Duration = Duration::from_millis(150);

/// How long the title says what isn't allowed.
const NOTICE: Duration = Duration::from_secs(6);

/// What can happen apart from the window's own events.
enum Happened {
    Session(Event),
    Reader(accesskit_winit::Event),
}

impl From<accesskit_winit::Event> for Happened {
    fn from(event: accesskit_winit::Event) -> Self {
        Self::Reader(event)
    }
}

struct App {
    remote: Remote,
    clipboard: Sender<Change>,
    /// What isn't allowed, and until when to show it.
    notice: Option<(String, Instant)>,
    /// For a screen reader.
    proxy: EventLoopProxy<Happened>,
    /// What this person has chosen in the settings, or when starting this.
    choices: Choices,
    can_resize: bool,
    /// What the desktop's cursor looks like. None if it is hidden.
    cursor: Option<CustomCursor>,
    layout: Layout,
    /// The keyboard layout that the desktop knows about.
    sent_layout: Option<Known>,
    /// The window opens once there is a desktop to show.
    shown: Option<Shown>,
    title: String,
    /// Who else is connected, for the title.
    others: String,
    /// The numbers of those who ask for control, if this person can give it.
    asking: HashSet<u64>,
    overlay: Overlay,
    /// Otherwise this person can only watch. The desktop makes sure of it.
    can_control: bool,
    /// What someone is writing with an input method, until it is done.
    composing: String,
    only_ssh: bool,
    /// Whether the last picture had a color for each pixel.
    full_color: bool,
    /// When to give the desktop the window's size.
    fit_at: Option<Instant>,
    /// The desktop's size in pixels.
    desktop: (u32, u32),
    /// The keys and mouse buttons that are down.
    held: HashSet<Held>,
    /// When to tell the desktop again that they are.
    confirm_at: Instant,
    /// Scrolling that is too small to send yet.
    scrolled: (f64, f64),
    /// Where the pointer is in the window.
    pointer: PhysicalPosition<f64>,
    /// Whether other programs may not capture the window.
    blocks_capture: bool,
    result: Result<(), String>,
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
}

impl Shown {
    fn is_full_screen(&self) -> bool {
        self.window.fullscreen().is_some()
    }
}

impl App {
    fn open(&mut self, events: &ActiveEventLoop) -> Result<(), String> {
        let mut size: LogicalSize<f64> = self.desktop.into();
        let monitor = events
            .primary_monitor()
            .or_else(|| events.available_monitors().next());
        // The desktop's own size, unless this screen is smaller.
        if let Some(monitor) = monitor {
            let screen = monitor.size().to_logical::<f64>(monitor.scale_factor());
            if screen.width > 0.0 && screen.height > 0.0 {
                size.width = size.width.min(screen.width * 0.9);
                size.height = size.height.min(screen.height * 0.85);
            }
        }
        let options = Window::default_attributes()
            .with_title(self.full_title())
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
        let mut panel = Panel::new(events, &display, &window, proxy, self.choices);
        panel.can_resize = self.can_resize;
        let painter = Painter::new(Arc::clone(&window), display)?;
        window.set_visible(true);
        self.shown = Some(Shown {
            shortcuts: Shortcuts::default(),
            window,
            painter,
            panel,
        });
        self.fit_at = Some(Instant::now() + SETTLED);
        Ok(())
    }

    /// Also says what is worse than usual.
    fn full_title(&self) -> String {
        if let Some((notice, _)) = &self.notice {
            return format!("{notice} - {}", self.title);
        }
        let mut title = self.title.clone();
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

    fn finish(&mut self, events: &ActiveEventLoop, result: Result<(), String>) {
        self.result = result;
        self.share_shortcuts(false);
        events.exit();
    }

    /// Gives the desktop the window's size, in units that this computer's own apps use, so
    /// that text is as large as it is in those.
    fn fit_desktop(&self) {
        let Some(shown) = &self.shown else { return };
        let window = &shown.window;
        let size: LogicalSize<u16> = window.inner_size().to_logical(window.scale_factor());
        let (width, height) = self.choices.size.unwrap_or(size.into());
        // Some systems do this to a window that is minimized.
        if width > 0 && height > 0 {
            self.remote.send(ToServer::Resize { width, height });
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
        if down && self.is_settings_shortcut(code) {
            self.open_settings();
            return;
        }
        if down && self.is_full_screen_shortcut(code) {
            if !event.repeat {
                self.switch_full_screen();
            }
            return;
        }
        self.send_layout();
        self.press(Held::Key(code), down);
    }

    /// Control, Command and F on a Mac, as in its own apps. Elsewhere Control, Alt and Enter,
    /// because apps in the desktop use F11 themselves.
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

    fn holds_shortcut_keys(&self) -> bool {
        let holds = |keys: &[u16]| keys.iter().any(|key| self.held.contains(&Held::Key(*key)));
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
            shown.panel.open(&shown.window);
            shown.window.request_redraw();
        }
    }

    /// Draws everything, and then does what this person has chosen in the settings.
    fn paint(&mut self) {
        let Some(shown) = &mut self.shown else { return };
        let had_pointer = shown.panel.has_pointer();
        let layer = shown
            .panel
            .is_visible()
            .then(|| shown.panel.draw(&shown.window));
        if shown.painter.paint(&shown.window, &self.overlay, layer) {
            shown.window.request_redraw();
        }
        let is_open = shown.panel.is_open;
        if is_open {
            // It may just have opened, and then the desktop doesn't hear when these go up.
            self.let_go();
        } else if had_pointer {
            self.show_cursor();
        }
        self.follow_choices();
    }

    fn follow_choices(&mut self) {
        let Some(shown) = &self.shown else { return };
        let old = std::mem::replace(&mut self.choices, shown.panel.choices);
        let new = self.choices;
        if new.size != old.size {
            self.fit_desktop();
        }
        if new.full_screen != old.full_screen && new.full_screen != shown.is_full_screen() {
            self.switch_full_screen();
        }
        if new.limit != old.limit {
            self.remote.send(ToServer::Limit(new.limit));
        }
        if new.less_data != old.less_data {
            self.remote.send(ToServer::LessData(new.less_data));
        }
    }

    fn show_cursor(&self) {
        let Some(shown) = &self.shown else { return };
        if shown.panel.has_pointer() {
            return;
        }
        shown.window.set_cursor_visible(self.cursor.is_some());
        if let Some(cursor) = &self.cursor {
            shown.window.set_cursor(cursor.clone());
        }
    }

    /// In full screen, the desktop gets all of this computer's shortcuts, as if the person
    /// sat in front of it.
    fn share_shortcuts(&mut self, has_focus: bool) {
        if let Some(shown) = &mut self.shown {
            let wanted = has_focus && shown.is_full_screen();
            shown.shortcuts.take(&shown.window, wanted);
        }
    }

    fn switch_full_screen(&self) {
        let Some(shown) = &self.shown else { return };
        let wanted = (!shown.is_full_screen()).then_some(Fullscreen::Borderless(None));
        shown.window.set_fullscreen(wanted);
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
        let area = self.shown.as_ref().and_then(|shown| shown.painter.area());
        let Some(area) = area.filter(|_| self.can_control || !self.others.is_empty()) else {
            return;
        };
        let (x, y) = (
            (position.x - f64::from(area.x)) / f64::from(area.width),
            (position.y - f64::from(area.y)) / f64::from(area.height),
        );
        // The desktop keeps the pointer inside.
        self.remote.send(ToServer::Pointer {
            x: (x * f64::from(self.desktop.0)).floor() as i32,
            y: (y * f64::from(self.desktop.1)).floor() as i32,
        });
    }

    fn scroll(&mut self, delta: MouseScrollDelta) {
        if !self.can_control {
            return;
        }
        let (x, y) = match delta {
            MouseScrollDelta::LineDelta(x, y) => (f64::from(x) * 120.0, f64::from(y) * 120.0),
            // A step of a wheel is about 15 pixels.
            MouseScrollDelta::PixelDelta(by) => (by.x * 8.0, by.y * 8.0),
        };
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

    fn tell_clipboard(&self, change: Change) {
        // This only fails if this computer has no clipboard.
        let _ = self.clipboard.send(change);
    }

    /// Says something for a moment.
    fn tell(&mut self, notice: String) {
        self.notice = Some((notice, Instant::now() + NOTICE));
        self.show_title();
    }

    fn redraw(&self) {
        if let Some(shown) = &self.shown {
            shown.window.request_redraw();
        }
    }

    fn set_people(&mut self, people: &[Person]) {
        let you = people.iter().find(|person| person.is_you);
        self.can_control = you.is_none_or(|you| you.access > Access::Watching);
        let is_owner = you.is_some_and(|you| you.access == Access::Owner);
        // Guests don't decide how large the owner's windows are. The desktop makes sure of it.
        let has_owner = people.iter().any(|person| person.access == Access::Owner);
        self.can_resize = is_owner || (self.can_control && !has_owner);
        if let Some(shown) = &mut self.shown {
            shown.panel.can_resize = self.can_resize;
        }
        let asking = people
            .iter()
            .filter(|person| is_owner && person.asks_for_control);
        let new = asking
            .clone()
            .find(|person| !self.asking.contains(&person.number));
        if let Some(person) = new {
            self.tell(format!("{} is requesting control", person.name));
        }
        self.asking = asking.map(|person| person.number).collect();
        self.overlay.keep(people);
        if !self.can_control {
            self.held.clear();
        }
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

    fn set_cursor(&mut self, events: &ActiveEventLoop, cursor: CursorImage) {
        let (width, height) = (cursor.width, cursor.height);
        let (x, y) = cursor.hotspot;
        // It fails for an empty one, which is hidden.
        let source = CustomCursor::from_rgba(cursor.pixels, width, height, x, y).ok();
        self.cursor = source.map(|source| events.create_custom_cursor(source));
        self.show_cursor();
    }
}

impl ApplicationHandler<Happened> for App {
    fn resumed(&mut self, _: &ActiveEventLoop) {}

    fn about_to_wait(&mut self, events: &ActiveEventLoop) {
        if self.fit_at.is_some_and(|time| time <= Instant::now()) {
            self.fit_at = None;
            self.fit_desktop();
        }
        if !self.held.is_empty() && self.confirm_at <= Instant::now() {
            self.confirm_at = Instant::now() + STILL_DOWN;
            for what in &self.held {
                self.remote.send(what.message(true));
            }
        }
        if self
            .notice
            .as_ref()
            .is_some_and(|(_, until)| *until <= Instant::now())
        {
            self.notice = None;
            self.show_title();
        }
        let confirm_at = (!self.held.is_empty()).then_some(self.confirm_at);
        let notice_until = self.notice.as_ref().map(|(_, until)| *until);
        if self.overlay.fade() {
            self.redraw();
        }
        let (mut draws, mut asks, mut panel_next) = (false, false, None);
        if let Some(shown) = &mut self.shown {
            (draws, asks) = shown.panel.wait();
            panel_next = shown.panel.next();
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
            notice_until,
            self.overlay.next_fade(),
        ];
        let next = next.into_iter().flatten().min();
        events.set_control_flow(next.map_or(ControlFlow::Wait, ControlFlow::WaitUntil));
    }

    fn user_event(&mut self, events: &ActiveEventLoop, event: Happened) {
        let event = match event {
            Happened::Session(event) => event,
            Happened::Reader(event) => {
                if let Some(shown) = &mut self.shown {
                    shown.panel.read(event.window_event);
                    shown.window.request_redraw();
                }
                return;
            }
        };
        match event {
            Event::Connected {
                title,
                width,
                height,
            } => {
                self.title = format!("{title} - Fae");
                self.only_ssh = false;
                self.sent_layout = None;
                self.send_layout();
                self.tell_clipboard(Change::Connected);
                if self.choices.limit > 0 {
                    self.remote.send(ToServer::Limit(self.choices.limit));
                }
                if self.choices.less_data {
                    self.remote.send(ToServer::LessData(true));
                }
                self.desktop = (width.into(), height.into());
                if let Some(shown) = &self.shown {
                    shown.window.set_title(&self.full_title());
                    self.fit_at = Some(Instant::now());
                } else if let Err(reason) = self.open(events) {
                    self.finish(events, Err(reason));
                }
            }
            Event::OnlySsh => {
                self.only_ssh = true;
                self.show_title();
            }
            Event::Lost => {
                if let Some(shown) = &self.shown {
                    let title = format!("Reconnecting - {}", self.full_title());
                    shown.window.set_title(&title);
                }
            }
            Event::Frame(frame) => {
                self.desktop = (frame.width, frame.height);
                if self.full_color != frame.full_color {
                    self.full_color = frame.full_color;
                    self.show_title();
                }
                if let Some(shown) = &mut self.shown {
                    shown.panel.full_color = frame.full_color;
                    shown.panel.count(frame.bytes);
                    shown.painter.set(&frame);
                    shown.window.request_redraw();
                }
            }
            Event::Cursor(cursor) => self.set_cursor(events, cursor),
            Event::People(people) => self.set_people(&people),
            Event::Copied(text) => self.tell_clipboard(Change::Copied(text)),
            Event::ClipboardWanted => self.tell_clipboard(Change::Wanted),
            Event::Shown(shown) => {
                self.overlay.add(shown);
                self.redraw();
            }
            Event::Quality(quality) => {
                if let Some(shown) = &mut self.shown {
                    shown.panel.set_quality(quality);
                    shown.window.request_redraw();
                }
            }
            Event::Blocked(reason) => self.tell(reason),
            Event::BlockCapture(is_on) => {
                self.blocks_capture = is_on;
                let blocked = self
                    .shown
                    .as_ref()
                    .map(|shown| capture::block(&shown.window, is_on));
                if let Some(Err(reason)) = blocked {
                    self.finish(events, Err(reason));
                }
            }
            Event::Ended(reason) => self.finish(events, Err(reason)),
        }
    }

    fn window_event(&mut self, events: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        if let Some(shown) = &mut self.shown {
            let had_pointer = shown.panel.has_pointer();
            if shown.panel.hear(&shown.window, &event) {
                shown.window.request_redraw();
            }
            if had_pointer != shown.panel.has_pointer() {
                self.show_cursor();
            }
        }
        if self.shown.as_ref().is_some_and(|shown| shown.panel.is_open) {
            // The desktop gets nothing until it closes.
            if matches!(
                event,
                WindowEvent::KeyboardInput { .. }
                    | WindowEvent::CursorMoved { .. }
                    | WindowEvent::Ime(_)
                    | WindowEvent::MouseInput { .. }
                    | WindowEvent::MouseWheel { .. }
            ) {
                return;
            }
        }
        match event {
            WindowEvent::CloseRequested | WindowEvent::Destroyed => self.finish(events, Ok(())),
            WindowEvent::Resized(size) => {
                if let Some(shown) = &mut self.shown {
                    shown.painter.resize(size);
                    shown.window.request_redraw();
                    self.fit_at = Some(Instant::now() + SETTLED);
                    let has_focus = shown.window.has_focus();
                    self.share_shortcuts(has_focus);
                }
            }
            WindowEvent::RedrawRequested => self.paint(),
            WindowEvent::Focused(has_focus) => {
                self.share_shortcuts(has_focus);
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
                self.point(position);
            }
            WindowEvent::Ime(event) => self.compose(event),
            WindowEvent::MouseInput { state, button, .. } => {
                // What starts on the button isn't for the desktop.
                let is_on_panel =
                    (self.shown.as_ref()).is_some_and(|shown| shown.panel.has_pointer());
                let down = state == ElementState::Pressed && !is_on_panel;
                self.press(Held::Button(keys::button(button)), down);
                self.write_here();
            }
            WindowEvent::MouseWheel { delta, .. } => self.scroll(delta),
            _ => {}
        }
    }
}
