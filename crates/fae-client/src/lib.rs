//! Desktop client for the Fae virtual desktop system.

mod browser;
mod capture;
mod clipboard;
mod exact;
pub mod identity;
mod keychain;
mod keys;
mod layout;
#[cfg(unix)]
pub mod local;
pub mod network;
mod overlay;
mod panel;
mod picture;
pub mod service;
pub mod session;
mod shapes;
mod shortcuts;
pub mod ssh;
pub mod tunnel;
mod window;

use fae_protocol::link::{Link, Place};
use fae_protocol::names::Which;
use identity::{Identity, Proof};
use std::sync::Arc;

/// What the person wants from every desktop.
#[derive(Debug, Default, Clone, Copy)]
pub struct Options {
    /// Never get a color for each pixel or exact pictures.
    pub less_data: bool,
    /// The most that pictures may take, in kilobits per second.
    pub limit: Option<u32>,
}

/// Shows a desktop on this computer in a window, until the person closes it or the
/// session ends. Must be called on the program's main thread, like the other two.
#[cfg(unix)]
pub fn show(desktop: std::os::unix::net::UnixStream, options: Options) -> Result<(), String> {
    window::show(local::Local(Some(desktop)), options)
}

/// Shows a desktop on another computer. The person's own `ssh` command signs in there, so
/// its settings, keys and questions work as usual.
pub fn show_over_ssh(
    computer: &str,
    desktop: Option<&Which>,
    options: Options,
) -> Result<(), String> {
    window::show(ssh::Ssh::new(computer, desktop), options)
}

/// Shows the desktop that a link leads to. On the computer that used it first, the same link
/// works again.
pub fn show_link(link: Link, options: Options) -> Result<(), String> {
    window::show(network::Network::new(link), options)
}

/// Shows a desktop that has a password.
pub fn show_with_password(place: Place, password: String, options: Options) -> Result<(), String> {
    window::show(network::Network::with_password(place, password), options)
}

/// Signs in to the managed service on another computer in the terminal, and then shows a desktop
/// there.
pub fn show_from_service(
    place: Place,
    account: Option<&str>,
    desktop: Option<&Which>,
    proof: Option<Proof>,
    device: Option<Identity>,
    terminal: &mut impl service::Terminal,
    options: Options,
) -> Result<(), String> {
    // The connection belongs to this runtime, also after it is handed to the session.
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()
        .map_err(|reason| format!("Can't connect: {reason}"))?;
    let device = device.map(Arc::new);
    let sign_in = service::sign_in(place, account, desktop, proof, device, terminal);
    let service = runtime.block_on(sign_in)?;
    window::show(service, options)
}
