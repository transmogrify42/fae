//! Server for the Fae virtual desktop system.
//!
//! [`probe`] reports what this machine's GPUs can do. `desktop` runs virtual desktops on
//! Linux. Nothing can connect to one yet.

#[cfg(target_os = "linux")]
pub mod desktop;
pub mod probe;
