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

/// Finds a program the way a shell does.
pub fn find(name: &str) -> Option<PathBuf> {
    let folders = std::env::var_os("PATH")?;
    std::env::split_paths(&folders)
        .map(|folder| folder.join(name))
        .find(|path| path.is_file())
}

/// What a program says about its version. Empty if it can't.
pub fn version(program: &str) -> String {
    let answer = Command::new(program).arg("--version").output();
    answer.map_or_else(
        |_| String::new(),
        |answer| String::from_utf8_lossy(&answer.stdout).into(),
    )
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
