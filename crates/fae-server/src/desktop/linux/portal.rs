//! Asks a Wayland desktop for its picture and lets it do what people do, through the portal that
//! desktops have in common for this. Fae doesn't need to know which desktop it is.
//!
//! The first time, the desktop asks whoever sits in front of it. It gives Fae a token then, so
//! that nobody has to agree again.

use super::records::Record;
use super::sharing::{Picture, Problem, Session, Spot, Told, Way};
use calloop::ping::Ping;
use std::collections::HashMap;
use std::io::Write;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::{RecvTimeoutError, channel};
use std::time::Duration;
use zbus::blocking::connection::Builder;
use zbus::blocking::{Connection, Proxy};
use zbus::zvariant::{DynamicType, ObjectPath, OwnedFd, OwnedObjectPath, OwnedValue, Value};

type Options<'a> = HashMap<&'a str, Value<'a>>;
type Details = HashMap<String, OwnedValue>;

const NAME: &str = "org.freedesktop.portal.Desktop";
const PATH: &str = "/org/freedesktop/portal/desktop";
const INPUT: &str = "org.freedesktop.portal.RemoteDesktop";
const PICTURE: &str = "org.freedesktop.portal.ScreenCast";
const REQUEST: &str = "org.freedesktop.portal.Request";
const SESSION: &str = "org.freedesktop.portal.Session";

/// The file for the token.
const TOKEN: &str = "portal-token";

/// How long the desktop gets for each step.
const PATIENCE: Duration = Duration::from_secs(10);

/// How long people get to agree.
const TO_AGREE: Duration = Duration::from_secs(120);

/// Say what this waits for after this long. With a token, it is much faster.
const SILENCE: Duration = Duration::from_secs(2);

/// How far one step of a wheel scrolls, as the desktop counts.
const STEP: f64 = 10.0;

pub struct Portal {
    connection: Connection,
    record: Record,
}

/// Ends when it is dropped.
struct Shared {
    input: Proxy<'static>,
    path: OwnedObjectPath,
    has_ended: Arc<AtomicBool>,
    pictures: Vec<Picture>,
    nodes: Vec<u32>,
}

impl Portal {
    /// None if there is no portal on that session bus.
    pub fn find(bus: &str, record: &Record) -> Option<Self> {
        let bus = Builder::address(bus).ok()?.method_timeout(PATIENCE);
        let portal = Self {
            connection: bus.build().ok()?,
            record: record.clone(),
        };
        // Asking starts it.
        let version = portal.proxy(INPUT).ok()?.get_property::<u32>("version");
        version.is_ok().then_some(portal)
    }

    fn proxy(&self, interface: &'static str) -> zbus::Result<Proxy<'static>> {
        Proxy::new(&self.connection, NAME, PATH, interface)
    }

    /// Asks for something that the desktop answers later.
    fn ask(
        &self,
        patience: Duration,
        ask: impl FnOnce(&str) -> zbus::Result<OwnedObjectPath>,
    ) -> Result<Details, Problem> {
        static COUNT: AtomicU32 = AtomicU32::new(0);
        let token = format!("fae{}", COUNT.fetch_add(1, Ordering::Relaxed));
        // The answer can come at once, so listen for it first.
        let me = self
            .connection
            .unique_name()
            .map_or("", |name| name.as_str());
        let me = me.trim_start_matches(':').replace('.', "_");
        let path = format!("{PATH}/request/{me}/{token}");
        let request = Proxy::new(&self.connection, NAME, path, REQUEST)?;
        let mut answers = request.receive_signal("Response")?;
        ask(&token)?;
        let (send, answer) = channel();
        std::thread::spawn(move || {
            let _ = send.send(answers.next());
        });
        let answer_within = |time| match answer.recv_timeout(time) {
            Ok(answer) => Some(answer),
            Err(RecvTimeoutError::Timeout) => None,
            Err(RecvTimeoutError::Disconnected) => Some(None),
        };
        let answer = answer_within(SILENCE.min(patience)).or_else(|| {
            if patience > PATIENCE {
                super::tell("Agree on the computer's own monitor that Fae may share it");
            }
            answer_within(patience)
        });
        let Some(Some(answer)) = answer else {
            let _ = request.call_noreply("Close", &());
            return Err(Problem::Other("The desktop did not answer".into()));
        };
        match answer.body().deserialize()? {
            (0_u32, details) => Ok(details),
            (1, _) => Err(Problem::Refused),
            _ => Err(Problem::Other("The desktop can't be shared now".into())),
        }
    }
}

impl Way for Portal {
    fn open(&self, changed: Ping) -> Result<Box<dyn Session>, Problem> {
        const MONITORS: u32 = 1;
        const ALL_DEVICES: u32 = 7;
        const CURSOR_IN_PICTURE: u32 = 2;
        const CURSOR_BESIDE: u32 = 4;
        const UNTIL_TAKEN_BACK: u32 = 2;
        let input = self.proxy(INPUT)?;
        let pictures = self.proxy(PICTURE)?;
        let made = self.ask(PATIENCE, |token| {
            let mut options = Options::from([("session_handle_token", "fae".into())]);
            options.insert("handle_token", token.into());
            input.call("CreateSession", &(options,))
        })?;
        let path = made
            .get("session_handle")
            .and_then(|path| path.downcast_ref::<&str>().ok());
        let path = path.ok_or_else(|| Problem::Other("The desktop gave no session".into()))?;
        let path = ObjectPath::try_from(path.to_owned()).map_err(zbus::Error::from)?;
        let mut session = Shared {
            input: input.clone(),
            path: path.into(),
            has_ended: Arc::default(),
            pictures: Vec::new(),
            nodes: Vec::new(),
        };
        session.watch(&self.connection, changed)?;
        let path = &*session.path;
        let known: u32 = input.get_property("AvailableDeviceTypes")?;
        let kept = std::fs::read_to_string(self.record.folder.join(TOKEN)).ok();
        self.ask(PATIENCE, |token| {
            let mut options = Options::from([
                ("types", (known & ALL_DEVICES).into()),
                ("persist_mode", UNTIL_TAKEN_BACK.into()),
            ]);
            options.insert("handle_token", token.into());
            if let Some(kept) = &kept {
                options.insert("restore_token", kept.as_str().into());
            }
            input.call("SelectDevices", &(path, options))
        })?;
        let cursors: u32 = pictures.get_property("AvailableCursorModes")?;
        let is_beside = cursors & CURSOR_BESIDE != 0;
        let cursor = if is_beside {
            CURSOR_BESIDE
        } else {
            CURSOR_IN_PICTURE
        };
        self.ask(PATIENCE, |token| {
            let mut options = Options::from([
                ("types", MONITORS.into()),
                ("multiple", true.into()),
                ("cursor_mode", cursor.into()),
            ]);
            options.insert("handle_token", token.into());
            pictures.call("SelectSources", &(path, options))
        })?;
        let mut answer = self.ask(TO_AGREE, |token| {
            let options = Options::from([("handle_token", token.into())]);
            input.call("Start", &(path, "", options))
        })?;
        let devices = answer.remove("devices");
        let devices = devices.and_then(|devices| u32::try_from(devices).ok());
        if devices.unwrap_or_default() == 0 {
            // The token is lost here on purpose, so that the desktop asks again the next time.
            super::tell("Others can only watch, because the desktop lets Fae do nothing else");
        } else if let Some(token) = answer.remove("restore_token")
            && let Ok(token) = String::try_from(token)
        {
            // Without it, someone has to agree again. Everything else works.
            let written = self.record.create(TOKEN);
            let _ = written.map(|mut file| file.write_all(token.as_bytes()));
        }
        type Streams = Vec<(u32, Details)>;
        let streams = answer.remove("streams").ok_or("streams");
        let streams = streams.ok().and_then(|all| Streams::try_from(all).ok());
        for (node, about) in streams.unwrap_or_default() {
            let pair = |name| <(i32, i32)>::try_from(about.get(name)?.try_clone().ok()?).ok();
            let how = (path, Options::new());
            let socket: OwnedFd = pictures.call("OpenPipeWireRemote", &how)?;
            session.nodes.push(node);
            session.pictures.push(Picture {
                socket: std::os::fd::OwnedFd::from(socket).into(),
                node,
                place: pair("position").unwrap_or_default(),
                size: pair("size"),
                can_pause: true,
            });
        }
        if session.pictures.is_empty() {
            return Err(Problem::Other("The desktop gave no picture".into()));
        }
        Ok(Box::new(session))
    }
}

impl Shared {
    fn watch(&self, connection: &Connection, changed: Ping) -> Result<(), Problem> {
        let about = Proxy::new(connection, NAME, self.path.clone(), SESSION)?;
        let mut ends = about.receive_signal("Closed")?;
        let has_ended = Arc::clone(&self.has_ended);
        std::thread::spawn(move || {
            if ends.next().is_some() {
                has_ended.store(true, Ordering::Relaxed);
                changed.ping();
            }
        });
        Ok(())
    }

    fn tell(&self, what: &str, how: &(impl serde::Serialize + DynamicType)) -> Told {
        self.input.call_noreply(what, how)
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
        let how = (&self.path, Options::new(), symbol as i32, u32::from(down));
        self.tell("NotifyKeyboardKeysym", &how)
    }

    fn press_key(&self, code: u16, down: bool) -> Told {
        let how = (&self.path, Options::new(), i32::from(code), u32::from(down));
        self.tell("NotifyKeyboardKeycode", &how)
    }

    fn press_button(&self, code: u16, down: bool) -> Told {
        let how = (&self.path, Options::new(), i32::from(code), u32::from(down));
        self.tell("NotifyPointerButton", &how)
    }

    fn move_to(&self, spot: Spot) -> Told {
        let (node, (x, y)) = (self.nodes[spot.picture], spot.units);
        let how = (&self.path, Options::new(), node, x, y);
        self.tell("NotifyPointerMotionAbsolute", &how)
    }

    fn turn_wheel(&self, is_across: bool, steps: i32) -> Told {
        let how = (&self.path, Options::new(), u32::from(is_across), steps);
        self.tell("NotifyPointerAxisDiscrete", &how)
    }

    fn scroll(&self, x: f64, y: f64) -> Told {
        let how = (&self.path, Options::new(), x * STEP, y * STEP);
        self.tell("NotifyPointerAxis", &how)
    }

    fn put_finger(&self, finger: u32, spot: Spot) -> Told {
        let (node, (x, y)) = (self.nodes[spot.picture], spot.units);
        let how = (&self.path, Options::new(), node, finger, x, y);
        self.tell("NotifyTouchDown", &how)
    }

    fn move_finger(&self, finger: u32, spot: Spot) -> Told {
        let (node, (x, y)) = (self.nodes[spot.picture], spot.units);
        let how = (&self.path, Options::new(), node, finger, x, y);
        self.tell("NotifyTouchMotion", &how)
    }

    fn lift_finger(&self, finger: u32) -> Told {
        self.tell("NotifyTouchUp", &(&self.path, Options::new(), finger))
    }
}

impl Drop for Shared {
    fn drop(&mut self) {
        // It may have ended already.
        let connection = self.input.connection();
        if let Ok(about) = Proxy::new(connection, NAME, self.path.clone(), SESSION) {
            let _ = about.call_noreply("Close", &());
        }
    }
}
