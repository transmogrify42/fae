//! GNOME's own way for remote desktops. It lets the person's own programs in without asking whoever
//! sits in front of the monitor, so that a desktop can also be shared from far away.

use super::keyboard::Keyboard;
use super::sharing::{Picture, Problem, Session, Spot, Told, Way};
use calloop::ping::Ping;
use rustix::fs::{MemfdFlags, SealFlags, fcntl_add_seals, memfd_create};
use std::collections::HashMap;
use std::error::Error;
use std::fs::File;
use std::io::Write;
use std::os::fd::AsFd;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, channel};
use std::time::Duration;
use zbus::blocking::connection::Builder;
use zbus::blocking::fdo::DBusProxy;
use zbus::blocking::{Connection, Proxy};
use zbus::zvariant::{DynamicType, Fd, OwnedObjectPath, OwnedValue, Value};

type Options<'a> = HashMap<&'a str, Value<'a>>;

const INPUT: &str = "org.gnome.Mutter.RemoteDesktop";
const PICTURE: &str = "org.gnome.Mutter.ScreenCast";
const MONITORS: &str = "org.gnome.Mutter.DisplayConfig";

/// How long GNOME gets to answer.
const PATIENCE: Duration = Duration::from_secs(10);

/// The cursor comes beside the picture, not in it.
const CURSOR_BESIDE: u32 = 2;

/// How far one step of a wheel scrolls, as GNOME counts.
const STEP: f64 = 10.0;

#[derive(Clone)]
pub struct Gnome {
    connection: Connection,
    pipewire: PathBuf,
}

/// Its place and size are as GNOME counts.
pub struct Monitor {
    connector: String,
    /// Those that Fae has added are numbered in this order.
    serial: String,
    mode: String,
    scale: f64,
    pub place: (i32, i32),
    pub size: (i32, i32),
}

/// A session for input, and one for pictures that belongs to it.
pub struct Shared {
    pub gnome: Gnome,
    input: Proxy<'static>,
    cast: Proxy<'static>,
    streams: Vec<Stream>,
    pictures: Vec<Picture>,
    /// Whether all monitors are Fae's.
    is_own: bool,
    has_ended: Arc<AtomicBool>,
}

impl Gnome {
    /// Of a desktop that Fae has started.
    pub fn new(connection: Connection, pipewire: PathBuf) -> Self {
        Self {
            connection,
            pipewire,
        }
    }

    /// None if another desktop is on that session bus.
    pub fn find(bus: &str, folder: &str) -> Option<Self> {
        let bus = Builder::address(bus).ok()?.method_timeout(PATIENCE);
        let connection = bus.build().ok()?;
        let names = DBusProxy::new(&connection).ok()?;
        let is_there = names.name_has_owner(PICTURE.try_into().ok()?).ok()?;
        is_there.then(|| Self {
            connection,
            pipewire: Path::new(folder).join("pipewire-0"),
        })
    }

    fn proxy(
        &self,
        name: &'static str,
        path: OwnedObjectPath,
        of: &str,
    ) -> zbus::Result<Proxy<'static>> {
        Proxy::new(&self.connection, name, path, format!("{name}{of}"))
    }

    fn main_proxy(&self, name: &'static str) -> zbus::Result<Proxy<'static>> {
        let path = format!("/{}", name.replace('.', "/"));
        self.proxy(name, path.try_into()?, "")
    }

    /// Those that are on.
    pub fn monitors(&self) -> zbus::Result<Vec<Monitor>> {
        Ok(self.look_at_monitors()?.1)
    }

    /// Also returns GNOME's number for this state of them.
    fn look_at_monitors(&self) -> zbus::Result<(u32, Vec<Monitor>)> {
        type Name = (String, String, String, String);
        type Details = HashMap<String, OwnedValue>;
        type Mode = (String, i32, i32, f64, f64, Vec<f64>, Details);
        type Known = (Name, Vec<Mode>, Details);
        type Place = (i32, i32, f64, u32, bool, Vec<Name>, Details);
        type State = (u32, Vec<Known>, Vec<Place>, Details);
        let state = self.main_proxy(MONITORS)?;
        let (number, known, places, details): State = state.call("GetCurrentState", &())?;
        // Otherwise, GNOME counts in the monitors' own pixels.
        let mode = details.get("layout-mode").map(|mode| &**mode);
        let is_scaled = matches!(mode, Some(Value::U32(1)));
        let monitors = places
            .into_iter()
            .filter_map(|(x, y, scale, turned, _, names, _)| {
                // Several can show the same.
                let name = names.into_iter().next()?;
                let (_, modes, _) = known.iter().find(|(other, ..)| *other == name)?;
                let mode = modes
                    .iter()
                    .find(|mode| mode.6.contains_key("is-current"))?;
                let per_unit = if is_scaled { scale } else { 1.0 };
                let units = |pixels: i32| (f64::from(pixels) / per_unit).round() as i32;
                let (width, height) = (units(mode.1), units(mode.2));
                let is_sideways = turned % 2 == 1;
                Some(Monitor {
                    connector: name.0,
                    serial: name.3,
                    mode: mode.0.clone(),
                    scale,
                    place: (x, y),
                    size: if is_sideways {
                        (height, width)
                    } else {
                        (width, height)
                    },
                })
            });
        Ok((number, monitors.collect()))
    }

    /// Those of a desktop that only has Fae's, in the order in which they came.
    pub fn own_monitors(&self) -> zbus::Result<Vec<Monitor>> {
        Ok(in_order(self.monitors()?))
    }

    /// Puts them at these places, until the desktop ends. The first one gets the panel.
    pub fn arrange(&self, places: &[(i32, i32)]) -> zbus::Result<()> {
        const FOR_NOW: u32 = 1;
        const UPRIGHT: u32 = 0;
        let (number, monitors) = self.look_at_monitors()?;
        let monitors = in_order(monitors).into_iter().zip(places).enumerate();
        let monitors = monitors.map(|(index, (monitor, (x, y)))| {
            let shown = vec![(monitor.connector, monitor.mode, Options::new())];
            (*x, *y, monitor.scale, UPRIGHT, index == 0, shown)
        });
        let monitors: Vec<_> = monitors.collect();
        self.main_proxy(MONITORS)?.call(
            "ApplyMonitorsConfig",
            &(number, FOR_NOW, monitors, Options::new()),
        )
    }

    /// Calls `changed` whenever a monitor does, also when someone chooses another scale.
    pub fn watch_monitors(&self, changed: impl Fn() + Send + 'static) -> zbus::Result<()> {
        let mut changes = (self.main_proxy(MONITORS)?).receive_signal("MonitorsChanged")?;
        std::thread::spawn(move || {
            while changes.next().is_some() {
                changed();
            }
        });
        Ok(())
    }

    /// Nothing is shared before `Start`.
    fn begin(&self, changed: Ping) -> Result<Shared, Problem> {
        let path = self.main_proxy(INPUT)?.call("CreateSession", &())?;
        let input = self.proxy(INPUT, path, ".Session")?;
        let mut ends = input.receive_signal("Closed")?;
        let id: String = input.get_property("SessionId")?;
        let options = Options::from([("remote-desktop-session-id", id.into())]);
        let path = self
            .main_proxy(PICTURE)?
            .call("CreateSession", &(options,))?;
        let cast = self.proxy(PICTURE, path, ".Session")?;
        let has_ended = Arc::<AtomicBool>::default();
        let session = Shared {
            gnome: self.clone(),
            input,
            cast,
            streams: Vec::new(),
            pictures: Vec::new(),
            is_own: false,
            has_ended: Arc::clone(&has_ended),
        };
        std::thread::spawn(move || {
            if ends.next().is_some() {
                has_ended.store(true, Ordering::Relaxed);
                changed.ping();
            }
        });
        Ok(session)
    }

    fn stream(&self, name: OwnedObjectPath) -> zbus::Result<Stream> {
        let stream = self.proxy(PICTURE, name.clone(), ".Stream")?;
        let mut added = stream.receive_signal("PipeWireStreamAdded")?;
        let (send, node) = channel();
        std::thread::spawn(move || {
            let node = added
                .next()
                .map(|signal| signal.body().deserialize::<u32>());
            let _ = send.send(node);
        });
        Ok(Stream { name, stream, node })
    }

    fn picture(&self, stream: &Stream, monitor: Option<Monitor>) -> Result<Picture, Problem> {
        let node = stream.node.recv_timeout(PATIENCE).ok().flatten();
        let none = || Problem::Other("GNOME gave no picture".into());
        let socket = UnixStream::connect(&self.pipewire).map_err(|reason| {
            Problem::Other(format!(
                "GNOME needs PipeWire to share its picture: {reason}"
            ))
        })?;
        Ok(Picture {
            socket,
            node: node.ok_or_else(none)??,
            place: monitor.as_ref().map_or((0, 0), |monitor| monitor.place),
            size: monitor.map(|monitor| monitor.size),
        })
    }

    /// Lets Fae add monitors, in a desktop that has none of its own.
    pub fn open_empty(&self, changed: Ping) -> Result<Shared, Problem> {
        let mut session = self.begin(changed)?;
        session.is_own = true;
        session.input.call::<_, _, ()>("Start", &())?;
        Ok(session)
    }
}

fn in_order(mut monitors: Vec<Monitor>) -> Vec<Monitor> {
    monitors.sort_by(|one, other| one.serial.cmp(&other.serial));
    monitors
}

/// The picture of a monitor, before it comes.
struct Stream {
    name: OwnedObjectPath,
    stream: Proxy<'static>,
    /// PipeWire's number for it, when GNOME has told it.
    node: Receiver<Option<zbus::Result<u32>>>,
}

impl Way for Gnome {
    fn open(&self, changed: Ping) -> Result<Box<dyn Session>, Problem> {
        let mut session = self.begin(changed)?;
        let monitors = self.monitors()?;
        for monitor in &monitors {
            let how = (monitor.connector.as_str(), beside());
            let name = session.cast.call("RecordMonitor", &how)?;
            session.streams.push(self.stream(name)?);
        }
        session.input.call::<_, _, ()>("Start", &())?;
        for (monitor, stream) in monitors.into_iter().zip(&session.streams) {
            let picture = self.picture(stream, Some(monitor))?;
            session.pictures.push(picture);
        }
        Ok(Box::new(session))
    }
}

fn beside() -> Options<'static> {
    Options::from([("cursor-mode", CURSOR_BESIDE.into())])
}

/// For a desktop whose monitors are all Fae's.
impl Shared {
    /// It is as large as the picture that Fae takes of it.
    pub fn add_monitor(&mut self) -> Result<Picture, Problem> {
        let name = self.cast.call("RecordVirtual", &(beside(),))?;
        let stream = self.gnome.stream(name)?;
        stream.stream.call::<_, _, ()>("Start", &())?;
        let picture = self.gnome.picture(&stream, None)?;
        self.streams.push(stream);
        Ok(picture)
    }

    /// Moves the mouse by nothing.
    pub fn stir_mouse(&self) -> zbus::Result<()> {
        self.input
            .call("NotifyPointerMotionRelative", &(0.0_f64, 0.0_f64))
    }

    /// Takes away the last one.
    pub fn remove_monitor(&mut self) -> zbus::Result<()> {
        match self.streams.pop() {
            Some(last) => last.stream.call("Stop", &()),
            None => Ok(()),
        }
    }

    /// GNOME can do that since version 50.
    pub fn takes_keymaps(&self) -> bool {
        let can: zbus::Result<OwnedValue> = self.input.get_property("KeymapCapabilities");
        can.is_ok()
    }

    /// Waits until GNOME uses it, because the next key may need it.
    fn set_keymap(&self, keymap: &str) -> Result<(), Box<dyn Error>> {
        const OF_XKB: u32 = 0;
        const VERSION_1: u32 = 1;
        let file = memfd_create("keymap", MemfdFlags::CLOEXEC | MemfdFlags::ALLOW_SEALING)?;
        let mut file = File::from(file);
        file.write_all(keymap.as_bytes())?;
        // It is read as a text of C.
        file.write_all(&[0])?;
        fcntl_add_seals(
            &file,
            SealFlags::GROW | SealFlags::SHRINK | SealFlags::WRITE,
        )?;
        let how = Options::from([
            ("keymap-type", OF_XKB.into()),
            ("xkb-keymap-format", VERSION_1.into()),
            ("xkb-keymap", Fd::from(file.as_fd()).into()),
        ]);
        Ok(self.input.call("SetKeymap", &(how,))?)
    }
}

impl Keyboard for Shared {
    fn load(&mut self, keymap: &str) -> bool {
        self.set_keymap(keymap)
            .inspect_err(|reason| log!("GNOME can't use a keyboard layout: {reason}"))
            .is_ok()
    }

    fn choose(&mut self, layout: u8) {
        let layout = u32::from(layout);
        let chosen: Told = self.input.call("SetKeymapLayoutIndex", &(layout,));
        if let Err(reason) = chosen {
            log!("GNOME can't change the keyboard layout: {reason}");
        }
    }

    fn press(&mut self, code: u16, down: bool) {
        // This only fails if GNOME has ended.
        let _ = self.press_key(code, down);
    }
}

impl Shared {
    fn tell(&self, what: &str, how: &(impl serde::Serialize + DynamicType)) -> Told {
        self.input.call_noreply(what, how)
    }

    /// GNOME counts pixels on monitors that it shares, but not on those that it has made for Fae.
    fn find(&self, spot: Spot) -> (&str, f64, f64) {
        let (x, y) = if self.is_own { spot.units } else { spot.pixels };
        (self.streams[spot.picture].name.as_str(), x, y)
    }
}

impl Session for Shared {
    fn pictures(&mut self) -> Vec<Picture> {
        std::mem::take(&mut self.pictures)
    }

    fn has_ended(&self) -> bool {
        self.has_ended.load(Ordering::Relaxed)
    }

    fn press_symbol(&self, symbol: u32, down: bool) -> Told {
        self.tell("NotifyKeyboardKeysym", &(symbol, down))
    }

    fn press_key(&self, code: u16, down: bool) -> Told {
        self.tell("NotifyKeyboardKeycode", &(u32::from(code), down))
    }

    fn press_button(&self, code: u16, down: bool) -> Told {
        self.tell("NotifyPointerButton", &(i32::from(code), down))
    }

    fn move_to(&self, spot: Spot) -> Told {
        self.tell("NotifyPointerMotionAbsolute", &self.find(spot))
    }

    fn turn_wheel(&self, is_across: bool, steps: i32) -> Told {
        self.tell("NotifyPointerAxisDiscrete", &(u32::from(is_across), steps))
    }

    fn scroll(&self, x: f64, y: f64) -> Told {
        self.tell("NotifyPointerAxis", &(x * STEP, y * STEP, 0_u32))
    }

    fn put_finger(&self, finger: u32, spot: Spot) -> Told {
        let (name, x, y) = self.find(spot);
        self.tell("NotifyTouchDown", &(name, finger, x, y))
    }

    fn move_finger(&self, finger: u32, spot: Spot) -> Told {
        let (name, x, y) = self.find(spot);
        self.tell("NotifyTouchMotion", &(name, finger, x, y))
    }

    fn lift_finger(&self, finger: u32) -> Told {
        self.tell("NotifyTouchUp", &(finger,))
    }

    /// GNOME only makes one when a finger touches, and programs miss that touch. So this is one that
    /// nobody needs, in a corner where nothing is.
    fn make_touch_screen(&self, corner: Spot) -> zbus::Result<bool> {
        self.put_finger(0, corner)?;
        self.lift_finger(0)?;
        Ok(true)
    }
}

impl Drop for Shared {
    fn drop(&mut self) {
        // It may have ended already.
        let _ = self.tell("Stop", &());
    }
}
