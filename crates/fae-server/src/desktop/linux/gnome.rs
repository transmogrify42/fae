//! GNOME's own way for remote desktops. It lets the person's own programs in without asking whoever
//! sits in front of the monitor, so that a desktop can also be shared from far away.

use super::keyboard::Keyboard;
use super::pipewire::Wanted;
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
/// As many as Fae's messages can ask for.
const MOST_MONITORS: usize = 16;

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
    pub mode: String,
    pub scale: f64,
    /// Those that it can have.
    scales: Vec<f64>,
    pub place: (i32, i32),
    pub size: (i32, i32),
}

fn nearest(scales: &[f64], wanted: f64) -> Option<f64> {
    let away = |scale: f64| (scale - wanted).abs();
    let scales = scales.iter().copied();
    scales.min_by(|a, b| away(*a).total_cmp(&away(*b)))
}

/// A session for input, and one for pictures that belongs to it.
pub struct Shared {
    pub gnome: Gnome,
    input: Proxy<'static>,
    cast: Proxy<'static>,
    streams: Vec<Stream>,
    pictures: Vec<Picture>,
    /// What is left for more monitors, if they had to be made before the start.
    prepared: Option<Vec<Stream>>,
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
                    scales: mode.5.clone(),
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
    pub fn own_monitors(&self, made: &[usize]) -> zbus::Result<Vec<Monitor>> {
        Ok(in_order(self.monitors()?, made))
    }

    /// Puts them at these places, until the desktop ends. The first one gets the panel.
    pub fn arrange(&self, places: &[(i32, i32)], made: &[usize]) -> zbus::Result<()> {
        let (number, monitors) = self.look_at_monitors()?;
        let monitors = in_order(monitors, made).into_iter().zip(places);
        let monitors = monitors.map(|(monitor, &place)| {
            let scale = monitor.scale;
            (monitor, place, scale)
        });
        self.apply(number, monitors.collect())
    }

    /// Gives them these places and scales. `number` is GNOME's for how they are now.
    fn apply(&self, number: u32, monitors: Vec<(Monitor, (i32, i32), f64)>) -> zbus::Result<()> {
        const FOR_NOW: u32 = 1;
        const UPRIGHT: u32 = 0;
        let monitors = monitors.into_iter().enumerate();
        let monitors = monitors.map(|(index, (monitor, (x, y), scale))| {
            let shown = vec![(monitor.connector, monitor.mode, Options::new())];
            (x, y, scale, UPRIGHT, index == 0, shown)
        });
        let monitors: Vec<_> = monitors.collect();
        self.main_proxy(MONITORS)?.call(
            "ApplyMonitorsConfig",
            &(number, FOR_NOW, monitors, Options::new()),
        )
    }

    /// Makes things on the only monitor about this large, until the desktop ends. Returns the mode
    /// that it has, and how large they are now.
    pub fn enlarge(&self, wanted: f64) -> zbus::Result<(String, f64)> {
        let (number, mut monitors) = self.look_at_monitors()?;
        let Some(monitor) = monitors.pop() else {
            return Ok((String::new(), wanted));
        };
        let scale = nearest(&monitor.scales, wanted).unwrap_or(monitor.scale);
        let given = (monitor.mode.clone(), scale);
        if scale != monitor.scale {
            self.apply(number, vec![(monitor, (0, 0), scale)])?;
        }
        Ok(given)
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
            prepared: None,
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
        let (send, told) = channel();
        std::thread::spawn(move || {
            let node = added
                .next()
                .map(|signal| signal.body().deserialize::<u32>());
            let _ = send.send(node);
        });
        Ok(Stream {
            name,
            stream,
            told,
            node: None,
            asked: None,
        })
    }

    fn picture(&self, stream: &mut Stream, monitor: Option<Monitor>) -> Result<Picture, Problem> {
        if stream.node.is_none() {
            let told = stream.told.recv_timeout(PATIENCE).ok().flatten();
            stream.node = told.transpose()?;
        }
        let none = || Problem::Other("GNOME gave no picture".into());
        let socket = UnixStream::connect(&self.pipewire).map_err(|reason| {
            Problem::Other(format!(
                "GNOME needs PipeWire to share its picture: {reason}"
            ))
        })?;
        Ok(Picture {
            socket,
            node: stream.node.ok_or_else(none)?,
            place: monitor.as_ref().map_or((0, 0), |monitor| monitor.place),
            size: monitor.map(|monitor| monitor.size),
            can_pause: true,
        })
    }

    /// Lets Fae add monitors, in a desktop that has none of its own.
    /// GNOME 40 and 41 can't make streams `later`. Those that nobody uses are no monitors yet.
    pub fn open_empty(&self, changed: Ping, later: bool) -> Result<Shared, Problem> {
        let mut session = self.begin(changed)?;
        session.is_own = true;
        if !later {
            let streams = (0..MOST_MONITORS).map(|_| session.record_own());
            session.prepared = Some(streams.collect::<Result<_, _>>()?);
        }
        session.input.call::<_, _, ()>("Start", &())?;
        Ok(session)
    }
}

/// GNOME numbers monitors as they come. `made` says which ones of Fae's these are.
fn in_order(mut monitors: Vec<Monitor>, made: &[usize]) -> Vec<Monitor> {
    monitors.sort_by(|one, other| one.serial.cmp(&other.serial));
    let mut monitors: Vec<_> = made.iter().zip(monitors).collect();
    monitors.sort_by_key(|(index, _)| **index);
    monitors.into_iter().map(|(_, monitor)| monitor).collect()
}

/// The picture of a monitor, before it comes.
struct Stream {
    name: OwnedObjectPath,
    stream: Proxy<'static>,
    /// PipeWire's number for it, when GNOME has told it.
    told: Receiver<Option<zbus::Result<u32>>>,
    node: Option<u32>,
    /// What Fae has asked of it.
    asked: Option<Wanted>,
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
        for (monitor, stream) in monitors.into_iter().zip(&mut session.streams) {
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
    /// Returns what to ask of it, too.
    pub fn add_monitor(&mut self, mut wanted: Wanted) -> Result<(Picture, Wanted), Problem> {
        let (mut stream, can_pause) = match &mut self.prepared {
            Some(prepared) => {
                let none = || Problem::Other("GNOME can't have more monitors".into());
                (prepared.pop().ok_or_else(none)?, false)
            }
            None => {
                let stream = self.record_own()?;
                stream.stream.call::<_, _, ()>("Start", &())?;
                (stream, true)
            }
        };
        // GNOME 41 crashes if a stream is used again and nothing about it is new.
        if stream.asked == Some(wanted) {
            wanted.rate += 1;
        }
        stream.asked = Some(wanted);
        let picture = self.gnome.picture(&mut stream, None)?;
        self.streams.push(stream);
        let picture = Picture {
            can_pause,
            ..picture
        };
        Ok((picture, wanted))
    }

    fn record_own(&self) -> Result<Stream, Problem> {
        let name = self.cast.call("RecordVirtual", &(beside(),))?;
        Ok(self.gnome.stream(name)?)
    }

    /// Moves the mouse by nothing.
    pub fn stir_mouse(&self) -> zbus::Result<()> {
        self.input
            .call("NotifyPointerMotionRelative", &(0.0_f64, 0.0_f64))
    }

    /// GNOME 40 and 41 can crash when a monitor gets another size or rate.
    pub fn can_change(&self) -> bool {
        self.prepared.is_none()
    }

    /// Another monitor instead of this one, which is gone when Fae no longer takes its picture.
    pub fn replace_monitor(
        &mut self,
        index: usize,
        wanted: Wanted,
    ) -> Result<(Picture, Wanted), Problem> {
        let new = self.add_monitor(wanted)?;
        let old = self.streams.swap_remove(index);
        if let Some(prepared) = &mut self.prepared {
            // It is the last to be used again, because GNOME may not be done with it yet.
            prepared.insert(0, old);
        }
        Ok(new)
    }

    /// Takes away the last one.
    pub fn remove_monitor(&mut self) -> zbus::Result<()> {
        match (self.streams.pop(), &mut self.prepared) {
            // It is gone when Fae no longer takes its picture.
            (Some(last), Some(prepared)) => prepared.insert(0, last),
            (Some(last), None) => last.stream.call("Stop", &())?,
            (None, _) => {}
        }
        Ok(())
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn things_get_the_nearest_size_that_gnome_can_do() {
        let scales = [1.0, 1.25, 1.333, 1.667];
        assert_eq!(nearest(&scales, 1.3), Some(1.333));
        assert_eq!(nearest(&scales, 2.0), Some(1.667));
        assert_eq!(nearest(&[], 2.0), None);
    }
}
