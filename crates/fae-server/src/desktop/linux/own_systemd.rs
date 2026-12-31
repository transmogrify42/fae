//! A systemd only for one desktop. Programs in snaps, terminals and GNOME's services ask systemd to
//! start things for them. The person's own can't do that here, because it doesn't know this desktop.

use super::own_session::end_with_fae;
use super::programs::Program;
use std::error::Error;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};
use zbus::blocking::{Connection, Proxy};
use zbus::zvariant::{OwnedObjectPath, Value};

type Result<T> = std::result::Result<T, Box<dyn Error>>;

const PROGRAMS: [&str; 2] = ["/usr/lib/systemd/systemd", "/lib/systemd/systemd"];
const NAME: &str = "org.freedesktop.systemd1";
const PLACE: &str = "/org/freedesktop/systemd1";
const MANAGER: &str = "org.freedesktop.systemd1.Manager";

/// What it starts first, and what it starts once there is a picture.
const BUS: &str = "fae-bus.target";
const DESKTOP: &str = "fae-desktop.target";

/// How long its programs get to end, in seconds. Fae waits a little longer than this for systemd, so
/// that it can still end those that don't want to.
const PATIENCE: u32 = 2;

/// It needs a part of the person's own to run in. None without that.
pub fn find() -> Option<(&'static str, PathBuf)> {
    let folder = PathBuf::from(std::env::var_os("XDG_RUNTIME_DIR")?);
    let is_there = folder.join("systemd/private").exists()
        // Before that, only root may divide what a person has.
        && Path::new("/sys/fs/cgroup/cgroup.controllers").exists();
    let program = PROGRAMS.into_iter().find(|path| Path::new(path).exists())?;
    is_there.then_some((program, folder))
}

/// Where the message bus also listens. Snaps may only use a bus with such a name, or the person's own.
/// It can't be guessed, so nobody else can take it first.
pub fn bus_name() -> Result<String> {
    let mut number = [0; 16];
    aws_lc_rs::rand::fill(&mut number).map_err(|_| "Can't make a random name")?;
    Ok(format!("/tmp/dbus-{:032x}", u128::from_ne_bytes(number)))
}

/// Starts it with the message bus, which gets the address `bus` in `run` and the name `bus_name`. It
/// has the variables of `like`.
pub fn start(
    (program, persons): (&str, PathBuf),
    like: &Command,
    run: &Path,
    bus_name: &str,
) -> Result<Program> {
    if let Err(reason) = leave_login() {
        log!("Snaps may not start: {reason}");
    }
    write_units(&run.join("systemd/user"), &persons, bus_name)?;
    let mut command = Command::new("systemd-run");
    command.args(["--user", "--scope", "--quiet", "--collect"]);
    command.args(["--property=Delegate=yes", "--", "env"]);
    // These are about whoever started Fae.
    for name in ["NOTIFY_SOCKET", "MANAGERPID", "INVOCATION_ID", "LISTEN_FDS"] {
        command.args(["-u", name]);
    }
    let (set, gone): (Vec<_>, Vec<_>) = like.get_envs().partition(|(_, value)| value.is_some());
    for (name, _) in gone {
        command.arg("-u").arg(name);
    }
    for (name, value) in set {
        let mut both = name.to_owned();
        both.push("=");
        both.push(value.unwrap_or_default());
        command.arg(both);
    }
    command.arg(format!("XDG_RUNTIME_DIR={}", run.display()));
    command.args([program, "--user", "--log-target=console"]);
    command.arg(format!("--unit={BUS}"));
    command.stdin(Stdio::null()).stdout(super::to_errors());
    end_with_fae(&mut command);
    Ok(Program::start(&mut command)?)
}

/// Someone who starts Fae over SSH or in a text console has it in the part of the system that belongs to
/// their login. Only root may take programs out of there, so this systemd couldn't start snaps. The
/// person's own can ask for that, and what Fae starts from now on is in the new place too.
fn leave_login() -> Result<()> {
    if !is_in_login(&std::fs::read_to_string(OWN_PLACE)?) {
        return Ok(());
    }
    let number = std::process::id();
    let unit = format!("fae-desktop-{number}.scope");
    let properties = [("PIDs", Value::from(vec![number]))];
    let others: [(&str, Vec<(&str, Value)>); 0] = [];
    let bus = Connection::session()?;
    let manager = Proxy::new(&bus, NAME, PLACE, MANAGER)?;
    let how = (unit, "fail", &properties[..], &others[..]);
    manager.call::<_, _, OwnedObjectPath>("StartTransientUnit", &how)?;
    let until = Instant::now() + Duration::from_secs(2);
    while is_in_login(&std::fs::read_to_string(OWN_PLACE)?) {
        if Instant::now() > until {
            return Err("systemd didn't move Fae out of the login".into());
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    Ok(())
}

const OWN_PLACE: &str = "/proc/self/cgroup";

/// What systemd runs for a person is below `user@`, and they may move it around there.
fn is_in_login(place: &str) -> bool {
    place.contains("/session-") && !place.contains("/user@")
}

fn write_units(folder: &Path, persons: &Path, bus_name: &str) -> Result<()> {
    std::fs::create_dir_all(folder)?;
    // The person's own does what these start, such as backups. Once is enough.
    for other in ["timers.target", "paths.target", "sockets.target"] {
        symlink("/dev/null", folder.join(other))?;
    }
    let bus = "[Unit]\nRequires=dbus.socket\nAfter=dbus.socket\n";
    std::fs::write(folder.join(BUS), bus)?;
    let socket = folder.join("dbus.socket.d");
    std::fs::create_dir_all(&socket)?;
    let also = format!("[Socket]\nListenStream=@{bus_name}\nExecStartPost=\n");
    std::fs::write(socket.join("fae.conf"), also)?;
    let desktop = "[Unit]\nBindsTo=graphical-session.target\n";
    std::fs::write(folder.join(DESKTOP), desktop)?;
    // Only systemd itself needs a folder of its own. Snaps expect everything else in the usual one.
    let own_folder = format!("Environment=XDG_RUNTIME_DIR={}\n", persons.display());
    // systemd forgets this from its start. Without it, GNOME has no windows for choosing files and
    // folders, for printing and for sharing the screen.
    let usual = own_folder
        + "Environment=XDG_SESSION_TYPE=wayland\n"
        + &format!("Environment=DBUS_SESSION_BUS_ADDRESS=unix:abstract={bus_name}\n");
    for (kind, name, more) in [
        ("service", "Service", usual.as_str()),
        ("scope", "Scope", ""),
    ] {
        let folder = folder.join(format!("{kind}.d"));
        std::fs::create_dir_all(&folder)?;
        let text = format!("[{name}]\nTimeoutStopSec={PATIENCE}\n{more}");
        std::fs::write(folder.join("fae.conf"), text)?;
    }
    Ok(())
}

/// Tells it about the screen, and starts what waits for one.
pub fn show(bus: &Connection, variables: impl Iterator<Item = String>) -> zbus::Result<()> {
    let manager = Proxy::new(bus, NAME, PLACE, MANAGER)?;
    manager.call::<_, _, ()>("SetEnvironment", &variables.collect::<Vec<_>>())?;
    manager.call::<_, _, OwnedObjectPath>("StartUnit", &(DESKTOP, "replace"))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_login_is_left() {
        let user = "0::/user.slice/user-7.slice";
        assert!(is_in_login(&format!("{user}/session-804.scope\n")));
        assert!(!is_in_login(&format!(
            "{user}/user@7.service/app.slice/a.scope\n"
        )));
        assert!(!is_in_login("0::/system.slice/fae.service\n"));
    }

    #[test]
    fn it_only_starts_what_belongs_to_the_desktop() {
        let folder = std::env::temp_dir().join(format!("fae-units-{}", std::process::id()));
        write_units(&folder, Path::new("/run/user/7"), "/tmp/dbus-7").unwrap();
        for other in ["timers.target", "paths.target", "sockets.target"] {
            let to = std::fs::read_link(folder.join(other)).unwrap();
            assert_eq!(to, Path::new("/dev/null"));
        }
        let service = std::fs::read_to_string(folder.join("service.d/fae.conf")).unwrap();
        assert!(service.contains("XDG_RUNTIME_DIR=/run/user/7\n"));
        assert!(service.contains("XDG_SESSION_TYPE=wayland\n"));
        assert!(service.contains("BUS_ADDRESS=unix:abstract=/tmp/dbus-7\n"));
        let socket = std::fs::read_to_string(folder.join("dbus.socket.d/fae.conf")).unwrap();
        assert!(socket.contains("ListenStream=@/tmp/dbus-7\n"));
        std::fs::remove_dir_all(folder).unwrap();
    }
}
