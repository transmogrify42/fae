//! Virtual desktops that run in the background as the person who started them.
//!
//! [`start`] launches a copy of the `fae` command that calls [`serve`]. That process is
//! the desktop: it draws it, and runs Xwayland and the person's programs. It writes down
//! what it is doing in a folder of its own, which is how [`list`] and [`stop`] find it.

pub(crate) mod account;
mod admitting;
mod agents;
mod asking;
#[cfg(not(target_os = "linux"))]
mod attached;
pub(crate) mod audit;
pub(crate) mod certificates;
mod client;
mod clippings;
mod code;
mod connections;
mod converting;
mod details;
mod encoders;
mod encoding;
mod exact;
mod exporting;
mod files;
mod hidden;
mod history;
pub(crate) mod idle;
mod input;
pub(crate) mod keys;
mod letters;
#[cfg(target_os = "linux")]
pub(crate) mod linux;
mod listening;
#[cfg(target_os = "macos")]
pub(crate) mod macos;
mod mark;
pub(crate) mod network;
mod noting;
mod packets;
pub(crate) mod policies;
mod portrait;
pub(crate) mod rate;
pub(crate) mod recordings;
pub(crate) mod records;
pub(crate) mod remote;
mod screen;
mod serve;
pub(crate) mod strangers;
mod streams;
mod timing;
#[cfg(unix)]
mod unix;
mod uploads;
mod using;
mod viewers;
mod voices;
mod watching;
mod web_transport;
#[cfg(windows)]
pub(crate) mod windows;

pub use account::{Account, account};
pub use agents::{Agents, Setup, file as agents_file};
pub use audit::own_file as audit_file;
pub use certificates::Files;
pub use certificates::Files as CertificateFiles;
pub use client::Client;
pub use fae_protocol::names::{Name, Which};
pub use fae_protocol::{Access, Kind, Person};
pub use hidden::{Given, Photo, Picture as Leaked, find as find_watermark};
pub use keys::Grant;
pub use policies::{Action, Counts, DEFAULT, Duty, Policies, SCHEMA, Subject, Verdict, What};
pub use serve::serve;
pub use strangers::Origin;
pub use system::Local;
#[cfg(target_os = "linux")]
pub use system::{CHECK, GUARD, check_windows, guard};
pub use using::{Reach, pass_on as pass_on_tools};

use crate::identity::{self, Proven, Way};
use admitting::Entrance;
use audit::Audit;
use fae_protocol::ToServer;
use fae_protocol::link::{Fingerprint, Link, Place};
use keys::Keys;
#[cfg(target_os = "linux")]
pub(crate) use linux as system;
#[cfg(target_os = "macos")]
pub(crate) use macos as system;
use records::Record;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::ffi::OsString;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::IpAddr;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::str::FromStr;
use std::time::{Duration, Instant};
#[cfg(windows)]
pub(crate) use windows as system;

/// How to start a desktop.
#[derive(Debug, Serialize, Deserialize)]
pub struct Options {
    /// The display number, or the next free one.
    pub display: Option<u32>,
    pub name: Option<Name>,
    pub size: Size,
    /// The GPU to draw on, such as `/dev/dri/renderD128`.
    pub gpu: Option<PathBuf>,
    /// Whether people can connect over the network, and on which port. Zero means 8000
    /// plus the display number.
    pub port: Option<u16>,
    /// What browsers get instead of the desktop's own certificate.
    pub certificate: Option<Files>,
    /// What to run in it. Empty means a desktop that is installed here.
    pub command: Vec<OsString>,
    /// Where to run that. None for here.
    #[serde(default)]
    pub container: Option<Container>,
    /// It is one app, which needs no desktop around it.
    #[serde(default)]
    pub is_app: bool,
    /// Whether the monitor of an open desktop stays on while its owner uses it from elsewhere.
    #[serde(default)]
    pub keeps_monitor: bool,
    /// Where to save a picture of the desktop when it ends.
    pub screenshot: Option<PathBuf>,
    /// Whether the managed service starts it, and reads what is for the audit log from its
    /// standard error.
    #[serde(default)]
    pub is_managed: bool,
    /// Who owns it, if they signed in with a provider. Others can use the same account.
    #[serde(default)]
    pub owner: Option<Account>,
}

/// A container for the programs in a desktop.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Container {
    pub image: String,
    /// More for Podman, such as `--volume=/projects:/projects`.
    pub options: Vec<String>,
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

impl Size {
    /// How many blocks of 16 by 16 pixels there are across and down, with those that the
    /// edges cut off.
    fn blocks(self) -> (usize, usize) {
        let blocks = |pixels| usize::from(pixels).div_ceil(converting::SIDE);
        (blocks(self.width), blocks(self.height))
    }

    /// The nearest size that a desktop can have while it runs.
    pub(crate) fn nearest(width: u32, height: u32) -> Self {
        // Xwayland's own limit is 320 by 200. H.264 decoders rarely go beyond 8192.
        Self {
            width: width.clamp(320, 8192) as u16 & !1,
            height: height.clamp(200, 8192) as u16 & !1,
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
    /// Why the CPU encodes its video although there is a GPU.
    #[serde(default)]
    pub on_cpu_because: Option<String>,
    /// Someone had it open already, and Fae shares it.
    #[serde(default)]
    pub is_open: bool,
    /// It shows only one app.
    #[serde(default)]
    pub is_app: bool,
    /// Its own monitor is dark while the owner uses it from another computer.
    #[serde(default)]
    pub hides_monitor: bool,
    /// Its programs are frozen until someone connects, because nobody has for some time.
    #[serde(default)]
    pub is_suspended: bool,
    /// How to reach it over the network. None if it only accepts local connections.
    pub network: Option<Network>,
    /// The person's name, if others can use the same account.
    #[serde(default)]
    pub owner: Option<String>,
    pid: u32,
}

impl Desktop {
    /// What to connect to from another computer. None if nobody can.
    pub fn address(&self) -> Option<String> {
        let network = self.network.as_ref()?;
        let (computer, display) = (&network.computer, self.display);
        let computer = match computer.contains(':') {
            true => format!("[{computer}]"),
            false => computer.clone(),
        };
        Some(if u32::from(network.port) == 8000 + display {
            format!("{computer}:{display}")
        } else {
            format!("fae://{computer}:{}", network.port)
        })
    }

    /// Its name and number, such as `work (:32)`.
    pub fn title(&self) -> String {
        match &self.name {
            Some(name) => format!("{name} (:{})", self.display),
            None => format!(":{}", self.display),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Network {
    /// This computer's name for itself, or the one in the certificate for browsers.
    computer: String,
    pub port: u16,
    fingerprint: Fingerprint,
}

/// The kinds of desktop to choose from, with a word for [`choose_kind`] and their names. None if it is
/// clear which one the person wants.
pub fn kinds() -> Vec<(String, String)> {
    #[cfg(target_os = "linux")]
    return linux::sessions::Session::choices();
    #[cfg(not(target_os = "linux"))]
    Vec::new()
}

/// Remembers which one they want.
#[cfg(target_os = "linux")]
pub fn choose_kind(kind: &str) -> Result<(), String> {
    linux::sessions::Session::choose(kind)
}

impl Network {
    fn place(&self) -> Place {
        Place {
            computer: self.computer.clone(),
            port: self.port,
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

/// The variable that tells the programs in a desktop of Fae's own which one it is. On Wayland, the X server
/// for apps has another number. Fae itself has an empty one: it can be started in one desktop and be
/// another one.
pub(crate) const OWN_DISPLAY: &str = "FAE_DISPLAY";

/// The most that a login shell can say before the desktop answers.
const LONGEST_ANSWER: u64 = 1 << 20;

/// Starts a desktop in the background and waits until it is ready.
pub fn start(options: &Options, mut fae: Command) -> Result<Desktop, String> {
    // It opens its own log, and reports anything before that in its answer.
    fae.stderr(Stdio::null());
    system::detach(&mut fae);
    launch(options, &mut fae).map(|(desktop, _)| desktop)
}

/// The same, and also returns its process.
pub(crate) fn launch(options: &Options, fae: &mut Command) -> Result<(Desktop, Child), String> {
    let mut child = fae
        .env(OWN_DISPLAY, "")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .map_err(|reason| format!("Can't start a desktop: {reason}"))?;
    let options = serde_json::to_vec(options).map_err(|reason| reason.to_string())?;
    let mut input = child.stdin.take().expect("the input is piped");
    // If this fails the process has ended, which the answer below shows.
    let _ = input.write_all(&options);
    drop(input);

    let output = child.stdout.take().expect("the output is piped");
    // A login shell can say something else before.
    let answer: Result<Desktop, String> = BufReader::new(output.take(LONGEST_ANSWER))
        .lines()
        .map_while(Result::ok)
        .find_map(|line| {
            if let Ok(text) = serde_json::from_str::<String>(&line) {
                eprintln!("{text}");
            }
            serde_json::from_str(&line).ok()
        })
        .unwrap_or_else(|| Err("The desktop stopped before it was ready".into()));
    answer.map(|desktop| (desktop, child))
}

/// Tells whoever starts a desktop something before it is ready. `launch` shows it.
fn tell(text: &str) {
    println!("{}", serde_json::Value::from(text));
}

/// Lists this person's desktops on this computer.
pub fn list() -> Result<Vec<Desktop>, String> {
    records::running()
}

/// Finds a desktop, or the only one if `which` is not given.
fn find(which: Option<&Which>) -> Result<Desktop, String> {
    let mut running = list()?;
    running.retain(|desktop| match which {
        Some(Which::Display(display)) => desktop.display == *display,
        Some(Which::Name(name)) => desktop.name.as_ref() == Some(name),
        None => true,
    });
    match (running.pop(), running.is_empty(), which) {
        (Some(desktop), true, _) => Ok(desktop),
        (Some(_), false, _) => {
            Err("You have several desktops. Say which one. `fae list` shows them".into())
        }
        (None, _, Some(which)) => Err(format!("Desktop {which} isn't running on this computer")),
        (None, _, None) => Err("You have no desktops on this computer".into()),
    }
}

/// Says where a connection to one of this person's desktops comes from, and whether the computer
/// there is managed. Without `who`, it is the owner.
pub fn introduce(
    desktop: &mut Local,
    address: IpAddr,
    is_managed: bool,
    who: Option<&Proven>,
) -> std::io::Result<()> {
    if let Some(who) = who {
        let who = serde_json::to_string(who)?;
        desktop.write_all(&ToServer::Identified(&who).to_bytes())?;
    }
    if is_managed {
        desktop.write_all(&ToServer::ManagedDevice.to_bytes())?;
    }
    desktop.write_all(&ToServer::ComesFrom(&address.to_string()).to_bytes())
}

/// Connects this program's input and output with a program that someone who is connected to the desktop
/// has chosen for this channel. Without `which`, it is the desktop that this runs in, or the only one.
/// Returns whether that program was there until the end.
pub fn channel(which: Option<&Which>, name: &str) -> Result<bool, String> {
    let own = system::own_display().filter(|display| {
        list().is_ok_and(|desktops| desktops.iter().any(|one| one.display == *display))
    });
    let own = own.map(Which::Display);
    let record = Record::new(find(which.or(own.as_ref()))?.display)?;
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|reason| format!("Can't ask the desktop: {reason}"))?;
    let result = runtime.block_on(connections::channel(&record, name));
    // Something may still wait for input.
    runtime.shutdown_background();
    result
}

/// Connects to a desktop, or the only one if `which` is not given.
pub fn connect(which: Option<&Which>) -> Result<Local, String> {
    let desktop = find(which)?;
    connections::connect(&Record::new(desktop.display)?)
}

/// Makes a link to a desktop that lets one person in, once. Uses the only desktop if
/// `which` is not given.
pub fn link(which: Option<&Which>, grant: &Grant) -> Result<Link, String> {
    let (desktop, network, keys) = find_door(which)?;
    let secret = keys.new_link(grant)?;
    let about = json!({ "person": grant.name, "role": policies::role(grant.access) });
    Audit::new(desktop)?.write("link made", about);
    Ok(Link {
        place: network.place(),
        secret,
        fingerprint: network.fingerprint,
    })
}

/// Makes a link with which someone is recognized as this person, for this desktop alone. They needn't
/// have any other way to sign in. What they may do is what the settings say about them.
pub fn link_for(which: Option<&Which>, who: &str) -> Result<Link, String> {
    let desktop = find(which)?;
    let name = desktop.name.as_ref().map(ToString::to_string);
    let entrance = Entrance::new(desktop.display, name, None);
    let grant = entrance.decide(&identity::everyone()?, &Proven::local(Way::Link, who))?;
    link(Some(&Which::Display(desktop.display)), &grant)
}

/// Changes the password of a desktop, or of the only one if `which` is not given. None removes it.
/// Everyone who connects has to enter it, the owner too. Returns the desktop's title.
pub fn set_password(which: Option<&Which>, password: Option<&str>) -> Result<String, String> {
    let desktop = find(which)?;
    Keys::new(Record::new(desktop.display)?).set_password(password)?;
    let what = match password {
        Some(_) => "password set",
        None => "password removed",
    };
    Audit::new(desktop.display)?.write(what, json!({}));
    Ok(desktop.title())
}

/// Lists who is connected to a desktop, or to the only one if `which` is not given.
pub fn people(which: Option<&Which>) -> Result<Vec<Person<'static>>, String> {
    ask(which, ToServer::AskForPeople)
}

/// Changes what someone may do in a desktop. Returns who is connected then.
pub fn set_access(
    which: Option<&Which>,
    person: u64,
    access: Access,
) -> Result<Vec<Person<'static>>, String> {
    ask(which, ToServer::SetAccess { person, access })
}

/// Ends someone's connection to a desktop. Returns who is connected then.
pub fn remove(which: Option<&Which>, person: u64) -> Result<Vec<Person<'static>>, String> {
    ask(which, ToServer::Remove(person))
}

/// Shows everyone in a desktop a message from the administrator.
pub fn announce(which: Option<&Which>, text: &str) -> Result<(), String> {
    ask(which, ToServer::Announce(text)).map(drop)
}

fn ask(which: Option<&Which>, message: ToServer) -> Result<Vec<Person<'static>>, String> {
    let record = Record::new(find(which)?.display)?;
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|reason| format!("Can't ask the desktop: {reason}"))?
        .block_on(connections::ask(&record, message))
}

/// A desktop's display number, how to reach it over the network, and what lets people in.
fn find_door(which: Option<&Which>) -> Result<(u32, Network, Keys), String> {
    let desktop = find(which)?;
    let title = desktop.title();
    let keys = Keys::new(Record::new(desktop.display)?);
    let network = desktop.network.ok_or_else(|| {
        format!("Desktop {title} was started with --local, so the network can't reach it")
    })?;
    Ok((desktop.display, network, keys))
}

/// Ends a desktop, or the only one if `which` is not given.
pub fn stop(which: Option<&Which>) -> Result<Desktop, String> {
    let desktop = find(which)?;
    let record = Record::new(desktop.display)?;
    system::ask_to_end(desktop.pid, &record)
        .map_err(|reason| format!("Can't stop desktop :{}: {reason}", desktop.display))?;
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
