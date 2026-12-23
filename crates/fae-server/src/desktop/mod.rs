//! Virtual desktops that run in the background as the person who started them.
//!
//! [`start`] launches a copy of the `fae` command that calls [`serve`]. That process is
//! the desktop: it draws it, and runs Xwayland and the person's programs. It writes down
//! what it is doing in a folder of its own, which is how [`list`] and [`stop`] find it.

mod compositor;
mod connections;
mod drm;
mod encoding;
mod gpu;
mod programs;
mod records;
mod serve;
mod sessions;
mod viewers;

pub use serve::serve;

use records::Record;
use rustix::process::{Pid, Signal, kill_process};
use serde::{Deserialize, Serialize};
use std::ffi::OsString;
use std::fmt::{self, Display, Formatter};
use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::str::FromStr;
use std::time::{Duration, Instant};

/// How to start a desktop.
#[derive(Debug, Serialize, Deserialize)]
pub struct Options {
    /// The display number, or the next free one.
    pub display: Option<u32>,
    pub name: Option<Name>,
    pub size: Size,
    /// The GPU to draw on, such as `/dev/dri/renderD128`.
    pub gpu: Option<PathBuf>,
    /// What to run in it. Empty means a desktop that is installed here.
    pub command: Vec<OsString>,
    /// Where to save a picture of the desktop when it ends.
    pub screenshot: Option<PathBuf>,
}

/// What a person calls a desktop, such as `work`. Two people can use the same name.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Name(String);

impl FromStr for Name {
    type Err = String;

    fn from_str(text: &str) -> Result<Self, String> {
        let allowed = |letter: char| letter.is_alphanumeric() || "-_".contains(letter);
        // A slash will separate a person from their desktop, as in `jdf/work`.
        if text.is_empty() || text.len() > 64 || !text.chars().all(allowed) {
            return Err("use up to 64 letters, digits, - and _".into());
        }
        if text.starts_with('-') || text.chars().all(|letter| letter.is_ascii_digit()) {
            return Err("it can't start with - or be a number, which means a display".into());
        }
        Ok(Self(text.to_owned()))
    }
}

impl Display for Name {
    fn fmt(&self, text: &mut Formatter) -> fmt::Result {
        text.write_str(&self.0)
    }
}

/// A person's way to say which desktop they mean.
#[derive(Debug, Clone, PartialEq)]
pub enum Which {
    Display(u32),
    Name(Name),
}

impl Which {
    fn is(&self, desktop: &Desktop) -> bool {
        match self {
            Self::Display(display) => desktop.display == *display,
            Self::Name(name) => desktop.name.as_ref() == Some(name),
        }
    }
}

impl Display for Which {
    fn fmt(&self, text: &mut Formatter) -> fmt::Result {
        match self {
            Self::Display(display) => write!(text, ":{display}"),
            Self::Name(name) => write!(text, "{name}"),
        }
    }
}

/// A desktop's width and height in pixels.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Size {
    pub width: u16,
    pub height: u16,
}

impl FromStr for Size {
    type Err = String;

    fn from_str(text: &str) -> Result<Self, String> {
        let (width, height) = text.split_once('x').ok_or("write it as 1920x1080")?;
        match (width.parse(), height.parse()) {
            // Most video formats store color for two by two pixels at once.
            (Ok(width @ 16..=16384), Ok(height @ 16..=16384))
                if width % 2 == 0 && height % 2 == 0 =>
            {
                Ok(Self { width, height })
            }
            _ => Err("each side must be an even number from 16 to 16384".into()),
        }
    }
}

/// A desktop that is running.
#[derive(Debug, Serialize, Deserialize)]
pub struct Desktop {
    pub display: u32,
    pub name: Option<Name>,
    /// What it runs, such as `Xfce Session`.
    pub program: String,
    pub size: Size,
    /// The GPU's name, or that of the software that draws without one.
    pub renderer: String,
    pub drawing: Drawing,
    pid: i32,
}

impl Desktop {
    /// Its name and number, such as `work (:32)`.
    pub fn title(&self) -> String {
        match &self.name {
            Some(name) => format!("{name} (:{})", self.display),
            None => format!(":{}", self.display),
        }
    }
}

/// What draws a desktop and its apps.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum Drawing {
    OnGpu,
    OnCpu,
    /// The desktop is on the GPU, but its apps can't use it.
    AppsOnCpu,
    /// The same, because NVIDIA's driver is not set up for it.
    NvidiaNeedsModeset,
}

/// Starts a desktop in the background and waits until it is ready.
pub fn start(options: &Options, mut fae: Command) -> Result<Desktop, String> {
    let mut child = fae
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        // It opens its own log, and reports anything before that in its answer.
        .stderr(Stdio::null())
        .spawn()
        .map_err(|reason| format!("Can't start a desktop: {reason}"))?;
    let options = serde_json::to_vec(options).map_err(|reason| reason.to_string())?;
    let mut input = child.stdin.take().expect("the input is piped");
    // If this fails the process has ended, which the answer below shows.
    let _ = input.write_all(&options);
    drop(input);

    let mut answer = String::new();
    let output = child.stdout.take().expect("the output is piped");
    let _ = BufReader::new(output).read_line(&mut answer);
    serde_json::from_str(&answer)
        .unwrap_or_else(|_| Err("The desktop stopped before it was ready".into()))
}

/// Lists this person's desktops on this computer.
pub fn list() -> Result<Vec<Desktop>, String> {
    records::running()
}

/// Ends a desktop, or the only one if `which` is not given.
pub fn stop(which: Option<&Which>) -> Result<Desktop, String> {
    let mut running = list()?;
    if let Some(which) = which {
        running.retain(|desktop| which.is(desktop));
    }
    let desktop = match (running.pop(), running.is_empty(), which) {
        (Some(desktop), true, _) => desktop,
        (Some(_), false, _) => {
            return Err(
                "You have several desktops. Say which one, as in `fae stop 1`. \
                        `fae list` shows them"
                    .into(),
            );
        }
        (None, _, Some(which)) => {
            return Err(format!("You have no desktop {which} on this computer"));
        }
        (None, _, None) => return Err("You have no desktops on this computer".into()),
    };

    let pid = Pid::from_raw(desktop.pid).ok_or("The desktop's record is damaged")?;
    kill_process(pid, Signal::TERM)
        .map_err(|reason| format!("Can't stop desktop :{}: {reason}", desktop.display))?;
    let record = Record::new(desktop.display)?;
    let started = Instant::now();
    while record.is_running() {
        if started.elapsed() > Duration::from_secs(15) {
            return Err(format!("Desktop :{} has not stopped yet", desktop.display));
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    Ok(desktop)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_checked() {
        for right in ["work", "gpu-2", "büro", "3d"] {
            assert!(right.parse::<Name>().is_ok(), "{right}");
        }
        for wrong in ["", "32", ":32", "jdf/work", "..", "-x", "a b"] {
            assert!(wrong.parse::<Name>().is_err(), "{wrong}");
        }
    }

    #[test]
    fn sizes_are_checked() {
        let size = Size {
            width: 1920,
            height: 1080,
        };
        assert_eq!("1920x1080".parse(), Ok(size));
        for wrong in ["", "1920", "0x1080", "1920x", "99999x16", "-1x5", "641x480"] {
            assert!(wrong.parse::<Size>().is_err(), "{wrong}");
        }
    }
}
