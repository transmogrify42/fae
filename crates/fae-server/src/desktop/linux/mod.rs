//! Desktops on Linux: virtual ones, and those that are open already with X11 or Wayland.

mod app;
mod away;
mod camera;
mod cards;
mod casting;
mod clipboard;
mod compositor;
mod container;
mod data_control;
mod devices;
mod drawing_gpu;
mod drm;
pub(crate) mod freezing;
mod gamepads;
mod gnome;
mod gnome_desktop;
mod gnome_screen;
mod gnome_session;
mod gpu;
mod hosting;
mod in_front;
mod keyboard;
mod keymap;
mod kinds;
mod meanings;
mod monitors;
mod mouse3d;
mod nested_screen;
mod nvidia;
mod nvidia_apps;
mod offered;
mod open_screen;
mod outputs;
mod own_session;
mod pasting;
mod pipewire;
mod plasma;
mod pods;
mod portal;
mod printing;
mod programs;
mod security_keys;
mod serial_ports;
pub mod sessions;
mod shader;
mod sharing;
mod sockets;
mod sound;
mod stage;
mod surroundings;
mod touching;
mod translating;
mod turns;
mod typing;
mod usb_devices;
mod va;
mod virtual_screen;
mod wayland_screen;
mod windows;
mod x_display;

pub use super::unix::*;
pub use away::{COMMAND as GUARD, guard};
pub use calloop::ping::Ping as Wake;
pub use clipboard::{Clipboard, Copying};
pub use freezing::{Frozen, bury};
pub use gamepads::Gamepads;
pub use gpu::{Gpu, OnGpu, Source};
pub use in_front::InFront;
pub use mouse3d::Mice;
pub use nvidia_apps::{CHECK, check_windows};
pub use programs::{check, give_memory_back};
pub use sound::record_speakers;

// The modules here use these as if they were next to them.
use super::{
    Drawing, OWN_DISPLAY, Options, Size, account, connections, converting, encoders, input,
    listening, mark, packets, policies, records, screen, streams, tell, viewers, voices,
};

use calloop::channel::Channel;
use calloop::ping::PingSource;
use gnome_screen::GnomeScreen;
use input::Input;
use nested_screen::NestedScreen;
use open_screen::OpenScreen;
use policies::Action;
use records::{Claim, Record};
use screen::Started;
use sessions::Session;
use std::error::Error;
use std::os::fd::OwnedFd;
use std::os::linux::net::SocketAddrExt;
use std::os::unix::net::{SocketAddr, UnixListener};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use tokio::net::TcpStream;
use viewers::Viewers;
use virtual_screen::VirtualScreen;
use wayland_screen::{WaylandScreen, is_wayland};
use x_display::{XDisplay, open_socket};

type Result<T> = std::result::Result<T, Box<dyn Error>>;

/// The desktop that this program shows its windows on, if there is one.
pub fn own_display() -> Option<u32> {
    if let Ok(display) = std::env::var(OWN_DISPLAY) {
        return display.parse().ok();
    }
    let display = std::env::var("DISPLAY").ok()?;
    let display = display.strip_prefix(':')?;
    display.split('.').next()?.parse().ok()
}

/// Whether this can be done at all.
pub fn can(_: Action) -> bool {
    true
}

/// Passes on what people do.
pub type Inputs = calloop::channel::Sender<Input>;

/// What a screen has to listen to.
pub struct Events {
    /// Someone may be able to take a picture now.
    pub woken: PingSource,
    pub inputs: Channel<Input>,
}

/// Makes what wakes a screen, what people do there, and what the screen gets of both.
pub fn events() -> Result<(Wake, Inputs, Events)> {
    let (wake, woken) = calloop::ping::make_ping()?;
    let (input, inputs) = calloop::channel::channel();
    Ok((wake, input, Events { woken, inputs }))
}

/// Takes the display number asked for, or the first free one from 1. Zero is left for the
/// computer's own screen.
pub fn choose_display(wanted: Option<u32>) -> Result<(u32, Record, Vec<Claim>)> {
    let socket = |display| PathBuf::from(format!("/tmp/.X11-unix/X{display}"));
    if let Some(display) = wanted {
        let (record, claim) = records::take(display)?;
        let claims = claim_from_everyone(display).into_iter().chain([claim]);
        return Ok((display, record, claims.collect()));
    }
    for display in 1..1000 {
        let lock = PathBuf::from(format!("/tmp/.X{display}-lock"));
        if socket(display).exists() || lock.exists() {
            continue;
        }
        let Some(of_everyone) = claim_from_everyone(display) else {
            continue;
        };
        let record = Record::new(display)?;
        if let Some(claim) = record.claim()? {
            return Ok((display, record, vec![of_everyone, claim]));
        }
    }
    Err("Every display number up to 999 is taken".into())
}

/// Takes a number that nobody else's desktop has. X11's own lock comes later, and two people who start
/// at the same moment would get the same number. A name without a file leaves nothing behind.
fn claim_from_everyone(display: u32) -> Option<Claim> {
    let name = SocketAddr::from_abstract_name(format!("fae-display-{display}")).ok()?;
    let socket = UnixListener::bind_addr(&name).ok()?;
    Some(Claim(OwnedFd::from(socket).into()))
}

/// The way into a desktop that is open already.
pub enum Open {
    X11(Box<open_screen::Open>),
    Wayland(Box<wayland_screen::Open>),
}

impl Open {
    /// None if there is no desktop on this display yet.
    pub fn find(display: u32, record: &Record) -> Result<Option<Self>> {
        if open_socket(display).is_err() {
            return Ok(None);
        }
        let (display, connection) = XDisplay::find(display).map_err(|reason| {
            format!("Display :{display} is open, but Fae can't use it: {reason}")
        })?;
        Ok(Some(if is_wayland(&connection) {
            Self::Wayland(Box::new(WaylandScreen::find(display, connection, record)?))
        } else {
            Self::X11(Box::new(OpenScreen::find(display, connection)))
        }))
    }

    pub fn size(&self) -> Size {
        match self {
            Self::X11(open) => OpenScreen::size(open),
            Self::Wayland(open) => WaylandScreen::size(open),
        }
    }
}

/// Shows the desktop that is open, or starts one.
pub fn start(
    open: Option<Open>,
    options: &Options,
    display: u32,
    record: &Record,
    viewers: &Viewers,
    events: Events,
) -> Result<Started> {
    if open.is_none() {
        freezing::adopt();
    }
    match open {
        Some(Open::X11(open)) => OpenScreen::start(*open, options, record, viewers, events),
        Some(Open::Wayland(open)) => WaylandScreen::start(*open, options, record, viewers, events),
        None if options.command.is_empty() && options.container.is_none() => {
            let session = Session::preferred()?;
            let session =
                gnome_desktop::instead_of_x11(&session, options.gpu.as_deref()).unwrap_or(session);
            if session.is_wayland && session.is_gnome() {
                GnomeScreen::start(&session, options, display, record, viewers, events)
            } else if session.is_wayland {
                NestedScreen::start(&session, options, display, record, viewers, events)
            } else {
                VirtualScreen::start(Some(&session), options, display, record, viewers, events)
            }
        }
        None => VirtualScreen::start(None, options, display, record, viewers, events),
    }
}

/// Programs in a desktop print to its log.
fn to_errors() -> Stdio {
    let errors = rustix::stdio::stderr().try_clone_to_owned();
    errors.map_or_else(|_| Stdio::null(), Stdio::from)
}

/// Takes away what describes the place that Fae was started from.
fn forget_place(command: &mut Command) {
    for variable in [
        "WAYLAND_DISPLAY",
        "WAYLAND_SOCKET",
        "SESSION_MANAGER",
        "XDG_SEAT",
        "XDG_VTNR",
        "WINDOWID",
        // With this one, GNOME asks its own X server for a sound server before it can answer, and
        // hangs.
        "SSH_CONNECTION",
        "SSH_CLIENT",
        "SSH_TTY",
    ] {
        command.env_remove(variable);
    }
}

/// From now on, this thread only runs when nothing else needs the processor.
pub fn stand_back() {
    // On Linux, this is about one thread only.
    if let Err(reason) = rustix::process::setpriority_process(None, 19) {
        log!("Reading the screen can't stand back: {reason}");
    }
}

/// What Linux usually does hardly moves anything where data often gets lost. This only works if
/// the system has something better and lets everyone use it.
pub fn speed_up(stream: &TcpStream) {
    let _ = rustix::net::sockopt::set_tcp_congestion(stream, "bbr");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_number_belongs_to_one_desktop_of_everyone() {
        let claim = claim_from_everyone(4321).unwrap();
        assert!(claim_from_everyone(4321).is_none());
        drop(claim);
        assert!(claim_from_everyone(4321).is_some());
    }
}
