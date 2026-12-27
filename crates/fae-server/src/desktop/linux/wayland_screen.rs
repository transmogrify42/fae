//! A Wayland desktop that someone has open already. Programs can't look at others there, so this
//! asks the desktop itself, which gives its picture out through PipeWire.

use super::Events;
use super::clipboard::Clipboard;
use super::connections::Controllers;
use super::gamepads::Gamepads;
use super::gpu::{Gpu, Source};
use super::in_front::InFront;
use super::input::{Input, Touch};
use super::keymap;
use super::listening::Listening;
use super::mouse3d::Mice;
use super::pipewire::Stream;
use super::records::Record;
use super::screen::{Screen, Started};
use super::sharing::{self, Picture, Problem, Session, Spot, Way};
use super::streams::Streams;
use super::translating::Theirs;
use super::viewers::Viewers;
use super::x_display::{XDisplay, programs_on};
use super::{Drawing, Options, Size};
use calloop::generic::Generic;
use calloop::ping::{Ping, PingSource, make_ping};
use calloop::{EventLoop, Interest, LoopHandle, Mode, PostAction, RegistrationToken};
use fae_protocol::{Cursor, ToClient};
use smithay::input::keyboard::Keysym;
use smithay::input::keyboard::keysyms as names;
use std::collections::BTreeMap;
use std::error::Error;
use std::ffi::OsString;
use std::os::fd::OwnedFd;
use std::path::Path;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::{Duration, Instant};
use x11rb::connection::{Connection, RequestConnection};
use x11rb::protocol::Event;
use x11rb::protocol::randr::{ConnectionExt, NotifyMask};
use x11rb::rust_connection::RustConnection;

type Result<T> = std::result::Result<T, Box<dyn Error>>;

/// How long to wait when there is nothing to do.
const REST: Duration = Duration::from_millis(250);

/// How long to wait before asking for the picture again.
const PAUSE: Duration = Duration::from_secs(1);

/// The desktop goes on drawing for Fae this long after someone has last needed that.
const LAST_LOOK: Duration = Duration::from_secs(2);

/// How long to wait after monitors have changed.
const SETTLING: Duration = Duration::from_millis(300);

/// How far one step of a wheel is.
const STEP: i32 = 120;

const LEFT: u16 = 0x110;

/// The way in.
pub struct Open {
    display: XDisplay,
    connection: RustConnection,
    way: Arc<dyn Way>,
    session: Box<dyn Session>,
    pictures: Vec<Picture>,
    changed: Ping,
    changes: PingSource,
    size: Size,
}

pub struct WaylandScreen {
    streams: Streams,
    way: Arc<dyn Way>,
    /// The desktop's X server also says when monitors change.
    connection: RustConnection,
    changed: Ping,
    cast: Option<Cast>,
    /// Someone may have to agree first.
    opening: Option<Receiver<Opened>>,
    /// The desktop has ended the last cast by itself.
    is_lost: bool,
    /// It may come back when the screen is unlocked.
    is_waiting: bool,
    /// When to open the next one.
    due: Instant,
    has_ended: bool,
    handle: LoopHandle<'static, Self>,
    /// The same picture for the encoders.
    picture: Vec<u8>,
    last_frame: Instant,
    last_wanted: Instant,
    theirs: Theirs,
    /// What the keys that are down have typed. None if they went as they are.
    held: BTreeMap<u16, Option<Keysym>>,
    /// Where the desktop has the fingers that touch it.
    fingers: BTreeMap<u32, u32>,
    pen_is_down: bool,
}

type Opened = std::result::Result<(Box<dyn Session>, Vec<Picture>), Problem>;

/// The pictures of all monitors, for as long as the desktop allows it.
struct Cast {
    session: Box<dyn Session>,
    monitors: Vec<Monitor>,
    wakes: Vec<RegistrationToken>,
}

struct Monitor {
    stream: Stream,
    /// As the desktop counts.
    place: (i32, i32),
    size: Option<(i32, i32)>,
    /// How large its picture is. Nothing until that is known.
    pixels: (u32, u32),
    /// Where that is in the whole picture.
    at: (u32, u32),
}

impl Monitor {
    /// How many pixels it has for each unit that the desktop counts.
    fn scale(&self) -> f64 {
        match self.size {
            Some((width, _)) if width > 0 => f64::from(self.pixels.0) / f64::from(width),
            _ => 1.0,
        }
    }
}

impl Cast {
    fn spot(&self, x: f64, y: f64) -> Option<Spot> {
        self.monitors
            .iter()
            .enumerate()
            .find_map(|(picture, monitor)| {
                let (x, y) = (x - f64::from(monitor.at.0), y - f64::from(monitor.at.1));
                let is_on = |at: f64, size: u32| (0.0..f64::from(size)).contains(&at);
                let is_there = is_on(x, monitor.pixels.0) && is_on(y, monitor.pixels.1);
                let scale = monitor.scale();
                is_there.then_some(Spot {
                    picture,
                    pixels: (x, y),
                    units: (x / scale, y / scale),
                })
            })
    }

    /// Finds a place for each monitor once all pictures' sizes are known. Returns how large the
    /// whole picture is if anything has changed.
    fn arrange(&mut self) -> Option<(u32, u32)> {
        let new = |monitor: &Monitor| monitor.stream.size();
        let is_ready = self.monitors.iter().all(|monitor| new(monitor).0 > 0);
        let has_changed = self
            .monitors
            .iter()
            .any(|monitor| new(monitor) != monitor.pixels);
        if !is_ready || !has_changed {
            return None;
        }
        for monitor in &mut self.monitors {
            monitor.pixels = monitor.stream.size();
        }
        // The sharpest one decides how far apart they are, so that none covers another.
        let scale = self.monitors.iter().map(Monitor::scale).fold(1.0, f64::max);
        let left = self.monitors.iter().map(|monitor| monitor.place.0).min()?;
        let top = self.monitors.iter().map(|monitor| monitor.place.1).min()?;
        let mut whole = (0, 0);
        for monitor in &mut self.monitors {
            let at = |place: i32| (f64::from(place) * scale).round() as u32;
            monitor.at = (at(monitor.place.0 - left), at(monitor.place.1 - top));
            whole.0 = whole.0.max(monitor.at.0 + monitor.pixels.0);
            whole.1 = whole.1.max(monitor.at.1 + monitor.pixels.1);
        }
        Some(whole)
    }
}

/// Whether an X server is only there for the X11 apps of a Wayland desktop.
pub fn is_wayland(connection: &RustConnection) -> bool {
    if let Ok(Some(_)) = connection.extension_information("XWAYLAND") {
        return true;
    }
    // Old ones don't say so, but their monitors have such names.
    let look = || -> Result<bool> {
        let root = connection.setup().roots[0].root;
        let monitors = connection
            .randr_get_screen_resources_current(root)?
            .reply()?;
        let first = *monitors.outputs.first().ok_or("there is none")?;
        let monitor = connection.randr_get_output_info(first, 0)?.reply()?;
        Ok(monitor.name.starts_with(b"XWAYLAND"))
    };
    look().unwrap_or(false)
}

impl WaylandScreen {
    pub fn find(display: XDisplay, connection: RustConnection, record: &Record) -> Result<Open> {
        let number = display.number();
        // The desktop's own programs know its ways.
        let programs = programs_on(number);
        let ways = programs.iter().filter_map(|program| {
            let bus = program.get("DBUS_SESSION_BUS_ADDRESS")?;
            Some((bus.clone(), program.get("XDG_RUNTIME_DIR")?.clone()))
        });
        let own = |name| std::env::var_os(name);
        let own = own("DBUS_SESSION_BUS_ADDRESS").zip(own("XDG_RUNTIME_DIR"));
        let mut ways: Vec<_> = ways.chain(own).collect();
        ways.dedup();
        let find = |(bus, folder): &(OsString, OsString)| {
            sharing::find(bus.to_str()?, folder.to_str()?, record)
        };
        let way = ways.iter().find_map(find).ok_or_else(|| {
            format!("The desktop on display :{number} has no portal for sharing it")
        })?;
        let root = connection.setup().roots[0].root;
        connection.randr_select_input(root, NotifyMask::SCREEN_CHANGE)?;
        connection.flush()?;
        let (changed, changes) = make_ping()?;
        let mut session = way.open(changed.clone())?;
        let pictures = session.pictures();
        // The right size comes with the first picture.
        let size = |picture: &Picture| Some((picture.place, picture.size?));
        let sizes = pictures.iter().filter_map(size);
        let ends = sizes.map(|((x, y), (width, height))| (x + width, y + height));
        let whole = ends.reduce(|one, other| (one.0.max(other.0), one.1.max(other.1)));
        let (width, height) = whole.unwrap_or((1280, 720));
        let pixels = |size: i32| u32::try_from(size).unwrap_or(1);
        Ok(Open {
            display,
            connection,
            way: way.into(),
            session,
            pictures,
            changed,
            changes,
            size: Size::nearest(pixels(width), pixels(height)),
        })
    }

    pub fn size(open: &Open) -> Size {
        open.size
    }

    pub fn start(
        open: Open,
        options: &Options,
        record: &Record,
        viewers: &Viewers,
        events: Events,
    ) -> Result<Started> {
        let size = (open.size.width.into(), open.size.height.into()).into();
        let gpu = Gpu::open(options.gpu.as_deref(), size)?;
        viewers.never_resize();
        let sound = Listening::start(viewers.clone());
        if let Err(reason) = &sound {
            log!("There is no sound: {reason}");
        }
        let waits = EventLoop::try_new()?;
        let now = Instant::now();
        let mut screen = Self {
            streams: Streams::start(gpu, viewers.clone())?,
            way: open.way,
            connection: open.connection,
            changed: open.changed,
            cast: None,
            opening: None,
            is_lost: false,
            is_waiting: false,
            due: now,
            has_ended: false,
            handle: waits.handle(),
            picture: Vec::new(),
            last_frame: now,
            last_wanted: now,
            theirs: Theirs::default(),
            held: BTreeMap::new(),
            fingers: BTreeMap::new(),
            pen_is_down: false,
        };
        screen.go_black();
        screen.listen(events, open.changes)?;
        screen.show(open.session, open.pictures)?;
        Ok(Started {
            screen: Box::new(Joined {
                _sound: sound.ok(),
                events: waits,
                screen,
            }),
            program: open.display.desktop(),
            in_front: InFront::new(open.display.clone()),
            clipboard: Clipboard::start(open.display, viewers.clone())?,
            // Programs that run already can't be told about these.
            controllers: Controllers {
                gamepads: Gamepads::new(&record.folder),
                mice: Mice::new(),
            },
            // Programs can't do that there.
            hides_monitor: false,
        })
    }

    fn listen(&self, on: Events, changes: PingSource) -> Result<()> {
        let Events { woken, inputs } = on;
        let handle = &self.handle;
        handle
            .insert_source(woken, |(), &mut (), _| {})
            .map_err(|reason| reason.to_string())?;
        handle
            .insert_source(changes, |(), &mut (), _| {})
            .map_err(|reason| reason.to_string())?;
        handle
            .insert_source(inputs, |event, _, screen| {
                if let calloop::channel::Event::Msg(input) = event
                    && let Err(reason) = screen.handle(input)
                {
                    log!("Can't pass on what someone did: {reason}");
                }
            })
            .map_err(|reason| reason.to_string())?;
        let socket: OwnedFd = rustix::io::fcntl_dupfd_cloexec(self.connection.stream(), 0)?;
        // `update` reads it.
        let source = Generic::new(socket, Interest::READ, Mode::Level);
        handle.insert_source(source, |_, _, _| Ok(PostAction::Continue))?;
        Ok(())
    }

    /// Asks for new pictures. That can take a while, and nobody should have to wait.
    fn ask(&mut self) {
        let (way, changed) = (Arc::clone(&self.way), self.changed.clone());
        let (send, opening) = channel();
        self.opening = Some(opening);
        std::thread::spawn(move || {
            let opened = way.open(changed.clone()).map(|mut session| {
                let pictures = session.pictures();
                (session, pictures)
            });
            let _ = send.send(opened);
            changed.ping();
        });
    }

    fn show(&mut self, session: Box<dyn Session>, pictures: Vec<Picture>) -> Result<()> {
        let mut cast = Cast {
            session,
            monitors: Vec::new(),
            wakes: Vec::new(),
        };
        for picture in pictures {
            let stream = Stream::open(picture.socket, picture.node)?;
            // `update` takes in what it says.
            let socket = stream.socket().try_clone_to_owned()?;
            let source = Generic::new(socket, Interest::READ, Mode::Level);
            let wake = self
                .handle
                .insert_source(source, |_, _, _| Ok(PostAction::Continue));
            cast.wakes.push(wake.map_err(|reason| reason.to_string())?);
            cast.monitors.push(Monitor {
                stream,
                place: picture.place,
                size: picture.size,
                pixels: (0, 0),
                at: (0, 0),
            });
        }
        self.cast = Some(cast);
        self.is_lost = false;
        Ok(())
    }

    /// Opens a new cast when that is due.
    fn reopen(&mut self) -> Result<()> {
        if let Some(opening) = &self.opening {
            let opened = match opening.try_recv() {
                Ok(opened) => opened,
                Err(TryRecvError::Empty) => return Ok(()),
                Err(TryRecvError::Disconnected) => Err(Problem::Other("Fae lost it".into())),
            };
            self.opening = None;
            match opened {
                Ok((session, pictures)) => return self.show(session, pictures),
                Err(Problem::Refused) => self.has_ended = true,
                Err(reason) => log!("The desktop gives out no picture: {reason}"),
            }
        } else if self.due <= Instant::now() {
            self.due = Instant::now() + PAUSE;
            if !self.is_lost {
                self.ask();
            } else if sharing::is_locked() {
                // It can be asked again when it is unlocked.
                self.is_waiting = true;
            } else if self.is_waiting {
                self.is_waiting = false;
                self.is_lost = false;
            } else {
                log!("Someone at the computer has stopped sharing it");
                self.has_ended = true;
            }
        }
        Ok(())
    }

    /// Takes in what the X server has said.
    fn hear(&mut self) {
        loop {
            match self.connection.poll_for_event() {
                Ok(Some(Event::RandrScreenChangeNotify(_))) => {
                    self.close_cast();
                    self.is_lost = false;
                    // Several monitors can change at once.
                    self.due = Instant::now() + SETTLING;
                }
                Ok(Some(_)) => {}
                Ok(None) => return,
                Err(_) => {
                    self.has_ended = true;
                    return;
                }
            }
        }
    }

    fn close_cast(&mut self) {
        // GNOME would take Shift for held forever, also at its own keyboard.
        while let Some((code, symbol)) = self.held.pop_first() {
            // The session may have ended already.
            let _ = self.pass_on(code, symbol, false);
        }
        if let Some(cast) = self.cast.take() {
            for wake in cast.wakes {
                self.handle.remove(wake);
            }
        }
        self.fingers.clear();
        self.pen_is_down = false;
    }

    /// Shows nothing, because the last picture is out of date.
    fn go_black(&mut self) {
        let size = self.streams.viewers.size();
        self.picture.clear();
        let bytes = usize::from(size.width) * usize::from(size.height) * 4;
        self.picture.resize(bytes, 0);
        self.streams.picture_changed();
    }

    /// Does what is due, and returns how long to wait for the next time.
    fn update(&mut self) -> Result<Duration> {
        self.hear();
        if self.cast.is_none() {
            self.reopen()?;
        }
        let is_wanted = self.streams.are_wanted();
        if is_wanted {
            self.last_wanted = Instant::now();
        }
        let mut wait = REST;
        if let Some(cast) = &mut self.cast {
            let is_active = self.last_wanted.elapsed() < LAST_LOOK;
            let mut result = cast.monitors.iter_mut().try_for_each(|monitor| {
                monitor.stream.set_active(is_active);
                monitor.stream.hear()
            });
            if cast.session.has_ended() {
                result = Err("the desktop has closed the session".into());
            }
            if let Err(reason) = result {
                log!("The desktop's picture has ended: {reason}");
                self.close_cast();
                self.go_black();
                self.is_lost = true;
                self.due = Instant::now() + PAUSE;
            } else {
                wait = self.draw(is_wanted)?;
            }
        }
        self.streams.send(&Source::Memory(&self.picture))?;
        Ok(wait)
    }

    fn tell_monitors(&self) {
        let monitors = self.cast.iter().flat_map(|cast| &cast.monitors);
        let side = |pixels: u32| u16::try_from(pixels).unwrap_or(u16::MAX);
        let monitors = monitors.map(|monitor| fae_protocol::Monitor {
            x: side(monitor.at.0),
            y: side(monitor.at.1),
            width: side(monitor.pixels.0),
            height: side(monitor.pixels.1),
        });
        self.streams.viewers.set_monitors(monitors.collect());
    }

    fn draw(&mut self, is_wanted: bool) -> Result<Duration> {
        let Some(cast) = &mut self.cast else {
            return Ok(REST);
        };
        let whole = cast.arrange();
        if let Some((width, height)) = whole {
            let size = Size::nearest(width, height);
            if size != self.streams.viewers.size() {
                self.streams.resize(size)?;
            }
            self.go_black();
            self.tell_monitors();
        }
        let Some(Cast { monitors, .. }) = &mut self.cast else {
            return Ok(REST);
        };
        let cursors = monitors.iter_mut();
        for cursor in cursors.filter_map(|monitor| monitor.stream.new_cursor()) {
            let message = ToClient::Cursor(Cursor {
                width: cursor.width,
                height: cursor.height,
                hotspot: cursor.hotspot,
                pixels: &cursor.pixels,
            });
            self.streams.viewers.send_cursor(message.to_bytes().into());
        }
        // The last one is still needed when someone comes back.
        let is_wanted = is_wanted || self.last_wanted.elapsed() > LAST_LOOK / 2;
        if !is_wanted || !monitors.iter().any(|monitor| monitor.stream.has_picture()) {
            return Ok(REST);
        }
        let frame = self.streams.frame();
        if self.last_frame.elapsed() < frame {
            return Ok(frame.saturating_sub(self.last_frame.elapsed()));
        }
        self.last_frame = Instant::now();
        let row = usize::from(self.streams.viewers.size().width) * 4;
        for monitor in monitors {
            monitor.stream.read(&mut self.picture, row, monitor.at);
        }
        self.streams.picture_changed();
        self.streams.drawing.add(self.last_frame.elapsed());
        Ok(frame)
    }

    fn handle(&mut self, input: Input) -> Result<()> {
        let Some(cast) = &self.cast else {
            return Ok(());
        };
        let session = &cast.session;
        match input {
            Input::Key { code, down } => self.press_key(code, down)?,
            Input::Text(text) => {
                for character in text.chars() {
                    let symbol = match character {
                        '\n' => Some(Keysym::Return),
                        '\t' => Some(Keysym::Tab),
                        _ => keymap::symbol(character.into()),
                    };
                    if let Some(symbol) = symbol {
                        session.press_symbol(symbol.raw(), true)?;
                        session.press_symbol(symbol.raw(), false)?;
                    }
                }
            }
            Input::Paste { in_terminal } => {
                let (holds, key) = if in_terminal {
                    (Keysym::Shift_L, Keysym::Insert)
                } else {
                    (Keysym::Control_L, Keysym::v)
                };
                for (symbol, down) in [(holds, true), (key, true), (key, false), (holds, false)] {
                    session.press_symbol(symbol.raw(), down)?;
                }
            }
            Input::Pointer { x, y } => {
                if let Some(spot) = cast.spot(x.into(), y.into()) {
                    session.move_to(spot)?;
                }
            }
            Input::Button { code, down } => session.press_button(code, down)?,
            Input::Scroll { x, y } if x % STEP == 0 && y % STEP == 0 => {
                for (is_across, amount) in [(true, x), (false, y)] {
                    if amount != 0 {
                        session.turn_wheel(is_across, amount / STEP)?;
                    }
                }
            }
            Input::Scroll { x, y } => {
                let steps = |amount: i32| f64::from(amount) / f64::from(STEP);
                session.scroll(steps(x), steps(y))?;
            }
            Input::Touch(touch) => self.touch(touch)?,
            Input::Layout(_)
            | Input::Keymap(_)
            | Input::LayoutInKeymap(_)
            | Input::Characters(_) => self.theirs.learn(&input),
            // The monitor belongs to whoever sits there.
            Input::Resize { .. } | Input::Arrange(_) | Input::CloseApp => {}
        }
        Ok(())
    }

    /// Tells the desktop what the key types with the layout of whoever types. It finds the key for
    /// that in its own.
    fn press_key(&mut self, code: u16, down: bool) -> Result<()> {
        let theirs = self.theirs.symbol(code, down);
        if down {
            self.held.insert(code, theirs);
            return self.pass_on(code, theirs, true);
        }
        match self.held.remove(&code) {
            Some(symbol) => self.pass_on(code, symbol, false),
            None => Ok(()),
        }
    }

    fn pass_on(&self, code: u16, symbol: Option<Keysym>, down: bool) -> Result<()> {
        let Some(Cast { session, .. }) = &self.cast else {
            return Ok(());
        };
        match symbol {
            // The others have its effect already.
            Some(symbol) if symbol.raw() == names::KEY_Caps_Lock => Ok(()),
            Some(symbol) => Ok(session.press_symbol(symbol.raw(), down)?),
            None => Ok(session.press_key(code, down)?),
        }
    }

    fn touch(&mut self, touch: Touch) -> Result<()> {
        let Some(cast) = &self.cast else {
            return Ok(());
        };
        let session = &cast.session;
        let spot = |x: i32, y: i32| cast.spot(f64::from(x) / 256.0, f64::from(y) / 256.0);
        match touch {
            Touch::Finger(finger, Some((x, y))) => {
                let Some(spot) = spot(x, y) else {
                    return Ok(());
                };
                if let Some(known) = self.fingers.get(&finger) {
                    return Ok(session.move_finger(*known, spot)?);
                }
                let is_free = |number: &u32| !self.fingers.values().any(|taken| taken == number);
                let number = (0..).find(is_free).expect("nobody has that many");
                self.fingers.insert(finger, number);
                Ok(session.put_finger(number, spot)?)
            }
            Touch::Finger(finger, None) => match self.fingers.remove(&finger) {
                Some(number) => Ok(session.lift_finger(number)?),
                None => Ok(()),
            },
            // Desktops take no pens from others, so it is the mouse.
            Touch::Stylus(pen) => {
                if let Some(spot) = pen.as_ref().and_then(|pen| spot(pen.x, pen.y)) {
                    session.move_to(spot)?;
                }
                let is_down = pen.is_some_and(|pen| pen.is_down);
                if is_down != self.pen_is_down {
                    self.pen_is_down = is_down;
                    session.press_button(LEFT, is_down)?;
                }
                Ok(())
            }
        }
    }
}

/// Together with what wakes it.
struct Joined {
    _sound: Option<Listening>,
    events: EventLoop<'static, WaylandScreen>,
    screen: WaylandScreen,
}

impl Screen for Joined {
    fn streams(&mut self) -> &mut Streams {
        &mut self.screen.streams
    }

    fn step(&mut self) -> Result<()> {
        let screen = &mut self.screen;
        let wait = screen.update().unwrap_or_else(|reason| {
            log!("Could not take a picture: {reason}");
            Duration::from_millis(100)
        });
        Ok(self.events.dispatch(wait, screen)?)
    }

    fn has_ended(&mut self) -> bool {
        self.screen.has_ended
    }

    fn drawing(&self) -> Drawing {
        // Fae doesn't know what its apps do.
        Drawing::OnCpu
    }

    fn screenshot(&mut self, path: &Path) -> Result<()> {
        let picture = Source::Memory(&self.screen.picture);
        self.screen.streams.gpu.screenshot(&picture, path)
    }
}
