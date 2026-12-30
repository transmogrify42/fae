//! PipeWire for one desktop, apart from the computer's own. It connects pictures, and gives speakers to the
//! apps that speak to it themselves. Most find Fae's sound server without it.

use super::own_session::{copy_variables, end_with_fae, wait_for};
use super::programs::{self, Program};
use super::sockets::RunFolder;
use std::error::Error;
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::process::Command;

type Result<T> = std::result::Result<T, Box<dyn Error>>;

/// The programs and the packages that usually have them.
pub const NEEDED: [(&str, &str); 2] = [("pipewire", "pipewire"), ("wireplumber", "wireplumber")];

/// What programs need to find it, with the folder of its socket.
pub const PLACE: &str = "PIPEWIRE_RUNTIME_DIR";

const SPEAKERS: &str = include_str!("pipewire_speakers.conf");
const CONNECTIONS: &str = include_str!("pipewire_connections.conf");

/// They stop in this order.
pub struct OwnPipeWire {
    _speakers: Program,
    _connections: Program,
    _all: Program,
}

/// For a desktop that has no folder for sockets yet. None if it isn't installed.
pub fn beside(command: &mut Command, folder: &Path) -> Result<Option<(OwnPipeWire, RunFolder)>> {
    let is_there = |(program, _): &(&str, &str)| programs::find(program).is_some();
    if !NEEDED.iter().all(is_there) {
        return Ok(None);
    }
    let sockets = RunFolder::create(folder)?;
    command.env(PLACE, sockets.path());
    let like = |program: &str| {
        let mut one = Command::new(program);
        copy_variables(command, &mut one);
        one
    };
    let pipewire = OwnPipeWire::start(like, sockets.path(), folder);
    if pipewire.is_err() {
        command.env_remove(PLACE);
    }
    Ok(Some((pipewire?, sockets)))
}

impl OwnPipeWire {
    /// `command` makes a program that finds the desktop. `sockets` is where they find PipeWire, and `folder`
    /// is the one of the desktop, where its sound is served already.
    pub fn start(command: impl Fn(&str) -> Command, sockets: &Path, folder: &Path) -> Result<Self> {
        let start = |mut command: Command| {
            end_with_fae(&mut command);
            Program::start(&mut command)
        };
        let mut all = start(command("pipewire"))?;
        wait_for("PipeWire", &mut all, || {
            UnixStream::connect(sockets.join("pipewire-0")).is_ok()
        })?;
        let config = folder.join("speakers.conf");
        std::fs::write(&config, SPEAKERS)?;
        let mut speakers = command("pipewire");
        speakers.arg("--config").arg(&config);
        // The pipe that it writes into is there.
        speakers.current_dir(folder);
        let speakers = start(speakers)?;

        let mut connections = command("wireplumber");
        // What it remembers about this desktop isn't for the person's own sound.
        connections.env("XDG_STATE_HOME", folder);
        connects_only(&mut connections, folder)?;
        Ok(Self {
            _speakers: speakers,
            _connections: start(connections)?,
            _all: all,
        })
    }
}

/// Has WirePlumber connect programs and leave devices alone. Version 0.4, as in Ubuntu 24.04, knows no
/// profiles, but can be told which parts it should load.
fn connects_only(wireplumber: &mut Command, folder: &Path) -> Result<()> {
    if knows_profiles(&programs::version("wireplumber")) {
        wireplumber.args(["--profile", "video-only"]);
    } else {
        let config = folder.join("connections.conf");
        std::fs::write(&config, CONNECTIONS)?;
        wireplumber.arg("--config-file").arg(&config);
    }
    Ok(())
}

fn knows_profiles(version: &str) -> bool {
    !version.contains("libwireplumber 0.4.")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn older_versions_of_wireplumber_have_a_file_instead_of_profiles() {
        let of = |number| {
            format!(
                "wireplumber\nCompiled with libwireplumber {number}\nLinked with libwireplumber {number}\n"
            )
        };
        assert!(!knows_profiles(&of("0.4.17")));
        assert!(knows_profiles(&of("0.5.13")));
        assert!(knows_profiles(""));
    }
}
