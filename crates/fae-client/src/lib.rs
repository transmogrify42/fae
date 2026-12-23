//! Desktop client for the Fae virtual desktop system.

mod exact;
mod keychain;
mod keys;
mod layout;
#[cfg(unix)]
pub mod local;
pub mod network;
mod picture;
pub mod session;
mod shortcuts;
pub mod ssh;
mod window;

use fae_protocol::link::{Link, Place};
use fae_protocol::names::Which;

/// Shows a desktop on this computer in a window, until the person closes it or the
/// session ends. Must be called on the program's main thread, like the other two.
#[cfg(unix)]
pub fn show(desktop: std::os::unix::net::UnixStream) -> Result<(), String> {
    window::show(local::Local(Some(desktop)))
}

/// Shows a desktop on another computer. The person's own `ssh` command signs in there, so
/// its settings, keys and questions work as usual.
pub fn show_over_ssh(computer: &str, desktop: Option<&Which>) -> Result<(), String> {
    window::show(ssh::Ssh::new(computer, desktop))
}

/// Shows the desktop that a link leads to. On the computer that used it first, the same link
/// works again.
pub fn show_link(link: Link) -> Result<(), String> {
    window::show(network::Network::new(link))
}

/// Shows a desktop that has a password.
pub fn show_with_password(place: Place, password: String) -> Result<(), String> {
    window::show(network::Network::with_password(place, password))
}
