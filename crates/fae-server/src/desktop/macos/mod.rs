//! The desktop that is open on a Mac.

mod capture;
mod cursor;
mod in_front;
mod keyboard;
mod mouse;
mod screen;

pub use super::attached::*;
pub use super::unix::*;
pub use in_front::InFront;
pub use screen::Mac as This;

use objc2::rc::autoreleasepool;
use objc2_app_kit::NSPasteboard;
use tokio::net::TcpStream;

/// Every Mac with macOS 12.3 or later has what Fae needs.
pub fn check() -> Result<(), String> {
    Ok(())
}

/// macOS has no way that is safe to call from Rust to make one thread less important.
pub fn stand_back() {}

pub fn speed_up(_: &TcpStream) {}

/// Tells when something new is on the clipboard.
pub fn clipboard_changes() -> u64 {
    autoreleasepool(|_| NSPasteboard::generalPasteboard().changeCount() as u64)
}
