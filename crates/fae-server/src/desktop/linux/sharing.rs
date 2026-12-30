//! What Fae needs from a Wayland desktop that is open already. Desktops have a portal for this in
//! common. Where one also lets the person's own programs in without a question, Fae uses that.

use super::gnome::Gnome;
use super::portal::Portal;
use super::records::Record;
use calloop::ping::Ping;
use std::fmt::{self, Display, Formatter};
use std::os::unix::net::UnixStream;
use zbus::blocking::{Connection, Proxy};
use zbus::zvariant::OwnedObjectPath;

pub type Told = zbus::Result<()>;

/// A way into a desktop.
pub trait Way: Send + Sync {
    /// `changed` is called when the session ends.
    fn open(&self, changed: Ping) -> Result<Box<dyn Session>, Problem>;
}

/// Ends when it is dropped.
pub trait Session: Send {
    /// One for each monitor that is shared.
    fn pictures(&mut self) -> Vec<Picture>;

    fn has_ended(&self) -> bool;

    // Nobody waits for an answer to these, so that no key is late.

    fn press_symbol(&self, symbol: u32, down: bool) -> Told;

    fn press_key(&self, code: u16, down: bool) -> Told;

    fn press_button(&self, code: u16, down: bool) -> Told;

    fn move_to(&self, spot: Spot) -> Told;

    /// By whole steps.
    fn turn_wheel(&self, is_across: bool, steps: i32) -> Told;

    /// By parts of steps.
    fn scroll(&self, x: f64, y: f64) -> Told;

    fn put_finger(&self, finger: u32, spot: Spot) -> Told;

    fn move_finger(&self, finger: u32, spot: Spot) -> Told;

    fn lift_finger(&self, finger: u32) -> Told;

    /// Before the first finger. Returns whether programs need a moment to notice the touch screen.
    fn make_touch_screen(&self, _corner: Spot) -> zbus::Result<bool> {
        Ok(false)
    }
}

pub struct Picture {
    /// Leads to PipeWire.
    pub socket: UnixStream,
    /// PipeWire's number for it.
    pub node: u32,
    /// Where it is on the desktop, and how large, as the desktop counts. On sharp monitors, that
    /// is less than its pixels.
    pub place: (i32, i32),
    pub size: Option<(i32, i32)>,
    /// GNOME 40 and 41 crash if they have to go on with the picture of a monitor that Fae has added.
    pub can_pause: bool,
}

/// A place in one of the pictures.
#[derive(Clone, Copy)]
pub struct Spot {
    pub picture: usize,
    pub pixels: (f64, f64),
    /// As the desktop counts.
    pub units: (f64, f64),
}

#[derive(Debug)]
pub enum Problem {
    /// Someone doesn't want this.
    Refused,
    /// It may work later.
    Other(String),
}

impl Display for Problem {
    fn fmt(&self, text: &mut Formatter) -> fmt::Result {
        match self {
            Self::Refused => text.write_str("Someone at the computer did not agree to share it"),
            Self::Other(reason) => text.write_str(reason),
        }
    }
}

impl std::error::Error for Problem {}

impl<E: Into<zbus::Error>> From<E> for Problem {
    fn from(reason: E) -> Self {
        Self::Other(reason.into().to_string())
    }
}

pub fn find(bus: &str, folder: &str, record: &Record) -> Option<Box<dyn Way>> {
    if let Some(gnome) = Gnome::find(bus, folder) {
        return Some(Box::new(gnome));
    }
    Some(Box::new(Portal::find(bus, record)?))
}

/// Whether the person's screen is locked. Desktops give out no picture then.
pub fn is_locked() -> bool {
    const LOGIN: &str = "org.freedesktop.login1";
    let look = || -> zbus::Result<bool> {
        let system = Connection::system()?;
        let about = |path, what| Proxy::new(&system, LOGIN, path, format!("{LOGIN}.{what}"));
        let me = about("/org/freedesktop/login1/user/self".try_into()?, "User")?;
        let (_, screen): (String, OwnedObjectPath) = me.get_property("Display")?;
        about(screen, "Session")?.get_property("LockedHint")
    };
    look().unwrap_or(false)
}
