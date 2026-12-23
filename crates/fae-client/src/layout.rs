//! The layout of this computer's keyboard, in the words of XKB, which Linux desktops use.

use std::sync::Arc;

#[cfg(all(unix, not(target_os = "macos")))]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(all(unix, not(target_os = "macos")))]
mod wayland;
#[cfg(windows)]
mod windows;
#[cfg(all(unix, not(target_os = "macos")))]
mod x11;

#[cfg(all(unix, not(target_os = "macos")))]
pub use linux::Layout;
#[cfg(target_os = "macos")]
pub use macos::Layout;
#[cfg(windows)]
pub use windows::Layout;

/// What this computer says about the layout.
#[derive(Debug, Clone, PartialEq)]
pub enum Known {
    /// Parts of XKB's symbols, such as `de(nodeadkeys)+ctrl(nocaps)`.
    Name(String),
    /// XKB's complete text, and which of the layouts in it is on.
    #[cfg_attr(
        any(target_os = "macos", windows),
        expect(dead_code, reason = "only Wayland gives this")
    )]
    Keymap(Arc<str>, u8),
}
