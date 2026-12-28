//! Programs that a desktop runs or needs.

pub use super::Program;

use std::path::PathBuf;
use std::process::{Command, Stdio};

/// Checks that this computer has what every desktop needs.
pub fn check() -> Result<(), String> {
    if find("Xwayland").is_none() {
        return Err(
            "Xwayland is not installed. It comes in a package called xorg-x11-server-Xwayland \
             or xwayland"
                .into(),
        );
    }
    // SAFETY: loading it only runs its own setup, which every program that draws relies on.
    unsafe { libloading::Library::new("libEGL.so.1") }.map_err(|_| {
        "The graphics library EGL is not installed. It comes in packages called \
         mesa-libEGL and libglvnd-egl, or libegl1"
    })?;
    Ok(())
}

/// Has the system take back every large piece of memory as soon as nothing needs it. Otherwise the C
/// library keeps them for others. x264 asks for far more than it uses, and what it got from there
/// counted as used.
pub fn give_memory_back() {
    // SAFETY: this only changes a setting. If it fails, everything still works.
    #[cfg(target_env = "gnu")]
    unsafe {
        libc::mallopt(libc::M_MMAP_THRESHOLD, 1 << 20);
    }
}

/// Finds a program the way a shell does.
pub fn find(name: &str) -> Option<PathBuf> {
    let folders = std::env::var_os("PATH")?;
    std::env::split_paths(&folders)
        .map(|folder| folder.join(name))
        .find(|path| path.is_file())
}

/// Runs a small tool with this input, and says whether it worked.
pub fn run_with_input(command: &mut Command, input: &str) -> bool {
    use std::io::Write;
    let child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
    let Ok(mut child) = child else { return false };
    let mut pipe = child.stdin.take().expect("the input is piped");
    let sent = pipe.write_all(input.as_bytes()).is_ok();
    drop(pipe);
    child.wait().is_ok_and(|status| status.success()) && sent
}
