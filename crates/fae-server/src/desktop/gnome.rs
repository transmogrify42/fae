//! GNOME's own way for remote desktops. It lets the person's own programs in without asking whoever
//! sits in front of the monitor, so that a desktop can also be shared from far away.

use super::sharing::{Picture, Problem, Session, Spot, Told, Way};
use calloop::ping::Ping;
use std::collections::HashMap;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::channel;
use std::time::Duration;
use zbus::blocking::connection::Builder;
use zbus::blocking::fdo::DBusProxy;
use zbus::blocking::{Connection, Proxy};
use zbus::zvariant::{DynamicType, OwnedObjectPath, OwnedValue, Value};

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

pub struct Gnome {
    connection: Connection,
    pipewire: PathBuf,
}

/// Its place and size are as GNOME counts.
struct Monitor {
    connector: String,
    place: (i32, i32),
    size: (i32, i32),
}

struct Shared {
    input: Proxy<'static>,
    has_ended: Arc<AtomicBool>,
    pictures: Vec<Picture>,
    names: Vec<OwnedObjectPath>,
}

impl Gnome {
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
    fn monitors(&self) -> zbus::Result<Vec<Monitor>> {
        type Name = (String, String, String, String);
        type Details = HashMap<String, OwnedValue>;
        type Mode = (String, i32, i32, f64, f64, Vec<f64>, Details);
        type Known = (Name, Vec<Mode>, Details);
        type Place = (i32, i32, f64, u32, bool, Vec<Name>, Details);
        type State = (u32, Vec<Known>, Vec<Place>, Details);
        let state = self.main_proxy(MONITORS)?;
        let (_, known, places, details): State = state.call("GetCurrentState", &())?;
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
                let scale = if is_scaled { scale } else { 1.0 };
                let units = |pixels: i32| (f64::from(pixels) / scale).round() as i32;
                let (width, height) = (units(mode.1), units(mode.2));
                let is_sideways = turned % 2 == 1;
                Some(Monitor {
                    connector: name.0,
                    place: (x, y),
                    size: if is_sideways {
                        (height, width)
                    } else {
                        (width, height)
                    },
                })
            });
        Ok(monitors.collect())
    }
}

impl Way for Gnome {
    fn open(&self, changed: Ping) -> Result<Box<dyn Session>, Problem> {
        let path = self.main_proxy(INPUT)?.call("CreateSession", &())?;
        let input = self.proxy(INPUT, path, ".Session")?;
        let mut ends = input.receive_signal("Closed")?;
        let id: String = input.get_property("SessionId")?;
        let options = Options::from([("remote-desktop-session-id", id.into())]);
        let path = self
            .main_proxy(PICTURE)?
            .call("CreateSession", &(options,))?;
        let pictures = self.proxy(PICTURE, path, ".Session")?;
        let mut waits = Vec::new();
        for monitor in self.monitors()? {
            let options = Options::from([("cursor-mode", CURSOR_BESIDE.into())]);
            let how = (monitor.connector.as_str(), options);
            let name: OwnedObjectPath = pictures.call("RecordMonitor", &how)?;
            let stream = self.proxy(PICTURE, name.clone(), ".Stream")?;
            let mut added = stream.receive_signal("PipeWireStreamAdded")?;
            let (send, node) = channel();
            std::thread::spawn(move || {
                let node = added
                    .next()
                    .map(|signal| signal.body().deserialize::<u32>());
                let _ = send.send(node);
            });
            waits.push((monitor, name, node));
        }
        let mut session = Shared {
            input,
            has_ended: Arc::default(),
            pictures: Vec::new(),
            names: Vec::new(),
        };
        let has_ended = Arc::clone(&session.has_ended);
        std::thread::spawn(move || {
            if ends.next().is_some() {
                has_ended.store(true, Ordering::Relaxed);
                changed.ping();
            }
        });
        session.input.call::<_, _, ()>("Start", &())?;
        for (monitor, name, node) in waits {
            let node = node.recv_timeout(PATIENCE).ok().flatten();
            let none = || Problem::Other("GNOME gave no picture".into());
            let socket = UnixStream::connect(&self.pipewire).map_err(|reason| {
                Problem::Other(format!(
                    "GNOME needs PipeWire to share its picture: {reason}"
                ))
            })?;
            session.names.push(name);
            session.pictures.push(Picture {
                socket,
                node: node.ok_or_else(none)??,
                place: monitor.place,
                size: Some(monitor.size),
            });
        }
        Ok(Box::new(session))
    }
}

impl Shared {
    fn tell(&self, what: &str, how: &(impl serde::Serialize + DynamicType)) -> Told {
        self.input.call_noreply(what, how)
    }

    /// GNOME wants pixels.
    fn find(&self, spot: Spot) -> (&str, f64, f64) {
        let (x, y) = spot.pixels;
        (self.names[spot.picture].as_str(), x, y)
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
}

impl Drop for Shared {
    fn drop(&mut self) {
        // It may have ended already.
        let _ = self.tell("Stop", &());
    }
}
