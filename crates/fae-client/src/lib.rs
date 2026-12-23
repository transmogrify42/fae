//! Desktop client for the Fae virtual desktop system.

mod keys;
#[cfg(unix)]
pub mod local;
pub mod network;
mod picture;
pub mod session;
mod ssh;
mod window;

use fae_protocol::link::Link;
use fae_protocol::names::Which;

/// Shows a desktop on this computer in a window, until the person closes it or the
/// session ends. Must be called on the program's main thread, like the other two.
#[cfg(unix)]
pub fn show(desktop: std::os::unix::net::UnixStream) -> Result<(), String> {
    window::show(local::Local(Some(desktop)), Vec::new())
}

/// Shows a desktop on another computer. The person's own `ssh` command signs in there, so
/// its settings, keys and questions work as usual.
pub fn show_over_ssh(computer: &str, desktop: Option<&Which>) -> Result<(), String> {
    window::show(ssh::Ssh::new(computer, desktop), Vec::new())
}

/// Shows the desktop that a link leads to.
pub fn show_link(link: Link) -> Result<(), String> {
    let secret = link.secret.to_vec();
    window::show(network::Network::new(link), secret)
}
