//! While the owner uses a desktop from elsewhere, its own monitor is dark, and its keyboard and
//! mouse do nothing. Afterwards the screen is locked, and then they work again.
//!
//! A program of its own does that. It notices when the desktop's ends, however that happens, so
//! nobody is left in front of a dark monitor or an open desktop.

use super::x_display::{XDisplay, programs_on};
use std::error::Error;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};
use x11rb::connection::Connection;
use x11rb::protocol::randr::{self, ConnectionExt as _};
use x11rb::protocol::xinput::{self, ConnectionExt as _};
use x11rb::protocol::xproto::{GrabMode, Window};
use x11rb::protocol::{ErrorKind, Event};
use x11rb::rust_connection::RustConnection;
use x11rb::{CURRENT_TIME, NONE};

type Result<T> = std::result::Result<T, Box<dyn Error>>;

/// The hidden command that does it.
pub const COMMAND: &str = "guard-monitor";

/// Someone whose connection breaks comes back within this time.
const GRACE: Duration = Duration::from_secs(10);

/// How often to look whether something has changed the monitor's colors, such as a night light.
const LOOK: Duration = Duration::from_millis(500);

/// How long the screen lock can take.
const PATIENCE: Duration = Duration::from_secs(3);

/// Whether the monitor is hidden now.
pub struct Away {
    display: u32,
    guard: Option<Child>,
    /// Since when the owner isn't connected any more.
    left: Option<Instant>,
    /// It would only fail again.
    has_failed: bool,
}

impl Away {
    pub fn new(display: u32) -> Self {
        Self {
            display,
            guard: None,
            left: None,
            has_failed: false,
        }
    }

    /// Call this often.
    pub fn update(&mut self, owner_is_away: bool) {
        if let Some(guard) = &mut self.guard
            && let Ok(Some(_)) = guard.try_wait()
        {
            // It says why.
            self.has_failed = guard.stdin.is_some();
            self.guard = None;
        }
        if owner_is_away {
            self.left = None;
            if self.guard.is_none() && !self.has_failed {
                match start(self.display) {
                    Ok(guard) => self.guard = Some(guard),
                    Err(reason) => {
                        log!("Can't hide what the monitor shows: {reason}");
                        self.has_failed = true;
                    }
                }
            }
        } else if let Some(guard) = &mut self.guard {
            let left = self.left.get_or_insert_with(Instant::now);
            if left.elapsed() >= GRACE {
                // It sees that as the end.
                drop(guard.stdin.take());
            }
        } else {
            self.has_failed = false;
        }
    }
}

impl Drop for Away {
    fn drop(&mut self) {
        if let Some(mut guard) = self.guard.take() {
            drop(guard.stdin.take());
            let _ = guard.wait();
        }
    }
}

fn start(display: u32) -> std::io::Result<Child> {
    Command::new(std::env::current_exe()?)
        .args([COMMAND, &display.to_string()])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .spawn()
}

/// Hides what the monitor shows until the standard input ends.
pub fn guard(display: u32) -> std::result::Result<(), String> {
    // Whoever stops the desktop with Ctrl+C or by logging out shouldn't stop this first.
    let _ = rustix::process::setsid();
    let (_, connection) = XDisplay::find(display).map_err(|reason| reason.to_string())?;
    let hidden = Hidden::new(&connection).and_then(|mut hidden| {
        hidden.keep_dark_until_the_end()?;
        lock(display);
        hidden.show()
    });
    hidden.map_err(|reason| format!("Can't hide what the monitor shows: {reason}"))
}

struct Hidden<'a> {
    connection: &'a RustConnection,
    root: Window,
    /// What each monitor's colors were.
    colors: Vec<(randr::Crtc, Colors)>,
    grabbed: Vec<xinput::DeviceId>,
}

type Colors = [Vec<u16>; 3];

impl<'a> Hidden<'a> {
    fn new(connection: &'a RustConnection) -> Result<Self> {
        let root = connection.setup().roots[0].root;
        connection.randr_query_version(1, 3)?.reply()?;
        connection.xinput_xi_query_version(2, 2)?.reply()?;
        let mask = xinput::EventMask {
            deviceid: xinput::Device::ALL.into(),
            mask: vec![xinput::XIEventMask::HIERARCHY],
        };
        connection.xinput_xi_select_events(root, &[mask])?.check()?;
        Ok(Self {
            connection,
            root,
            colors: Vec::new(),
            grabbed: Vec::new(),
        })
    }

    fn keep_dark_until_the_end(&mut self) -> Result<()> {
        let input = std::io::stdin();
        self.grab()?;
        loop {
            self.darken()?;
            let mut waits = [rustix::event::PollFd::new(
                &input,
                rustix::event::PollFlags::IN,
            )];
            let time = rustix::time::Timespec::try_from(LOOK)?;
            match rustix::event::poll(&mut waits, Some(&time)) {
                Ok(0) | Err(rustix::io::Errno::INTR) => {}
                // Nothing is ever written to it.
                _ => return Ok(()),
            }
            while let Some(event) = self.connection.poll_for_event()? {
                if let Event::XinputHierarchy(_) = event {
                    self.grab()?;
                }
            }
        }
    }

    /// Takes all keyboards and mice that are plugged in. What Fae types comes from others. The X
    /// server gives them back when this program ends.
    fn grab(&mut self) -> Result<()> {
        let all = xinput::Device::ALL;
        let devices = self.connection.xinput_xi_query_device(all)?.reply()?.infos;
        self.grabbed
            .retain(|known| devices.iter().any(|one| one.deviceid == *known));
        for device in devices {
            let is_real = matches!(
                device.type_,
                xinput::DeviceType::SLAVE_POINTER | xinput::DeviceType::SLAVE_KEYBOARD
            ) && !is_made_up(&device.name);
            if !is_real || self.grabbed.contains(&device.deviceid) {
                continue;
            }
            let (now, owner_events) = (GrabMode::ASYNC, xinput::GrabOwner::NO_OWNER);
            let grabbed = self
                .connection
                .xinput_xi_grab_device(
                    self.root,
                    CURRENT_TIME,
                    NONE,
                    device.deviceid,
                    now,
                    now,
                    owner_events,
                    &[0],
                )?
                .reply()?;
            if grabbed.status == x11rb::protocol::xproto::GrabStatus::SUCCESS {
                self.grabbed.push(device.deviceid);
            } else {
                let name = String::from_utf8_lossy(&device.name);
                log!("Can't hold back {name}: another program uses it");
            }
        }
        Ok(())
    }

    /// Makes everything black. A picture of the desktop still has its colors.
    fn darken(&mut self) -> Result<()> {
        for (crtc, colors) in self.monitors()? {
            if is_black(&colors) {
                continue;
            }
            let black = vec![0; colors[0].len()];
            self.set(crtc, &[black.clone(), black.clone(), black])?;
            self.colors.retain(|(known, _)| *known != crtc);
            self.colors.push((crtc, colors));
        }
        Ok(self.connection.flush()?)
    }

    fn monitors(&self) -> Result<Vec<(randr::Crtc, Colors)>> {
        let resources = self
            .connection
            .randr_get_screen_resources_current(self.root)?;
        let mut monitors = Vec::new();
        for crtc in resources.reply()?.crtcs {
            // This fails if it has just been unplugged.
            if let Ok(colors) = self.connection.randr_get_crtc_gamma(crtc)?.reply() {
                monitors.push((crtc, [colors.red, colors.green, colors.blue]));
            }
        }
        Ok(monitors)
    }

    fn set(&self, crtc: randr::Crtc, [red, green, blue]: &Colors) -> Result<()> {
        let set = self
            .connection
            .randr_set_crtc_gamma(crtc, red, green, blue)?;
        match set.check() {
            // It has just been unplugged.
            Err(x11rb::errors::ReplyError::X11Error(reason))
                if matches!(reason.error_kind, ErrorKind::RandrBadCrtc) =>
            {
                Ok(())
            }
            set => Ok(set?),
        }
    }

    fn show(&self) -> Result<()> {
        for (crtc, now) in self.monitors()? {
            if is_black(&now) {
                let known = self.colors.iter().find(|(known, _)| *known == crtc);
                // Without this, one would stay dark if an earlier guard was killed.
                let usual = || {
                    let steps = now[0].len();
                    let light = |step| (step * 0xffff / steps.saturating_sub(1).max(1)) as u16;
                    let all: Vec<u16> = (0..steps).map(light).collect();
                    [all.clone(), all.clone(), all]
                };
                self.set(
                    crtc,
                    &known.map_or_else(usual, |(_, colors)| colors.clone()),
                )?;
            }
        }
        Ok(())
    }
}

fn is_black(colors: &Colors) -> bool {
    colors.iter().flatten().all(|light| *light == 0)
}

/// What programs use to press keys, as Fae does.
fn is_made_up(name: &[u8]) -> bool {
    name.windows(5).any(|part| part == b"XTEST")
}

/// Asks the desktop to lock its screen, and waits until it has.
fn lock(display: u32) {
    let session = programs_on(display)
        .into_iter()
        .find_map(|variables| variables.get("XDG_SESSION_ID").cloned());
    let Some(session) = session else {
        log!("Can't lock the screen: the desktop has no login session");
        return;
    };
    let ask = |arguments: &[&str]| {
        let mut command = Command::new("loginctl");
        command.args(arguments).arg(&session).stdin(Stdio::null());
        command.stderr(Stdio::null()).output()
    };
    let started = Instant::now();
    let _ = ask(&["lock-session"]);
    while started.elapsed() < PATIENCE {
        let answer = ask(&["show-session", "--property=LockedHint", "--value"]);
        if answer.is_ok_and(|answer| answer.stdout.trim_ascii() == b"yes") {
            return;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    log!("The desktop didn't say that it has locked its screen");
}
