//! Programs that a desktop runs, and stops when it ends.

use rustix::process::{Pid, Signal, kill_process_group};
use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

/// How long programs get to finish by themselves.
const PATIENCE: Duration = Duration::from_secs(3);

/// A program that stops when this is dropped, along with everything in its group.
pub struct Program(Child);

impl Program {
    pub fn start(command: &mut Command) -> Result<Self, String> {
        let name = command.get_program().display().to_string();
        let child = command.process_group(0).spawn();
        child
            .map(Self)
            .map_err(|reason| format!("Can't start {name}: {reason}"))
    }

    pub fn has_ended(&mut self) -> bool {
        !matches!(self.0.try_wait(), Ok(None))
    }

    /// Its input and output, if both were piped.
    pub fn pipes(&mut self) -> Option<(std::process::ChildStdin, std::process::ChildStdout)> {
        Some((self.0.stdin.take()?, self.0.stdout.take()?))
    }

    /// What it writes, if its output was piped.
    pub fn output(&mut self) -> Option<std::process::ChildStdout> {
        self.0.stdout.take()
    }
}

impl Drop for Program {
    fn drop(&mut self) {
        let group = Pid::from_child(&self.0);
        // These fail if everything has already ended, which is fine.
        let _ = kill_process_group(group, Signal::TERM);
        let asked = Instant::now();
        while !self.has_ended() && asked.elapsed() < PATIENCE {
            std::thread::sleep(Duration::from_millis(20));
        }
        let _ = kill_process_group(group, Signal::KILL);
        let _ = self.0.wait();
    }
}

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
