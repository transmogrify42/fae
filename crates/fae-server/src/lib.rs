//! Server for the Fae virtual desktop system.
//!
//! [`probe`] reports what this machine's GPUs can do. `desktop` runs virtual desktops on
//! Linux, and `service` is for those of many people.

/// Writes a line to the log: the desktop's own, or the managed service's. `eprintln!` would end the desktop when that fails, for
/// example because the disk is full.
#[cfg(target_os = "linux")]
macro_rules! log {
    ($($text:tt)*) => {{
        use std::io::Write;
        let _ = writeln!(std::io::stderr(), $($text)*);
    }};
}

#[cfg(target_os = "linux")]
pub mod desktop;
pub mod probe;
#[cfg(target_os = "linux")]
pub mod service;
#[cfg(target_os = "linux")]
mod web;
