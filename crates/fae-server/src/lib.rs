//! Server for the Fae virtual desktop system.
//!
//! [`probe`] reports what this machine's GPUs can do. [`desktop`] runs virtual desktops on Linux,
//! and shares the one that is open on macOS and Windows. `daemon` gives one person
//! an address for all of theirs, and `service` is for many people, both on Linux.

// Only virtual desktops have devices and more for their apps, and only Linux has those.
#![cfg_attr(not(target_os = "linux"), allow(dead_code, unused_imports))]

/// Writes a line to the log: the desktop's own, or the managed service's. `eprintln!` would end
/// the desktop when that fails, for example because the disk is full.
macro_rules! log {
    ($($text:tt)*) => {{
        use std::io::Write;
        let _ = writeln!(std::io::stderr(), $($text)*);
    }};
}

mod chat;
#[cfg(target_os = "linux")]
pub mod daemon;
pub mod desktop;
pub mod identity;
pub mod probe;
#[cfg(target_os = "linux")]
pub mod service;
mod web;
