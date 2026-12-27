//! Shows one app without a desktop around it. Its main window fills the picture, which people see
//! in a window of their own computer. Dialogs are in front of it.
//!
//! This is what X calls a window manager. It has only what a single app needs.

mod about;
mod title_bar;

use super::Size;
use super::monitors::Need;
use super::viewers::Viewers;
use super::x_display::XDisplay;
use about::{About, Atoms, Role};
pub use about::{as_png, best_icon};
use calloop::channel;
use std::error::Error;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use title_bar::{BORDER, HEIGHT, TitleBar};
use x11rb::connection::Connection;
use x11rb::errors::ReplyError;
use x11rb::protocol::xproto::{
    Allow, AtomEnum, ButtonIndex, ButtonPressEvent, CONFIGURE_NOTIFY_EVENT,
    ChangeWindowAttributesAux, ClientMessageEvent, ConfigureNotifyEvent, ConfigureRequestEvent,
    ConfigureWindowAux, ConnectionExt as _, EventMask, GrabMode, InputFocus, ModMask,
    MotionNotifyEvent, PropMode, SetMode, StackMode, Window,
};
use x11rb::protocol::{ErrorKind, Event};
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as _;
use x11rb::{CURRENT_TIME, NONE};

type Result<T> = std::result::Result<T, Box<dyn Error>>;

/// What is around an app that can't be as large as the picture.
const BACKGROUND: u32 = 0x2a_2a2e;

/// Where something is in the picture, and its size.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
struct Area {
    x: i32,
    y: i32,
    width: u16,
    height: u16,
}

/// What the rest of Fae knows about the app's windows.
pub struct Windows {
    connection: Arc<RustConnection>,
    /// Where they get messages.
    inbox: Window,
    close: u32,
    are_open: Arc<AtomicBool>,
}

impl Windows {
    /// Must be called before the app starts.
    pub fn manage(
        name: String,
        display: &XDisplay,
        viewers: Viewers,
        ask: channel::Sender<Need>,
    ) -> Result<Self> {
        let connection = Arc::new(display.connect()?);
        let root = connection.setup().roots[0].root;
        let atoms = Atoms::new(&*connection)?.reply()?;
        let are_open = Arc::<AtomicBool>::default();
        let inbox = introduce(&connection, root, &atoms)?;
        let mut manager = Manager {
            name,
            connection: Arc::clone(&connection),
            root,
            atoms,
            title_bar: TitleBar::new(&connection, root)?,
            viewers,
            ask,
            all: Vec::new(),
            focus: NONE,
            drag: None,
            size: Area::default(),
            has_shown: false,
            are_open: Arc::clone(&are_open),
        };
        manager.see_size()?;
        std::thread::Builder::new()
            .name("windows".into())
            .spawn(move || manager.run())?;
        Ok(Self {
            connection,
            inbox,
            close: atoms.FAE_CLOSE,
            are_open,
        })
    }

    pub fn are_open(&self) -> bool {
        self.are_open.load(Ordering::Relaxed)
    }

    /// Closes the one in front, as the button in its title bar would. The app may ask something
    /// before.
    pub fn close(&self) {
        let message = ClientMessageEvent::new(32, self.inbox, self.close, [0; 5]);
        // This only fails if Xwayland has ended.
        let _ = (self.connection)
            .send_event(false, self.inbox, EventMask::NO_EVENT, message)
            .and_then(|_| self.connection.flush());
    }
}

/// Becomes the window manager, and says so. Returns the window that stands for it.
fn introduce(connection: &RustConnection, root: Window, atoms: &Atoms) -> Result<Window> {
    let events = EventMask::SUBSTRUCTURE_REDIRECT
        | EventMask::SUBSTRUCTURE_NOTIFY
        | EventMask::STRUCTURE_NOTIFY;
    let cursors = x11rb::resource_manager::new_from_default(connection)?;
    let cursors = x11rb::cursor::Handle::new(connection, 0, &cursors)?.reply()?;
    let attributes = ChangeWindowAttributesAux::new()
        .event_mask(events)
        .cursor(cursors.load_cursor(connection, "left_ptr")?)
        .background_pixel(BACKGROUND);
    connection
        .change_window_attributes(root, &attributes)?
        .check()?;
    connection.clear_area(false, root, 0, 0, 0, 0)?;

    let window = connection.generate_id()?;
    connection.create_window(
        0,
        window,
        root,
        -1,
        -1,
        1,
        1,
        0,
        x11rb::protocol::xproto::WindowClass::INPUT_ONLY,
        0,
        &Default::default(),
    )?;
    for place in [root, window] {
        let check = atoms._NET_SUPPORTING_WM_CHECK;
        connection.change_property32(
            PropMode::REPLACE,
            place,
            check,
            AtomEnum::WINDOW,
            &[window],
        )?;
    }
    connection.change_property8(
        PropMode::REPLACE,
        window,
        atoms._NET_WM_NAME,
        atoms.UTF8_STRING,
        b"Fae",
    )?;
    let known = atoms.supported();
    connection.change_property32(
        PropMode::REPLACE,
        root,
        atoms._NET_SUPPORTED,
        AtomEnum::ATOM,
        &known,
    )?;
    for (name, value) in [
        (atoms._NET_NUMBER_OF_DESKTOPS, 1),
        (atoms._NET_CURRENT_DESKTOP, 0),
    ] {
        connection.change_property32(
            PropMode::REPLACE,
            root,
            name,
            AtomEnum::CARDINAL,
            &[value],
        )?;
    }
    connection.flush()?;
    Ok(window)
}

/// A window of the app.
struct Shown {
    window: Window,
    about: About,
    is_main: bool,
    /// What its title bar is on, if it has one.
    frame: Option<Window>,
    /// Without the title bar.
    area: Area,
    is_full_screen: bool,
}

impl Shown {
    /// What to move and to put in front of others.
    fn outside(&self) -> Window {
        self.frame.unwrap_or(self.window)
    }

    fn border(&self) -> (u16, u16) {
        match self.frame {
            Some(_) => (BORDER, HEIGHT),
            None => (0, 0),
        }
    }

    fn center(&mut self, screen: Area) {
        let whole = self.whole();
        self.area.x += (i32::from(screen.width) - i32::from(whole.width)) / 2 - whole.x;
        self.area.y += (i32::from(screen.height) - i32::from(whole.height)) / 2 - whole.y;
    }

    fn whole(&self) -> Area {
        let (side, top) = self.border();
        Area {
            x: self.area.x - i32::from(side),
            y: self.area.y - i32::from(top),
            width: self.area.width + 2 * side,
            height: self.area.height + top + side,
        }
    }
}

/// Someone moves a dialog, or changes its size.
struct Drag {
    window: Window,
    /// Where the pointer and the window were.
    from: (i32, i32),
    area: Area,
    /// Which edges follow the pointer: -1 for left or top, and 1 for right or bottom. Without any,
    /// all of the window does.
    edges: (i32, i32),
}

/// Whether this only failed because a window has disappeared, which can happen at any time.
fn has_gone(reason: &(dyn Error + 'static)) -> bool {
    matches!(
        reason.downcast_ref(),
        Some(ReplyError::X11Error(error))
            if matches!(error.error_kind, ErrorKind::Window | ErrorKind::Drawable)
    )
}

struct Manager {
    /// What the app is called, for windows without a title.
    name: String,
    connection: Arc<RustConnection>,
    root: Window,
    atoms: Atoms,
    title_bar: TitleBar,
    viewers: Viewers,
    ask: channel::Sender<Need>,
    /// The last one is in front.
    all: Vec<Shown>,
    /// The window that gets the keys, or none.
    focus: Window,
    drag: Option<Drag>,
    /// The whole picture.
    size: Area,
    /// Whether the app has had a main window yet.
    has_shown: bool,
    are_open: Arc<AtomicBool>,
}

impl Manager {
    fn run(&mut self) {
        // It fails when Xwayland ends.
        while let Ok(event) = self.connection.wait_for_event() {
            if let Err(reason) = self.handle(&event)
                && !has_gone(&*reason)
            {
                log!("A window of the app is not as it should be: {reason}");
            }
            if self.connection.flush().is_err() {
                return;
            }
        }
    }

    fn handle(&mut self, event: &Event) -> Result<()> {
        match event {
            Event::MapRequest(event) => self.show(event.window)?,
            Event::ConfigureRequest(event) => self.arrange(event)?,
            Event::ConfigureNotify(event) if event.window == self.root => {
                self.see_size()?;
                for index in 0..self.all.len() {
                    self.place(index)?;
                }
            }
            // It comes twice, but only this one is about the window itself. Apps also send one that
            // looks like it to say that they don't want to show the window any more.
            Event::UnmapNotify(event)
                if event.event == event.window || event.response_type & 0x80 != 0 =>
            {
                self.forget(event.window, true)?;
            }
            Event::DestroyNotify(event) => self.forget(event.window, false)?,
            Event::PropertyNotify(event) => self.look_again(event.window, event.atom)?,
            Event::ClientMessage(event) => self.answer(event)?,
            Event::ButtonPress(event) => self.press(event)?,
            Event::MotionNotify(event) => self.move_pointer(event)?,
            Event::LeaveNotify(event) => {
                if let Some(shown) = self.framed(event.event) {
                    let (index, _) = shown;
                    self.paint(index, false)?;
                }
            }
            Event::ButtonRelease(_) => {
                if self.drag.take().is_some() {
                    self.connection.ungrab_pointer(CURRENT_TIME)?;
                }
            }
            Event::Expose(event) if event.count == 0 => {
                if let Some((index, _)) = self.framed(event.window) {
                    self.paint(index, false)?;
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn find(&self, window: Window) -> Option<usize> {
        self.all.iter().position(|shown| shown.window == window)
    }

    fn framed(&self, frame: Window) -> Option<(usize, &Shown)> {
        let mut all = self.all.iter().enumerate();
        all.find(|(_, shown)| shown.frame == Some(frame))
    }

    fn see_size(&mut self) -> Result<()> {
        let size = self.connection.get_geometry(self.root)?.reply()?;
        self.size = Area {
            x: 0,
            y: 0,
            width: size.width,
            height: size.height,
        };
        let atoms = &self.atoms;
        let (width, height) = (size.width.into(), size.height.into());
        for (name, value) in [
            (atoms._NET_DESKTOP_GEOMETRY, &[width, height][..]),
            (atoms._NET_DESKTOP_VIEWPORT, &[0, 0]),
            (atoms._NET_WORKAREA, &[0, 0, width, height]),
        ] {
            self.tell_all(name, AtomEnum::CARDINAL, value)?;
        }
        Ok(())
    }

    fn tell_all(&self, name: u32, kind: AtomEnum, value: &[u32]) -> Result<()> {
        let connection = &self.connection;
        connection.change_property32(PropMode::REPLACE, self.root, name, kind, value)?;
        Ok(())
    }

    /// The app wants to show a window.
    fn show(&mut self, window: Window) -> Result<()> {
        if self.find(window).is_some() {
            self.connection.map_window(window)?;
            return Ok(());
        }
        let connection = Arc::clone(&self.connection);
        let about = About::read(&connection, &self.atoms, window)?;
        let geometry = connection.get_geometry(window)?.reply()?;
        // An app can start with a dialog, for example to choose a file.
        let is_alone = !self.all.iter().any(|shown| shown.is_main);
        let is_main = match about.role {
            Role::Normal => about.parent == NONE || is_alone,
            Role::Dialog => is_alone,
            Role::Other => false,
        };
        let area = Area {
            x: geometry.x.into(),
            y: geometry.y.into(),
            width: geometry.width,
            height: geometry.height,
        };
        let events = EventMask::PROPERTY_CHANGE | EventMask::STRUCTURE_NOTIFY;
        let attributes = ChangeWindowAttributesAux::new().event_mask(events);
        connection.change_window_attributes(window, &attributes)?;
        connection.configure_window(window, &ConfigureWindowAux::new().border_width(0))?;

        let has_frame = !is_main && about.role != Role::Other && about.wants_frame;
        let frame = has_frame.then(|| self.title_bar.frame(window));
        let frame = frame.transpose()?;
        let is_full_screen = about.is_full_screen;
        let mut shown = Shown {
            window,
            about,
            is_main,
            frame,
            area,
            is_full_screen,
        };
        if !is_main && shown.about.role != Role::Other {
            shown.center(self.size);
        }
        let whole = shown.whole();
        let wanted = if is_main && (!self.has_shown || self.only_dialogs()) {
            (whole.width, whole.height)
        } else {
            (
                whole.width.max(self.size.width),
                whole.height.max(self.size.height),
            )
        };
        self.has_shown |= is_main;
        if is_main && shown.about.role == Role::Normal {
            // Dialogs that came before it belong in front of it.
            for index in 0..self.all.len() {
                let early = &mut self.all[index];
                if early.is_main && early.about.role == Role::Dialog {
                    early.is_main = false;
                    early.center(self.size);
                    self.set_state(index)?;
                    self.place(index)?;
                }
            }
        }
        self.all.push(shown);
        let index = self.all.len() - 1;
        self.set_state(index)?;
        self.want(wanted)?;
        self.place(index)?;
        connection.map_window(window)?;
        if let Some(frame) = frame {
            connection.map_window(frame)?;
        }
        self.list_all()?;
        if self.all[index].about.role == Role::Other {
            self.stack()?;
        } else {
            self.give_focus(window)?;
        }
        self.tell();
        Ok(())
    }

    /// Whether what fills the picture is only there because nothing else was.
    fn only_dialogs(&self) -> bool {
        let mut mains = self.all.iter().filter(|shown| shown.is_main);
        mains.all(|shown| shown.about.role == Role::Dialog)
    }

    /// The picture should be this large for the app. People's windows decide that, if there are any.
    fn want(&self, (width, height): (u16, u16)) -> Result<()> {
        let size = Size::nearest(width.into(), height.into());
        if (size.width, size.height) == (self.size.width, self.size.height) {
            return Ok(());
        }
        if !self.viewers.want_size(size) {
            self.ask.send(Need::Room(size))?;
        }
        Ok(())
    }

    /// Puts a window where it belongs now.
    fn place(&mut self, index: usize) -> Result<()> {
        let screen = self.size;
        let shown = &mut self.all[index];
        if shown.is_main {
            let limits = shown.about.limits;
            let (width, height) = if shown.is_full_screen {
                (screen.width, screen.height)
            } else {
                limits.nearest(screen.width, screen.height)
            };
            shown.area = Area {
                x: ((i32::from(screen.width) - i32::from(width)) / 2).max(0),
                y: ((i32::from(screen.height) - i32::from(height)) / 2).max(0),
                width,
                height,
            };
        } else if shown.about.role != Role::Other {
            // It has to stay where people can reach it.
            let whole = shown.whole();
            let right = i32::from(screen.width) - i32::from(whole.width);
            let below = i32::from(screen.height) - i32::from(whole.height);
            shown.area.x += whole.x.min(right).max(0) - whole.x;
            shown.area.y += whole.y.min(below).max(0) - whole.y;
        }
        let shown = &self.all[index];
        let (area, whole) = (shown.area, shown.whole());
        let size = |area: Area| {
            ConfigureWindowAux::new()
                .x(area.x)
                .y(area.y)
                .width(u32::from(area.width))
                .height(u32::from(area.height))
        };
        if let Some(frame) = shown.frame {
            let (side, top) = shown.border();
            let inside = Area {
                x: side.into(),
                y: top.into(),
                ..area
            };
            // The frame goes first, because some windows stay where they are when that changes.
            self.connection.configure_window(frame, &size(whole))?;
            self.connection
                .configure_window(shown.window, &size(inside))?;
            self.paint(index, false)?;
        } else {
            self.connection
                .configure_window(shown.window, &size(area))?;
        }
        // Inside a frame, or if nothing has changed, X doesn't tell the app where it is.
        let shown = &self.all[index];
        let notice = ConfigureNotifyEvent {
            response_type: CONFIGURE_NOTIFY_EVENT,
            sequence: 0,
            event: shown.window,
            window: shown.window,
            above_sibling: NONE,
            x: area.x as i16,
            y: area.y as i16,
            width: area.width,
            height: area.height,
            border_width: 0,
            override_redirect: false,
        };
        self.connection
            .send_event(false, shown.window, EventMask::STRUCTURE_NOTIFY, notice)?;
        Ok(())
    }

    /// The app wants a window to be somewhere else, or to have another size.
    fn arrange(&mut self, request: &ConfigureRequestEvent) -> Result<()> {
        let Some(index) = self.find(request.window) else {
            // It doesn't show yet.
            let as_wished = ConfigureWindowAux::from_configure_request(request);
            self.connection
                .configure_window(request.window, &as_wished)?;
            return Ok(());
        };
        use x11rb::protocol::xproto::ConfigWindow as Has;
        let has = |what: Has| request.value_mask.contains(what);
        let shown = &mut self.all[index];
        let old = shown.area;
        if has(Has::WIDTH) {
            shown.area.width = request.width.max(1);
        }
        if has(Has::HEIGHT) {
            shown.area.height = request.height.max(1);
        }
        if !shown.is_main {
            // Its middle stays where it is, unless the app says something else.
            shown.area.x += (i32::from(old.width) - i32::from(shown.area.width)) / 2;
            shown.area.y += (i32::from(old.height) - i32::from(shown.area.height)) / 2;
            if has(Has::X) {
                shown.area.x = request.x.into();
            }
            if has(Has::Y) {
                shown.area.y = request.y.into();
            }
        }
        // Others fill the picture anyway.
        if !shown.is_main || shown.about.limits.are_fixed() {
            self.make_room(index)?;
        }
        self.place(index)
    }

    /// Asks for a larger picture if this one doesn't fit.
    fn make_room(&self, index: usize) -> Result<()> {
        let whole = self.all[index].whole();
        self.want((
            whole.width.max(self.size.width),
            whole.height.max(self.size.height),
        ))
    }

    /// The window is gone, or the app doesn't want to show it any more.
    fn forget(&mut self, window: Window, still_exists: bool) -> Result<()> {
        let Some(index) = self.find(window) else {
            return Ok(());
        };
        let shown = self.all.remove(index);
        if still_exists {
            let withdrawn = self.atoms.WM_STATE;
            self.connection.change_property32(
                PropMode::REPLACE,
                window,
                withdrawn,
                withdrawn,
                &[0, NONE],
            )?;
            self.connection
                .delete_property(window, self.atoms._NET_WM_STATE)?;
        }
        if let Some(frame) = shown.frame {
            if still_exists {
                let (x, y) = (shown.area.x as i16, shown.area.y as i16);
                self.connection.reparent_window(window, self.root, x, y)?;
                self.connection.change_save_set(SetMode::DELETE, window)?;
            }
            self.connection.destroy_window(frame)?;
        }
        if self.drag.as_ref().is_some_and(|drag| drag.window == window) {
            self.drag = None;
            self.connection.ungrab_pointer(CURRENT_TIME)?;
        }
        self.list_all()?;
        if self.focus == window {
            self.focus = NONE;
            let next = |shown: &&Shown| shown.about.role != Role::Other;
            match self.all.iter().rev().find(next).map(|shown| shown.window) {
                Some(next) => self.give_focus(next)?,
                None => {
                    let everyone = u32::from(InputFocus::POINTER_ROOT);
                    self.connection.set_input_focus(
                        InputFocus::POINTER_ROOT,
                        everyone,
                        CURRENT_TIME,
                    )?;
                }
            }
        }
        self.tell();
        Ok(())
    }

    /// The app has changed something about a window.
    fn look_again(&mut self, window: Window, what: u32) -> Result<()> {
        let Some(index) = self.find(window) else {
            return Ok(());
        };
        let atoms = &self.atoms;
        let matters = [
            atoms._NET_WM_NAME,
            atoms._NET_WM_ICON,
            AtomEnum::WM_NAME.into(),
            AtomEnum::WM_NORMAL_HINTS.into(),
            AtomEnum::WM_HINTS.into(),
            AtomEnum::WM_TRANSIENT_FOR.into(),
            atoms.WM_PROTOCOLS,
        ];
        if !matters.contains(&what) {
            return Ok(());
        }
        let about = About::read(&self.connection, atoms, window)?;
        let shown = &mut self.all[index];
        let old = std::mem::replace(&mut shown.about, about);
        // A window stays what it was when it came.
        shown.about.role = old.role;
        shown.about.wants_frame = old.wants_frame;
        if shown.is_main && shown.about.limits != old.limits {
            self.place(index)?;
        }
        if self.all[index].frame.is_some() && self.all[index].about.title != old.title {
            self.paint(index, false)?;
        }
        self.tell();
        Ok(())
    }

    /// An app asks for something, or the rest of Fae does.
    fn answer(&mut self, message: &ClientMessageEvent) -> Result<()> {
        let atoms = self.atoms;
        let data = message.data.as_data32();
        if message.type_ == atoms.FAE_CLOSE {
            return self.close_front();
        }
        let Some(index) = self.find(message.window) else {
            return Ok(());
        };
        if message.type_ == atoms._NET_ACTIVE_WINDOW {
            self.give_focus(message.window)?;
            self.tell();
        } else if message.type_ == atoms._NET_CLOSE_WINDOW {
            self.close(index)?;
        } else if message.type_ == atoms._NET_WM_STATE {
            let full = atoms._NET_WM_STATE_FULLSCREEN;
            if data[1..3].contains(&full) {
                let shown = &mut self.all[index];
                shown.is_full_screen = match data[0] {
                    0 => false,
                    1 => true,
                    _ => !shown.is_full_screen,
                };
                self.set_state(index)?;
                self.place(index)?;
                self.tell();
            }
        } else if message.type_ == atoms._NET_WM_MOVERESIZE {
            // These count clockwise from the upper left corner. The next one is the whole window.
            let edges = match data[2] {
                0 => (-1, -1),
                1 => (0, -1),
                2 => (1, -1),
                3 => (1, 0),
                4 => (1, 1),
                5 => (0, 1),
                6 => (-1, 1),
                7 => (-1, 0),
                8 => (0, 0),
                _ => return Ok(()),
            };
            self.start_drag(index, (data[0] as i32, data[1] as i32), edges)?;
        }
        Ok(())
    }

    /// Asks the app to close what is in front.
    fn close_front(&mut self) -> Result<()> {
        let is_wanted = |shown: &Shown| shown.is_main || shown.about.is_modal;
        match self.all.iter().rposition(is_wanted) {
            Some(index) => self.close(index),
            None => Ok(()),
        }
    }

    fn close(&self, index: usize) -> Result<()> {
        let shown = &self.all[index];
        if shown.about.can_close {
            self.send(shown.window, self.atoms.WM_DELETE_WINDOW)
        } else {
            self.connection.kill_client(shown.window)?;
            Ok(())
        }
    }

    fn send(&self, window: Window, what: u32) -> Result<()> {
        let data = [what, CURRENT_TIME, 0, 0, 0];
        let message = ClientMessageEvent::new(32, window, self.atoms.WM_PROTOCOLS, data);
        self.connection
            .send_event(false, window, EventMask::NO_EVENT, message)?;
        Ok(())
    }

    fn press(&mut self, event: &ButtonPressEvent) -> Result<()> {
        if let Some((index, shown)) = self.framed(event.event) {
            let window = shown.window;
            let width = shown.whole().width;
            if event.detail != u8::from(ButtonIndex::M1) {
                return Ok(());
            }
            if title_bar::is_on_button(width, event.event_x, event.event_y) {
                return self.close(index);
            }
            self.give_focus(window)?;
            let index = self.find(window).ok_or("it has gone")?;
            let at = (event.root_x.into(), event.root_y.into());
            return self.start_drag(index, at, (0, 0));
        }
        self.give_focus(event.event)?;
        self.tell();
        // The app gets the click too.
        self.connection
            .allow_events(Allow::REPLAY_POINTER, event.time)?;
        Ok(())
    }

    fn start_drag(&mut self, index: usize, from: (i32, i32), edges: (i32, i32)) -> Result<()> {
        let shown = &self.all[index];
        if shown.is_main {
            return Ok(());
        }
        self.drag = Some(Drag {
            window: shown.window,
            from,
            area: shown.area,
            edges,
        });
        let events = EventMask::BUTTON_RELEASE | EventMask::POINTER_MOTION;
        self.connection.grab_pointer(
            false,
            self.root,
            events,
            GrabMode::ASYNC,
            GrabMode::ASYNC,
            NONE,
            NONE,
            CURRENT_TIME,
        )?;
        Ok(())
    }

    fn move_pointer(&mut self, event: &MotionNotifyEvent) -> Result<()> {
        let Some(drag) = &self.drag else {
            if let Some((index, shown)) = self.framed(event.event) {
                let width = shown.whole().width;
                let is_on = title_bar::is_on_button(width, event.event_x, event.event_y);
                self.paint(index, is_on)?;
            }
            return Ok(());
        };
        let Some(index) = self.find(drag.window) else {
            return Ok(());
        };
        let moved = (
            i32::from(event.root_x) - drag.from.0,
            i32::from(event.root_y) - drag.from.1,
        );
        let mut area = drag.area;
        if drag.edges == (0, 0) {
            area.x += moved.0;
            area.y += moved.1;
        } else {
            let side = |length: u16, edge: i32, moved: i32| {
                (i32::from(length) + edge * moved).clamp(1, i32::from(i16::MAX)) as u16
            };
            let limits = self.all[index].about.limits;
            (area.width, area.height) = limits.nearest(
                side(area.width, drag.edges.0, moved.0),
                side(area.height, drag.edges.1, moved.1),
            );
            if drag.edges.0 < 0 {
                area.x += i32::from(drag.area.width) - i32::from(area.width);
            }
            if drag.edges.1 < 0 {
                area.y += i32::from(drag.area.height) - i32::from(area.height);
            }
        }
        self.all[index].area = area;
        self.place(index)
    }

    /// Lets a window have the keys, and puts it in front of others.
    fn give_focus(&mut self, wanted: Window) -> Result<()> {
        let Some(index) = self.find(wanted) else {
            return Ok(());
        };
        // Everything of the same main window comes to the front with it.
        let main = self.main_of(index);
        let (mut front, back): (Vec<_>, Vec<_>) = {
            let mains: Vec<_> = (0..self.all.len())
                .map(|index| self.main_of(index))
                .collect();
            let all = std::mem::take(&mut self.all).into_iter().zip(mains);
            all.partition(|(_, one)| *one == main)
        };
        front.sort_by_key(|(shown, _)| (!shown.is_main, shown.window == wanted));
        let all = back.into_iter().chain(front);
        self.all = all.map(|(shown, _)| shown).collect();
        self.stack()?;

        // A dialog that has to be answered first keeps the keys.
        let blocking = |shown: &&Shown| shown.about.is_modal && !shown.is_main;
        let blocking = self.all.iter().rev().find(blocking);
        let asked = blocking.map_or(wanted, |shown| shown.window);
        let Some(shown) = self.all.iter().find(|shown| shown.window == asked) else {
            return Ok(());
        };
        let has_changed = self.focus != asked;
        let before = std::mem::replace(&mut self.focus, asked);
        if shown.about.takes_keys {
            self.connection
                .set_input_focus(InputFocus::POINTER_ROOT, asked, CURRENT_TIME)?;
        }
        if shown.about.asks_for_keys {
            self.send(asked, self.atoms.WM_TAKE_FOCUS)?;
        }
        if has_changed {
            self.watch_clicks(before, true)?;
            self.watch_clicks(asked, false)?;
            self.tell_all(self.atoms._NET_ACTIVE_WINDOW, AtomEnum::WINDOW, &[asked])?;
            for index in 0..self.all.len() {
                self.paint(index, false)?;
            }
        }
        Ok(())
    }

    /// The main window that this one belongs to, or none if that isn't clear.
    fn main_of(&self, index: usize) -> Window {
        let mut shown = &self.all[index];
        // They can't go in a circle for ever.
        for _ in 0..self.all.len() {
            if shown.is_main {
                return shown.window;
            }
            match self.find(shown.about.parent) {
                Some(parent) => shown = &self.all[parent],
                None => break,
            }
        }
        // Then it belongs to whatever is in front.
        let main = self.all.iter().rev().find(|shown| shown.is_main);
        main.map_or(NONE, |shown| shown.window)
    }

    /// Whether to hear of clicks in a window before the app does.
    fn watch_clicks(&self, window: Window, wanted: bool) -> Result<()> {
        if self.find(window).is_none() {
            return Ok(());
        }
        if wanted {
            self.connection.grab_button(
                false,
                window,
                EventMask::BUTTON_PRESS,
                GrabMode::SYNC,
                GrabMode::ASYNC,
                NONE,
                NONE,
                ButtonIndex::ANY,
                ModMask::ANY,
            )?;
        } else {
            self.connection
                .ungrab_button(ButtonIndex::ANY, window, ModMask::ANY)?;
        }
        Ok(())
    }

    fn stack(&self) -> Result<()> {
        let front = ConfigureWindowAux::new().stack_mode(StackMode::ABOVE);
        for shown in &self.all {
            self.connection.configure_window(shown.outside(), &front)?;
        }
        let all: Vec<_> = self.all.iter().map(|shown| shown.window).collect();
        self.tell_all(self.atoms._NET_CLIENT_LIST_STACKING, AtomEnum::WINDOW, &all)
    }

    fn list_all(&self) -> Result<()> {
        self.are_open.store(!self.all.is_empty(), Ordering::Relaxed);
        let mut all: Vec<_> = self.all.iter().map(|shown| shown.window).collect();
        all.sort_unstable();
        self.tell_all(self.atoms._NET_CLIENT_LIST, AtomEnum::WINDOW, &all)
    }

    /// Says in the window itself how it is shown.
    fn set_state(&self, index: usize) -> Result<()> {
        let atoms = &self.atoms;
        let shown = &self.all[index];
        let window = shown.window;
        let (kind, normal) = (atoms.WM_STATE, 1);
        let connection = &self.connection;
        connection.change_property32(PropMode::REPLACE, window, kind, kind, &[normal, NONE])?;
        let mut states = Vec::new();
        // Apps with a title bar of their own then draw no shadow around it.
        if shown.is_main && !shown.about.limits.are_fixed() {
            states.push(atoms._NET_WM_STATE_MAXIMIZED_HORZ);
            states.push(atoms._NET_WM_STATE_MAXIMIZED_VERT);
        }
        if shown.is_full_screen {
            states.push(atoms._NET_WM_STATE_FULLSCREEN);
        }
        if shown.about.is_modal {
            states.push(atoms._NET_WM_STATE_MODAL);
        }
        let name = atoms._NET_WM_STATE;
        connection.change_property32(PropMode::REPLACE, window, name, AtomEnum::ATOM, &states)?;
        let (side, top) = shown.border();
        let (side, top) = (u32::from(side), u32::from(top));
        connection.change_property32(
            PropMode::REPLACE,
            window,
            atoms._NET_FRAME_EXTENTS,
            AtomEnum::CARDINAL,
            &[side, side, top, side],
        )?;
        Ok(())
    }

    fn paint(&self, index: usize, is_on_button: bool) -> Result<()> {
        let shown = &self.all[index];
        let Some(frame) = shown.frame else {
            return Ok(());
        };
        let has_focus = self.focus == shown.window;
        let width = shown.whole().width;
        let title = &shown.about.title;
        self.title_bar
            .paint(frame, width, title, has_focus, is_on_button)
    }

    /// Tells everyone what their window should be called, and so on.
    fn tell(&self) {
        let main = self.all.iter().rev().find(|shown| shown.is_main);
        let about = main.map(|shown| &shown.about);
        let title = |about: &'_ About| match &about.title {
            title if title.is_empty() => self.name.clone(),
            title => title.clone(),
        };
        self.viewers.set_app(
            &about.map(title).unwrap_or_default(),
            about.map_or(&[], |about| &about.icon),
            main.is_some_and(|shown| shown.is_full_screen),
        );
    }
}
