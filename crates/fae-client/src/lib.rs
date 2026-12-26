//! Desktop client for the Fae virtual desktop system.

mod another_device;
mod asking;
mod av1;
mod browser;
mod call;
mod camera;
mod capture;
mod cards;
mod channels;
mod chat;
mod chat_window;
mod chats;
mod clipboard;
mod composer;
mod connecting;
mod courier;
mod decoder;
mod device;
mod exact;
mod faces;
mod files;
mod finding;
mod fingers;
mod gamepads;
pub mod identity;
mod images;
mod kept;
mod keychain;
mod keys;
mod layout;
#[cfg(target_os = "macos")]
mod links;
pub mod local;
mod markdown;
#[cfg(target_os = "macos")]
mod menu;
mod monitors;
mod mouse3d;
pub mod network;
mod one_app;
mod overlay;
mod panel;
mod pcsc;
mod pen;
mod people;
mod picture;
mod player;
mod prose;
mod recordings;
mod rooms;
mod security_keys;
mod serial_port;
pub mod service;
pub mod session;
mod settings;
mod shapes;
mod shortcuts;
pub mod sound;
pub mod ssh;
mod ssh_questions;
mod start;
mod themes;
mod timeline;
pub mod tunnel;
mod ui;
mod usb;
mod wake;
mod watching;
mod window;

pub use channels::ForChannel;
use fae_protocol::link::{Link, Place};
use fae_protocol::names::Which;
use identity::{Identity, Proof};
pub use ssh_questions::answer as answer_ssh;
pub use start::{FindLocal, Local};
use std::sync::Arc;

/// What the person wants from every desktop.
#[derive(Debug, Default, Clone)]
pub struct Options {
    /// Never get a color for each pixel or exact pictures.
    pub less_data: bool,
    /// The most that pictures may take, in kilobits per second.
    pub limit: Option<u32>,
    /// What programs in the desktop can talk to.
    pub channels: Arc<[ForChannel]>,
    /// Where the desktop is, for the list in the start window. Empty if it doesn't belong there.
    pub address: String,
}

/// Opens a window where someone can choose a desktop, and then shows that one. If they come from a
/// link, it asks about that first. Must be called on the program's main thread, like all of these.
pub fn start(find_local: FindLocal, link: Option<String>) -> Result<(), String> {
    window::start(find_local, link)
}

fn show_route(route: impl session::Route + Send + 'static, options: Options) -> Result<(), String> {
    let found = start::Found {
        begin: start::begin(route),
        runtime: None,
    };
    window::show(found, options)
}

/// Shows a desktop on this computer in a window, until the person closes it or the
/// session ends. Must be called on the program's main thread, like the other two.
pub fn show(desktop: Local, options: Options) -> Result<(), String> {
    let found = start::Found {
        begin: start::begin_local(desktop),
        runtime: None,
    };
    window::show(found, options)
}

/// Shows a desktop on another computer. The person's own `ssh` command signs in there, so
/// its settings, keys and questions work as usual.
pub fn show_over_ssh(
    computer: &str,
    desktop: Option<&Which>,
    options: Options,
) -> Result<(), String> {
    show_route(ssh::Ssh::new(computer, desktop, None), options)
}

/// Starts an app on another computer and shows only that, in the same way.
pub fn run_over_ssh(computer: &str, app: &[String], options: Options) -> Result<(), String> {
    show_route(ssh::Ssh::run(computer, app), options)
}

/// Shows the desktop that a link leads to. On the computer that used it first, the same link
/// works again.
pub fn show_link(link: Link, options: Options) -> Result<(), String> {
    show_route(network::Network::new(link), options)
}

/// Shows a desktop that has a password.
pub fn show_with_password(place: Place, password: String, options: Options) -> Result<(), String> {
    show_route(network::Network::with_password(place, password), options)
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
    let found = start::sign_in(place, account, desktop, proof, device, terminal)?;
    window::show(found, options)
}
