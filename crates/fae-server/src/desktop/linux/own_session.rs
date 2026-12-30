//! What desktops on Wayland find around them when they start: a message bus, a folder for sockets, and
//! what Fae gives to programs. A login screen and systemd do this elsewhere.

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
use std::path::{Path, PathBuf};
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
    _systemd: Option<zbus::blocking::Connection>,
    _shared: Vec<zbus::Task<()>>,
}

impl OwnSession {
    pub fn start(
        wanted: &Session,
        display: u32,
        record: &Record,
        viewers: &Viewers,
        prepare: impl FnOnce(&mut Command, &RunFolder) -> Result<()>,
    ) -> Result<(Self, Controllers)> {
        need("dbus-daemon", "dbus-daemon")?;
        let folder = RunFolder::create(&record.folder)?;
        let address = format!("unix:path={}", folder.path().join("bus").display());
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
        // Programs keep their sockets there.
        let own = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from);
        if !own.is_some_and(|own| own.is_dir()) {
            like.env("XDG_RUNTIME_DIR", folder.path());
        }
        prepare(&mut like, &folder)?;
        if let Err(reason) = correct_services(&mut like, &record.folder.join("services")) {
            log!("Some programs may not start: {reason}");
        }
        let (surroundings, controllers) = Surroundings::start(&mut like, record, viewers);
        if !has_system_bus() {
            // GNOME ends without one. This one has none of its services, which desktops can take.
            like.env("DBUS_SYSTEM_BUS_ADDRESS", &address);
        }
        end_with_fae(&mut like);
        let mut bus = Program::start(&mut like)?;
        wait_for("The message bus", &mut bus, || {
            UnixStream::connect(folder.path().join("bus")).is_ok()
        })?;
        let systemd = own_systemd::pass_on(&address).unwrap_or_else(|reason| {
            log!("Programs in snaps may not start: {reason}");
            None
        });
        let shared = persons_services::pass_on(&address);
        let all = Self {
            bus,
            address,
            like,
            _surroundings: surroundings,
            folder,
            _systemd: systemd,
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

/// Some programs leave it to systemd to find them, and only say their name. The message bus needs the
/// whole path, so it gets corrected copies in `folder`.
fn correct_services(command: &mut Command, folder: &Path) -> Result<()> {
    const NAME: &str = "XDG_DATA_DIRS";
    let services = folder.join("dbus-1/services");
    // From the last desktop with this number.
    let _ = std::fs::remove_dir_all(folder);
    std::fs::create_dir_all(&services)?;
    let set = command.get_envs().find(|(name, _)| *name == NAME);
    let set = set.and_then(|(_, value)| value.map(Into::into));
    let others = set.or_else(|| std::env::var_os(NAME));
    let others = others.filter(|others| !others.is_empty());
    let others = others.unwrap_or_else(|| "/usr/local/share:/usr/share".into());
    let others: Vec<PathBuf> = std::env::split_paths(&others).collect();
    // The first folder that has one decides, so it is written last.
    for other in others.iter().rev() {
        let files = std::fs::read_dir(other.join("dbus-1/services"));
        for file in files.into_iter().flatten().flatten() {
            let copy = services.join(file.file_name());
            let text = std::fs::read_to_string(file.path()).unwrap_or_default();
            match with_path(&text, programs::find) {
                Some(text) => std::fs::write(copy, text)?,
                None => drop(std::fs::remove_file(copy)),
            }
        }
    }
    let all = std::iter::once(folder.to_owned()).chain(others);
    command.env(NAME, std::env::join_paths(all)?);
    Ok(())
}

/// None if it is right already, or if the program isn't there.
fn with_path(text: &str, find: impl Fn(&str) -> Option<PathBuf>) -> Option<String> {
    let run = text.lines().find_map(|line| line.strip_prefix("Exec="))?;
    let program = run.split_whitespace().next()?;
    if program.contains(['/', '"', '\'']) {
        return None;
    }
    let path = find(program)?;
    let whole = run.replacen(program, path.to_str()?, 1);
    Some(text.replacen(&format!("Exec={run}"), &format!("Exec={whole}"), 1))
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn services_get_the_whole_path_of_their_program() {
        let find = |name: &str| (name == "ghostty").then(|| PathBuf::from("/usr/bin/ghostty"));
        let text = "[D-BUS Service]\nName=one\nExec=ghostty --quiet\n";
        let whole = "[D-BUS Service]\nName=one\nExec=/usr/bin/ghostty --quiet\n";
        assert_eq!(with_path(text, find).as_deref(), Some(whole));
        assert_eq!(with_path(whole, find), None);
        assert_eq!(with_path("Exec=missing\n", find), None);
    }
}
