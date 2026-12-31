//! What desktops on Wayland find around them when they start: a message bus, a folder for sockets, and
//! what Fae gives to programs. A login screen does this elsewhere.

use super::connections::Controllers;
use super::own_systemd;
use super::persons_services;
use super::programs::{self, Program};
use super::records::Record;
use super::sessions::Session;
use super::sockets::RunFolder;
use super::surroundings::Surroundings;
use super::viewers::Viewers;
use rustix::process::{Signal, set_parent_process_death_signal};
use std::error::Error;
use std::os::unix::net::UnixStream;
use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

type Result<T> = std::result::Result<T, Box<dyn Error>>;

/// How long a part gets to start.
const PATIENCE: Duration = Duration::from_secs(30);
const LOOK: Duration = Duration::from_millis(20);

pub struct OwnSession {
    pub bus: Program,
    pub address: String,
    /// All programs get the variables of this one.
    like: Command,
    _surroundings: Surroundings,
    pub folder: RunFolder,
    pub has_systemd: bool,
    _shared: Vec<zbus::Task<()>>,
}

impl OwnSession {
    pub fn start(
        wanted: &Session,
        display: u32,
        record: &Record,
        viewers: &Viewers,
        systemd: Option<(&'static str, PathBuf)>,
        prepare: impl FnOnce(&mut Command, &RunFolder) -> Result<()>,
    ) -> Result<(Self, Controllers)> {
        need("dbus-daemon", "dbus-daemon")?;
        let folder = RunFolder::create(&record.folder)?;
        let mut address = format!("unix:path={}", folder.path().join("bus").display());
        let mut like = Command::new("dbus-daemon");
        like.args(["--session", "--nofork", "--nopidfile", "--address"])
            .arg(&address)
            .env("DBUS_SESSION_BUS_ADDRESS", &address)
            .env("XDG_SESSION_TYPE", "wayland")
            .env(super::OWN_DISPLAY, display.to_string())
            .stdin(Stdio::null())
            .stdout(super::to_errors());
        wanted.describe(&mut like);
        super::forget_place(&mut like);
        like.env_remove("DISPLAY").env_remove("XAUTHORITY");
        // These lead to the bus of whoever started Fae.
        like.env_remove("DBUS_STARTER_ADDRESS")
            .env_remove("DBUS_STARTER_BUS_TYPE");
        // Programs keep their sockets there.
        let own = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from);
        if !own.is_some_and(|own| own.is_dir()) {
            like.env("XDG_RUNTIME_DIR", folder.path());
        }
        prepare(&mut like, &folder)?;
        let (surroundings, controllers) = Surroundings::start(&mut like, record, viewers);
        if !has_system_bus() {
            // GNOME ends without one. This one has none of its services, which desktops can take.
            like.env("DBUS_SYSTEM_BUS_ADDRESS", &address);
        }
        end_with_fae(&mut like);
        let wait = |mut bus: Program| {
            wait_for("The message bus", &mut bus, || {
                UnixStream::connect(folder.path().join("bus")).is_ok()
            })?;
            Ok::<_, Box<dyn Error>>(bus)
        };
        let with_systemd = systemd.and_then(|systemd| {
            let started = own_systemd::bus_name().and_then(|name| {
                let bus = own_systemd::start(systemd, &like, folder.path(), &name)?;
                Ok((wait(bus)?, name))
            });
            let failed = |reason| log!("Programs that need systemd may not start: {reason}");
            let (bus, name) = started.map_err(failed).ok()?;
            address = format!("unix:abstract={name}");
            like.env("DBUS_SESSION_BUS_ADDRESS", &address);
            Some(bus)
        });
        let has_systemd = with_systemd.is_some();
        let bus = match with_systemd {
            Some(bus) => bus,
            None => wait(Program::start(&mut like)?)?,
        };
        let shared = persons_services::pass_on(&address);
        let all = Self {
            bus,
            address,
            like,
            _surroundings: surroundings,
            folder,
            has_systemd,
            _shared: shared,
        };
        Ok((all, controllers))
    }

    /// A program that finds everything.
    pub fn command(&self, program: &str) -> Command {
        let mut command = Command::new(program);
        self.prepare(&mut command);
        command
    }

    /// Where programs keep their sockets.
    pub fn runtime_folder(&self) -> Option<PathBuf> {
        const NAME: &str = "XDG_RUNTIME_DIR";
        let mut own = self.like.get_envs().filter(|(name, _)| *name == NAME);
        let own = own.next().and_then(|(_, folder)| folder.map(Into::into));
        own.or_else(|| std::env::var_os(NAME)).map(PathBuf::from)
    }

    pub fn prepare(&self, command: &mut Command) {
        copy_variables(&self.like, command);
        end_with_fae(command);
    }
}

/// Stops it even if Fae has no time to do that. It has to be started by Fae's main thread, which
/// lives as long as Fae.
pub fn end_with_fae(command: &mut Command) {
    let end = || Ok(set_parent_process_death_signal(Some(Signal::TERM))?);
    // SAFETY: it is one system call, which may be made there.
    unsafe { command.pre_exec(end) };
}

/// `package` is the one that usually has it.
pub fn need(program: &str, package: &str) -> Result<()> {
    programs::find(program).map(|_| ()).ok_or_else(|| {
        let missing = "which is not installed. It comes in the package";
        format!("The desktop needs {program}, {missing} {package}").into()
    })
}

pub fn copy_variables(from: &Command, to: &mut Command) {
    for (name, value) in from.get_envs() {
        match value {
            Some(value) => to.env(name, value),
            None => to.env_remove(name),
        };
    }
    to.stdin(Stdio::null()).stdout(super::to_errors());
}

pub fn wait_for(name: &str, program: &mut Program, is_ready: impl Fn() -> bool) -> Result<()> {
    let started = Instant::now();
    while !is_ready() {
        if program.has_ended() {
            return Err(
                format!("{name} stopped at its start. The desktop's log may say why").into(),
            );
        }
        if started.elapsed() > PATIENCE {
            return Err(format!("{name} did not start in time").into());
        }
        std::thread::sleep(LOOK);
    }
    Ok(())
}

fn has_system_bus() -> bool {
    std::env::var_os("DBUS_SYSTEM_BUS_ADDRESS").is_some()
        || [
            "/run/dbus/system_bus_socket",
            "/var/run/dbus/system_bus_socket",
        ]
        .iter()
        .any(|path| UnixStream::connect(path).is_ok())
}
