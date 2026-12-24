//! The library that gives devices to the programs in the desktop, such as a camera.

use std::ffi::OsString;
use std::io;
use std::path::Path;
use std::process::Command;

/// Makes the programs that `command` starts load it. `folder` is one that only this person can
/// open.
pub fn prepare(command: &mut Command, folder: &Path) -> io::Result<()> {
    let library = folder.join("devices.so");
    // A program from the last desktop with this number could still use the old file.
    let _ = std::fs::remove_file(&library);
    std::fs::write(&library, fae_devices::LIBRARY)?;
    let mut libraries = OsString::from(&library);
    if let Some(others) = std::env::var_os("LD_PRELOAD") {
        libraries.push(":");
        libraries.push(others);
    }
    command.env("LD_PRELOAD", libraries);
    // Programs that were built to find mistakes in memory refuse to start otherwise.
    if std::env::var_os("ASAN_OPTIONS").is_none() {
        command.env("ASAN_OPTIONS", "verify_asan_link_order=0");
    }
    Ok(())
}
