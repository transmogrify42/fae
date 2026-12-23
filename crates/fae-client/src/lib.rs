//! Desktop client for the Fae virtual desktop system.

mod keys;
mod picture;
pub mod session;
mod window;

use fae_protocol::names::Which;
use std::process::Stdio;

/// Shows a desktop on this computer in a window, until the person closes it or the
/// session ends. Must be called on the program's main thread, as must [`show_over_ssh`].
#[cfg(unix)]
pub fn show(desktop: std::os::unix::net::UnixStream) -> Result<(), String> {
    window::show(async {
        let ready = desktop.set_nonblocking(true);
        let stream = ready.and_then(|()| tokio::net::UnixStream::from_std(desktop));
        stream
            .map(tokio::net::UnixStream::into_split)
            .map_err(|reason| format!("Can't use the connection: {reason}"))
    })
}

/// Shows a desktop on another computer. The person's own `ssh` command signs in there, so
/// its settings, keys and questions work as usual.
pub fn show_over_ssh(computer: &str, desktop: Option<&Which>) -> Result<(), String> {
    let mut ssh = tokio::process::Command::new("ssh");
    // `Which` allows nothing that a shell would treat specially.
    ssh.args(["-T", "--", computer, "fae", "relay"])
        .args(desktop.map(ToString::to_string))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped());
    window::show(async move {
        let mut ssh = ssh
            .spawn()
            .map_err(|reason| format!("Can't run ssh: {reason}"))?;
        let from = ssh.stdout.take().expect("the output is piped");
        let to = ssh.stdin.take().expect("the input is piped");
        Ok((from, to))
    })
}
