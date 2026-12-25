//! Keeps other programs from capturing the window, if the desktop's policies want that.
//!
//! Only Windows can do it. macOS has the same setting, but its newer way to capture ignores it
//! since version 15. Linux has nothing like it.

use winit::window::Window;

/// Whether this system can. Desktops that need it refuse clients that can't.
pub const CAN_BLOCK: bool = cfg!(windows);

/// Fails if other programs could still capture the window.
#[cfg(windows)]
pub fn block(window: &Window, is_on: bool) -> Result<(), String> {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        SetWindowDisplayAffinity, WDA_EXCLUDEFROMCAPTURE, WDA_MONITOR, WDA_NONE,
    };
    use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};

    let handle = window.window_handle().map(|handle| handle.as_raw());
    let Ok(RawWindowHandle::Win32(handle)) = handle else {
        return Err(FAILED.into());
    };
    let set = |affinity| {
        // SAFETY: the window is open for as long as this borrows it.
        unsafe { SetWindowDisplayAffinity(handle.hwnd.get() as _, affinity) != 0 }
    };
    // Windows before version 10 2004 only knows the second one, which shows black.
    let is_set = if is_on {
        set(WDA_EXCLUDEFROMCAPTURE) || set(WDA_MONITOR)
    } else {
        // If that fails, others only see less than they may.
        set(WDA_NONE);
        true
    };
    is_set.then_some(()).ok_or_else(|| FAILED.into())
}

#[cfg(not(windows))]
pub fn block(_: &Window, is_on: bool) -> Result<(), String> {
    (!is_on).then_some(()).ok_or_else(|| FAILED.into())
}

const FAILED: &str = "This desktop blocks screen capture, and that doesn't work here";
