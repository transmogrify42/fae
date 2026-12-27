//! A Wayland desktop that someone has open already. Programs can't look at others there, so this
//! asks the desktop itself, which gives its picture out through PipeWire.

use super::Events;
use super::casting::{Canvas, Cast, Monitor, REST};
use super::clipboard::Clipboard;
use super::connections::Controllers;
use super::gamepads::Gamepads;
use super::gpu::Gpu;
use super::in_front::InFront;
use super::input::Input;
use super::keymap;
use super::listening::Listening;
use super::mouse3d::Mice;
use super::records::Record;
use super::screen::{Screen, Started};
use super::sharing::{self, Picture, Problem, Session, Way};
use super::streams::Streams;
use super::translating::Theirs;
use super::viewers::Viewers;
use super::x_display::{XDisplay, programs_on};
use super::{Drawing, Options, Size};
use calloop::generic::Generic;
use calloop::ping::{Ping, PingSource, make_ping};
use calloop::{EventLoop, Interest, LoopHandle, Mode, PostAction};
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

/// How long to wait before asking for the picture again.
const PAUSE: Duration = Duration::from_secs(1);

/// How long to wait after monitors have changed.
const SETTLING: Duration = Duration::from_millis(300);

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
    canvas: Canvas,
    way: Arc<dyn Way>,
    /// The desktop's X server also says when monitors change.
    connection: RustConnection,
    changed: Ping,
    cast: Option<Cast<dyn Session>>,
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
    theirs: Theirs,
    /// What the keys that are down have typed. None if they went as they are.
    held: BTreeMap<u16, Option<Keysym>>,
}

type Opened = std::result::Result<(Box<dyn Session>, Vec<Picture>), Problem>;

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
        let mut screen = Self {
            canvas: Canvas::new(Streams::start(gpu, viewers.clone())?),
            way: open.way,
            connection: open.connection,
            changed: open.changed,
            cast: None,
            opening: None,
            is_lost: false,
            is_waiting: false,
            due: Instant::now(),
            has_ended: false,
            handle: waits.handle(),
            theirs: Theirs::default(),
            held: BTreeMap::new(),
        };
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
        let monitors = pictures.into_iter();
        let monitors = monitors.map(|picture| Monitor::open(picture, &self.handle));
        self.cast = Some(Cast::new(session, monitors.collect::<Result<_>>()?));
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
            cast.close(&self.handle);
        }
    }

    /// Does what is due, and returns how long to wait for the next time.
    fn update(&mut self) -> Result<Duration> {
        self.hear();
        if self.cast.is_none() {
            self.reopen()?;
        }
        let mut wait = REST;
        if let Some(cast) = &mut self.cast {
            match self.canvas.draw(cast) {
                Ok(until) => wait = until,
                Err(reason) => {
                    log!("The desktop's picture has ended: {reason}");
                    self.close_cast();
                    self.canvas.go_black();
                    self.is_lost = true;
                    self.due = Instant::now() + PAUSE;
                }
            }
        }
        self.canvas.send()?;
        Ok(wait)
    }

    fn handle(&mut self, input: Input) -> Result<()> {
        let Some(cast) = &mut self.cast else {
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
            Input::Layout(_)
            | Input::Keymap(_)
            | Input::LayoutInKeymap(_)
            | Input::Characters(_) => self.theirs.learn(&input),
            // The monitor belongs to whoever sits there.
            Input::Resize { .. } | Input::Arrange(_) | Input::CloseApp => {}
            input => cast.handle(input)?,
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
}

/// Together with what wakes it.
struct Joined {
    _sound: Option<Listening>,
    events: EventLoop<'static, WaylandScreen>,
    screen: WaylandScreen,
}

impl Screen for Joined {
    fn streams(&mut self) -> &mut Streams {
        &mut self.screen.canvas.streams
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
        self.screen.canvas.screenshot(path)
    }
}
