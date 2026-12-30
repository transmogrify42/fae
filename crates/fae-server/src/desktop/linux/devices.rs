//! The library that gives devices to the programs in the desktop, such as a camera.

use std::ffi::OsString;
use std::io;
use std::path::Path;
use std::process::Command;

const PRELOAD: &str = "LD_PRELOAD";

/// Makes `command` and what it starts load a library before all others. `library` is where to put it.
pub fn preload(command: &mut Command, library: &Path, contents: &[u8]) -> io::Result<()> {
    // A program from the last desktop with this number could still use the old file.
    let _ = std::fs::remove_file(library);
    std::fs::write(library, contents)?;
    let own = command.get_envs().find(|(name, _)| *name == PRELOAD);
    let others = own.map_or_else(
        || std::env::var_os(PRELOAD),
        |(_, value)| value.map(OsString::from),
    );
    let mut all = OsString::from(library);
    if let Some(others) = others.filter(|others| !others.is_empty()) {
        all.push(":");
        all.push(others);
    }
    command.env(PRELOAD, all);
    Ok(())
}

/// Makes the programs that `command` starts load it. `folder` is one that only this person can
/// open.
pub fn prepare(command: &mut Command, folder: &Path) -> io::Result<()> {
    preload(command, &folder.join("devices.so"), fae_devices::LIBRARY)?;
    // Programs that were built to find mistakes in memory refuse to start otherwise.
    if std::env::var_os("ASAN_OPTIONS").is_none() {
        command.env("ASAN_OPTIONS", "verify_asan_link_order=0");
    }
    Ok(())
}
