//! Tells a desktop of Fae's own that its picture is on several monitors. New versions of Xwayland
//! show it on one. But X11 lets anyone say how a picture is divided, and programs then treat each
//! part as a monitor.

use super::Size;
use super::input::Input;
use super::viewers::Viewers;
use super::x_display::XDisplay;
use calloop::channel;
use fae_protocol::Monitor;
use std::error::Error;
use std::path::Path;
use std::process::Command;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};
use x11rb::connection::Connection;
use x11rb::protocol::randr::{ConnectionExt as _, MonitorInfo, Output};
use x11rb::protocol::xproto::{Atom, AtomEnum, ConnectionExt as _, PropMode, Window};
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as _;
use x11rb::{CURRENT_TIME, NONE};

/// These only see the monitors that Xwayland shows itself. More would make them choose another size.
const TRUST_XWAYLAND: [&str; 4] = ["GNOME Shell", "Mutter", "Muffin", "KWin"];

/// Settings that Xfce has for new monitors unless people choose others. It would ask about each.
const FOR_XFCE: &str = include_str!("displays.xml");

const KNOWN: &[u8] = b"_FAE_KNOWN";

const NO_MONITOR: &str = "Xwayland has no monitor";

type Result<T> = std::result::Result<T, Box<dyn Error>>;

/// How long Xwayland can take for another size, the desktop to start, and how often to look.
const PATIENCE: Duration = Duration::from_secs(2);
const START: Duration = Duration::from_secs(30);
const LOOK: Duration = Duration::from_millis(10);
const PAUSE: Duration = Duration::from_millis(100);

/// How wide a pixel is with 96 of them per inch, which is what programs expect.
const MILLIMETERS: f32 = 25.4 / 96.0;

/// Lets the desktop take new monitors without a question.
pub fn prepare(command: &mut Command, folder: &Path) -> Result<()> {
    let settings = folder.join("settings");
    let place = settings.join("xfce4/xfconf/xfce-perchannel-xml");
    std::fs::create_dir_all(&place)?;
    std::fs::write(place.join("displays.xml"), FOR_XFCE)?;
    let others = std::env::var_os("XDG_CONFIG_DIRS").filter(|others| !others.is_empty());
    let others = others.unwrap_or_else(|| "/etc/xdg".into());
    let all = [settings].into_iter().chain(std::env::split_paths(&others));
    command.env("XDG_CONFIG_DIRS", std::env::join_paths(all)?);
    Ok(())
}

/// What the desktop should be.
#[derive(Clone)]
pub struct Wish {
    pub size: Size,
    /// How it is divided. Empty if there is only one monitor.
    pub monitors: Vec<Monitor>,
}

impl Wish {
    /// What a viewer wants. None if it is about something else.
    pub fn of(input: &Input) -> Option<Self> {
        match input {
            Input::Resize { width, height, .. } => Some(Self {
                size: Size::nearest((*width).into(), (*height).into()),
                monitors: Vec::new(),
            }),
            Input::Arrange(monitors) => {
                let (width, height) = Monitor::whole(monitors);
                let size = Size::nearest(width.into(), height.into());
                // Otherwise they are more than a desktop can have, and it stays in one piece.
                let fits = monitors.len() > 1 && (size.width, size.height) == (width, height);
                let monitors = if fits { monitors.clone() } else { Vec::new() };
                Some(Self { size, monitors })
            }
            _ => None,
        }
    }
}

/// What the thread needs from the desktop.
pub enum Need {
    /// Another size.
    Size(Wish),
    /// Names for this many monitors.
    Names(u32),
    /// Another size at the start, before anyone has connected.
    Room(Size),
}

/// Does it on a thread of its own, because the desktop has to answer Xwayland meanwhile.
pub struct Monitors(Sender<News>);

enum News {
    Wanted(Wish),
    /// The desktop has another size.
    Resized,
}

impl Monitors {
    pub fn start(
        display: &XDisplay,
        viewers: Viewers,
        size: Size,
        ask: channel::Sender<Need>,
    ) -> Result<Self> {
        let (sender, news) = mpsc::channel();
        let connection = display.connect()?;
        connection.randr_query_version(1, 5)?.reply()?;
        let root = connection.setup().roots[0].root;
        let mut thread = Thread {
            connection,
            root,
            viewers,
            ask,
            last: Wish {
                size,
                monitors: Vec::new(),
            },
            manager: None,
            started: Instant::now(),
        };
        std::thread::Builder::new()
            .name("monitors".into())
            .spawn(move || thread.run(&news))?;
        Ok(Self(sender))
    }

    pub fn set(&self, wish: Wish) {
        // This only fails if the thread has ended.
        let _ = self.0.send(News::Wanted(wish));
    }

    pub fn has_resized(&self) {
        let _ = self.0.send(News::Resized);
    }
}

struct Thread {
    connection: RustConnection,
    root: Window,
    viewers: Viewers,
    ask: channel::Sender<Need>,
    last: Wish,
    /// The window manager, once the desktop has started.
    manager: Option<Manager>,
    started: Instant,
}

impl Thread {
    fn run(&mut self, news: &Receiver<News>) {
        loop {
            let first = if self.manager.is_some() {
                news.recv().map_err(RecvTimeoutError::from)
            } else {
                news.recv_timeout(PAUSE)
            };
            if let Err(RecvTimeoutError::Disconnected) = first {
                return;
            }
            // Only the newest wish counts.
            let mut wish = None;
            let mut has_resized = false;
            for one in first.into_iter().chain(news.try_iter()) {
                match one {
                    News::Wanted(new) => wish = Some(new),
                    News::Resized => has_resized = true,
                }
            }
            let is_new = wish.is_some();
            if let Some(wish) = wish {
                self.last = wish;
            } else if has_resized && let Err(reason) = self.look_at_size() {
                log!("Can't find out the desktop's size: {reason}");
            }
            let has_started = self.manager.is_none() && self.look_for_manager();
            // Some desktops choose a size of their own when they start.
            if (is_new || has_started)
                && let Err(reason) = self.fulfil()
            {
                log!("Can't change the desktop's monitors: {reason}");
            }
        }
    }

    /// The desktop may have changed its size itself. If someone chose that in its settings, it stays.
    /// But a desktop that has crashed and starts again takes the largest size there is.
    fn look_at_size(&mut self) -> Result<()> {
        let Some(manager) = &self.manager else {
            return Ok(());
        };
        let picture = self.connection.get_geometry(self.root)?.reply()?;
        if (picture.width, picture.height) == (self.last.size.width, self.last.size.height) {
            return Ok(());
        }
        let now = window_manager(&self.connection, self.root).ok();
        if now.is_some_and(|now| now.is_known) {
            self.last = Wish {
                size: Size::nearest(picture.width.into(), picture.height.into()),
                monitors: Vec::new(),
            };
        } else if manager.is_known {
            self.manager = None;
            self.started = Instant::now();
        }
        Ok(())
    }

    /// Returns whether the desktop has just started.
    fn look_for_manager(&mut self) -> bool {
        // An error only means that the window manager is not quite there.
        self.manager = window_manager(&self.connection, self.root)
            .and_then(|manager| manager.remember(&self.connection))
            .ok();
        if self.manager.is_none() && self.started.elapsed() > START {
            // Some desktops have none.
            self.manager = Some(Manager {
                window: NONE,
                name: String::new(),
                is_known: false,
            });
        }
        self.manager.is_some()
    }

    fn fulfil(&self) -> Result<()> {
        // Programs may only look once all of it is done.
        self.connection.grab_server()?.check()?;
        let done = self.resize().and_then(|()| {
            // Clients can show the parts where they belong, even if programs don't know them.
            self.viewers.set_monitors(self.last.monitors.clone());
            self.divide()
        });
        // Xwayland doesn't tell about all of it either.
        let told = self.announce();
        self.connection.ungrab_server()?.check()?;
        done.and(told)
    }

    fn divide(&self) -> Result<()> {
        // That has to wait until the desktop has started.
        let Some(manager) = &self.manager else {
            return Ok(());
        };
        if TRUST_XWAYLAND
            .iter()
            .any(|name| manager.name.contains(name))
        {
            return Ok(());
        }
        let monitors = &self.last.monitors;
        self.ask.send(Need::Names(monitors.len() as u32))?;
        let changes = Changes::new(&self.connection, self.root, monitors.len())?;
        changes.remove_all()?;
        if !changes.is_done {
            for (index, monitor) in monitors.iter().enumerate() {
                changes.add(index, monitor)?;
            }
        }
        Ok(())
    }

    /// X servers don't tell programs about any of this. They do when the main monitor changes, and
    /// then programs look at all of them again.
    fn announce(&self) -> Result<()> {
        let known = self
            .connection
            .randr_get_screen_resources_current(self.root)?;
        let main = *known.reply()?.outputs.first().ok_or(NO_MONITOR)?;
        for output in [NONE, main] {
            self.connection
                .randr_set_output_primary(self.root, output)?;
        }
        Ok(())
    }

    /// Makes Xwayland take the size.
    fn resize(&self) -> Result<()> {
        let wanted = (self.last.size.width, self.last.size.height);
        self.ask.send(Need::Size(self.last.clone()))?;
        let started = Instant::now();
        loop {
            let picture = self.connection.get_geometry(self.root)?.reply()?;
            if (picture.width, picture.height) == wanted {
                return self.keep_size();
            }
            if started.elapsed() > PATIENCE {
                return Err("Xwayland keeps its size".into());
            }
            std::thread::sleep(LOOK);
        }
    }

    /// Sets the size that there is, as a program would. Otherwise some desktops believe that
    /// someone has plugged in a new monitor, and change it to the size they like best.
    fn keep_size(&self) -> Result<()> {
        let connection = &self.connection;
        let known = connection
            .randr_get_screen_resources_current(self.root)?
            .reply()?;
        let time = known.config_timestamp;
        let monitor = *known.crtcs.first().ok_or(NO_MONITOR)?;
        let now = connection.randr_get_crtc_info(monitor, time)?.reply()?;
        connection
            .randr_set_crtc_config(
                monitor,
                CURRENT_TIME,
                time,
                now.x,
                now.y,
                now.mode,
                now.rotation,
                &now.outputs,
            )?
            .reply()?;
        Ok(())
    }
}

struct Manager {
    window: Window,
    /// What it calls itself.
    name: String,
    /// Whether it is the one from before, and not one that has started since.
    is_known: bool,
}

impl Manager {
    /// Marks its window. The number of the window doesn't help, because the next one can get it too.
    fn remember(self, connection: &RustConnection) -> Result<Self> {
        let name = connection.intern_atom(false, KNOWN)?.reply()?.atom;
        connection
            .change_property8(PropMode::REPLACE, self.window, name, AtomEnum::STRING, b"1")?
            .check()?;
        Ok(Self {
            is_known: true,
            ..self
        })
    }
}

fn window_manager(connection: &RustConnection, root: Window) -> Result<Manager> {
    let read = |window, name: &[u8]| -> Result<Vec<u8>> {
        let name = connection.intern_atom(false, name)?.reply()?.atom;
        let value = connection.get_property(false, window, name, AtomEnum::ANY, 0, 64)?;
        Ok(value.reply()?.value)
    };
    let window = read(root, b"_NET_SUPPORTING_WM_CHECK")?;
    let window = window.try_into().map_err(|_| "there is none")?;
    let window = u32::from_ne_bytes(window);
    let name = read(window, b"_NET_WM_NAME")?;
    Ok(Manager {
        window,
        name: String::from_utf8_lossy(&name).into_owned(),
        is_known: !read(window, KNOWN)?.is_empty(),
    })
}

struct Changes<'a> {
    connection: &'a RustConnection,
    root: Window,
    /// What Xwayland calls its monitors. The first one shows the whole picture, and the others
    /// only have a name.
    names: Vec<Output>,
    /// Whether each shows its part already.
    is_done: bool,
}

impl<'a> Changes<'a> {
    fn new(connection: &'a RustConnection, root: Window, count: usize) -> Result<Self> {
        let started = Instant::now();
        loop {
            let known = connection
                .randr_get_screen_resources_current(root)?
                .reply()?;
            let mut shown = 0;
            for output in &known.outputs {
                let output = connection.randr_get_output_info(*output, known.config_timestamp)?;
                shown += usize::from(output.reply()?.crtc != NONE);
            }
            if known.outputs.len() >= count.max(1) {
                return Ok(Self {
                    connection,
                    root,
                    names: known.outputs,
                    is_done: count > 1 && shown >= count,
                });
            }
            if started.elapsed() > PATIENCE {
                return Err("Xwayland has too few".into());
            }
            std::thread::sleep(LOOK);
        }
    }

    /// Those that someone has added, so that there is only Xwayland's own again.
    fn remove_all(&self) -> Result<()> {
        let there = self.connection.randr_get_monitors(self.root, true)?;
        for monitor in there.reply()?.monitors {
            if !monitor.automatic {
                self.connection
                    .randr_delete_monitor(self.root, monitor.name)?;
            }
        }
        Ok(())
    }

    fn add(&self, index: usize, monitor: &Monitor) -> Result<()> {
        if index > 0 {
            self.stop_being_headset(self.names[index])?;
        }
        // It can't be that of Xwayland's own one.
        let name = format!("Fae-{}", index + 1);
        let name: Atom = (self.connection)
            .intern_atom(false, name.as_bytes())?
            .reply()?
            .atom;
        let millimeters = |pixels: u16| (f32::from(pixels) * MILLIMETERS).round() as u32;
        let info = MonitorInfo {
            name,
            primary: index == 0,
            automatic: false,
            x: i16::try_from(monitor.x)?,
            y: i16::try_from(monitor.y)?,
            width: monitor.width,
            height: monitor.height,
            width_in_millimeters: millimeters(monitor.width),
            height_in_millimeters: millimeters(monitor.height),
            // Many programs only see monitors that have one of these.
            outputs: vec![self.names[index]],
        };
        self.connection
            .randr_set_monitor(self.root, info)?
            .check()?;
        Ok(())
    }

    /// Programs don't use headsets as monitors.
    fn stop_being_headset(&self, output: Output) -> Result<()> {
        let property = self.connection.intern_atom(false, b"non-desktop")?;
        self.connection
            .randr_change_output_property(
                output,
                property.reply()?.atom,
                AtomEnum::INTEGER.into(),
                32,
                PropMode::REPLACE,
                1,
                &0_u32.to_ne_bytes(),
            )?
            .check()?;
        Ok(())
    }
}
