//! Lets the desktop have shortcuts that this computer would otherwise keep, such as Alt+Tab.
//!
//! On Linux and Windows so far. On macOS, this does nothing.

use winit::window::Window;

#[cfg(all(unix, not(target_os = "macos")))]
use linux::Taken;
#[cfg(windows)]
use windows::Taken;

#[derive(Default)]
pub struct Shortcuts {
    #[cfg(not(target_os = "macos"))]
    taken: Option<Taken>,
}

impl Shortcuts {
    /// Takes them for this window while it fills the screen, or gives them back. Must be called
    /// again whenever something about it may have changed.
    #[cfg(not(target_os = "macos"))]
    pub fn take(&mut self, window: &Window, has_focus: bool, fills_screen: bool) {
        let stays = self.taken.as_ref().is_some_and(Taken::follows_focus);
        if !fills_screen || !(has_focus || stays) {
            self.taken = None;
        } else if self.taken.is_none() {
            // Without them, the desktop still gets all other keys.
            self.taken = Taken::new(window);
        }
    }

    #[cfg(target_os = "macos")]
    pub fn take(&mut self, _: &Window, _: bool, _: bool) {}
}

#[cfg(all(unix, not(target_os = "macos")))]
mod linux {
    use std::ffi::{c_ulong, c_void};
    use std::ptr::NonNull;
    use wayland_backend::client::{Backend, ObjectId};
    use wayland_client::globals::{GlobalListContents, registry_queue_init};
    use wayland_client::protocol::wl_registry::{self, WlRegistry};
    use wayland_client::protocol::wl_seat::{self, WlSeat};
    use wayland_client::protocol::wl_surface::WlSurface;
    use wayland_client::{Connection, Dispatch, Proxy, QueueHandle, delegate_noop};
    use wayland_protocols::wp::keyboard_shortcuts_inhibit::zv1::client::{
        zwp_keyboard_shortcuts_inhibit_manager_v1::ZwpKeyboardShortcutsInhibitManagerV1 as Manager,
        zwp_keyboard_shortcuts_inhibitor_v1::ZwpKeyboardShortcutsInhibitorV1 as Inhibitor,
    };
    use winit::raw_window_handle::{
        HasDisplayHandle, HasWindowHandle, RawDisplayHandle, RawWindowHandle,
    };
    use winit::window::Window;
    use x11_dl::xlib::{self, Xlib};

    /// Gives them back when dropped, which has to happen before the window closes.
    pub enum Taken {
        X11 {
            library: Box<Xlib>,
            display: NonNull<c_void>,
        },
        Wayland {
            connection: Connection,
            inhibitor: Inhibitor,
        },
    }

    impl Taken {
        /// Whether other apps have them anyway when they are in use. Some desktops ask each
        /// time before an app may take them.
        pub fn follows_focus(&self) -> bool {
            matches!(self, Self::Wayland { .. })
        }

        pub fn new(window: &Window) -> Option<Self> {
            let display = window.display_handle().ok()?.as_raw();
            match (display, window.window_handle().ok()?.as_raw()) {
                (RawDisplayHandle::Xlib(display), RawWindowHandle::Xlib(window)) => {
                    on_x11(display.display?, window.window)
                }
                (RawDisplayHandle::Wayland(display), RawWindowHandle::Wayland(window)) => {
                    // SAFETY: both belong to the window, which is open.
                    unsafe { on_wayland(display.display, window.surface) }
                }
                _ => None,
            }
        }
    }

    impl Drop for Taken {
        fn drop(&mut self) {
            match self {
                Self::X11 { library, display } => {
                    let display = display.as_ptr().cast();
                    // SAFETY: the window's connection is still open.
                    unsafe {
                        (library.XUngrabKeyboard)(display, xlib::CurrentTime);
                        (library.XFlush)(display);
                    }
                }
                Self::Wayland {
                    connection,
                    inhibitor,
                } => {
                    inhibitor.destroy();
                    let _ = connection.flush();
                }
            }
        }
    }

    fn on_x11(display: NonNull<c_void>, window: c_ulong) -> Option<Taken> {
        let library = Box::new(Xlib::open().ok()?);
        let (this_window_too, asynchronous) = (xlib::True, xlib::GrabModeAsync);
        // SAFETY: both belong to the window, which is open.
        let result = unsafe {
            (library.XGrabKeyboard)(
                display.as_ptr().cast(),
                window,
                this_window_too,
                asynchronous,
                asynchronous,
                xlib::CurrentTime,
            )
        };
        (result == xlib::GrabSuccess).then_some(Taken::X11 { library, display })
    }

    /// # Safety
    ///
    /// They must be a `wl_display` and one of its surfaces, and stay open until the result
    /// is dropped.
    unsafe fn on_wayland(display: NonNull<c_void>, surface: NonNull<c_void>) -> Option<Taken> {
        // SAFETY: the caller promises it.
        let backend = unsafe { Backend::from_foreign_display(display.as_ptr().cast()) };
        let connection = Connection::from_backend(backend);
        // SAFETY: as above.
        let surface =
            unsafe { ObjectId::from_ptr(WlSurface::interface(), surface.as_ptr().cast()) };
        let surface = WlSurface::from_id(&connection, surface.ok()?).ok()?;
        let (globals, queue) = registry_queue_init::<Nothing>(&connection).ok()?;
        let queue = queue.handle();
        let manager: Manager = globals.bind(&queue, 1..=1, ()).ok()?;
        let seat: WlSeat = globals.bind(&queue, 1..=1, ()).ok()?;
        let inhibitor = manager.inhibit_shortcuts(&surface, &seat, &queue, ());
        connection.flush().ok()?;
        Some(Taken::Wayland {
            connection,
            inhibitor,
        })
    }

    /// Nothing that happens to these matters.
    struct Nothing;

    delegate_noop!(Nothing: ignore Manager);
    delegate_noop!(Nothing: ignore Inhibitor);

    impl Dispatch<WlSeat, ()> for Nothing {
        fn event(
            _: &mut Self,
            _: &WlSeat,
            _: wl_seat::Event,
            (): &(),
            _: &Connection,
            _: &QueueHandle<Self>,
        ) {
        }
    }

    impl Dispatch<WlRegistry, GlobalListContents> for Nothing {
        fn event(
            _: &mut Self,
            _: &WlRegistry,
            _: wl_registry::Event,
            _: &GlobalListContents,
            _: &Connection,
            _: &QueueHandle<Self>,
        ) {
        }
    }
}

#[cfg(windows)]
mod windows {
    use std::cell::RefCell;
    use std::collections::BTreeSet;
    use std::ptr::null_mut;
    use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        GetAsyncKeyState, VK_CONTROL, VK_ESCAPE, VK_F4, VK_LWIN, VK_MENU, VK_RWIN, VK_TAB,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CallNextHookEx, HC_ACTION, HHOOK, KBDLLHOOKSTRUCT, LLKHF_EXTENDED, LLKHF_UP, PostMessageW,
        SetWindowsHookExW, UnhookWindowsHookEx, WH_KEYBOARD_LL, WM_KEYDOWN, WM_KEYUP,
    };
    use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use winit::window::Window;

    /// Gives them back when dropped.
    pub struct Taken(HHOOK);

    /// What the hook needs. Windows calls it on the thread that made it, which is the window's.
    struct Target {
        window: HWND,
        /// The keys that are down and that Windows doesn't know about.
        down: BTreeSet<u32>,
    }

    thread_local! {
        static TARGET: RefCell<Option<Target>> = const { RefCell::new(None) };
    }

    impl Taken {
        pub fn follows_focus(&self) -> bool {
            false
        }

        pub fn new(window: &Window) -> Option<Self> {
            let RawWindowHandle::Win32(window) = window.window_handle().ok()?.as_raw() else {
                return None;
            };
            // SAFETY: the function has the right type and stays there. This thread handles
            // messages, as such a hook needs.
            let hook = unsafe {
                let program = GetModuleHandleW(std::ptr::null());
                SetWindowsHookExW(WH_KEYBOARD_LL, Some(on_key), program, 0)
            };
            if hook.is_null() {
                return None;
            }
            TARGET.set(Some(Target {
                window: window.hwnd.get() as HWND,
                down: BTreeSet::new(),
            }));
            Some(Self(hook))
        }
    }

    impl Drop for Taken {
        fn drop(&mut self) {
            // SAFETY: it is still there.
            unsafe { UnhookWindowsHookEx(self.0) };
            TARGET.set(None);
        }
    }

    /// Windows calls this for each key before anyone else gets it.
    unsafe extern "system" fn on_key(code: i32, message: WPARAM, details: LPARAM) -> LRESULT {
        if code == HC_ACTION as i32 {
            // SAFETY: Windows promises it for this code.
            let key = unsafe { &*(details as *const KBDLLHOOKSTRUCT) };
            if TARGET.with_borrow_mut(|target| target.as_mut().is_some_and(|it| it.takes(key))) {
                return 1;
            }
        }
        // SAFETY: these are what Windows gave. It doesn't use the first one.
        unsafe { CallNextHookEx(null_mut(), code, message, details) }
    }

    impl Target {
        /// Gives a key to the window instead of Windows, if it is part of a shortcut that
        /// Windows would keep.
        fn takes(&mut self, key: &KBDLLHOOKSTRUCT) -> bool {
            let is_up = key.flags & LLKHF_UP != 0;
            if is_up {
                // If Windows saw it go down, it also has to see it go up.
                if !self.down.remove(&key.vkCode) {
                    return false;
                }
            } else if is_shortcut(key) {
                self.down.insert(key.vkCode);
            } else {
                return false;
            }
            let extended = u32::from(key.flags & LLKHF_EXTENDED != 0);
            let mut details = 1 | (key.scanCode & 0xff) << 16 | extended << 24;
            if is_up {
                details |= 0b11 << 30;
            }
            let message = if is_up { WM_KEYUP } else { WM_KEYDOWN };
            // SAFETY: nothing in it is a pointer. It fails if the window has just closed.
            unsafe { PostMessageW(self.window, message, key.vkCode as usize, details as isize) };
            true
        }
    }

    fn is_shortcut(key: &KBDLLHOOKSTRUCT) -> bool {
        // SAFETY: it only reads the keyboard's state.
        let is_down = |key: u16| unsafe { GetAsyncKeyState(key.into()) } < 0;
        match key.vkCode as u16 {
            VK_LWIN | VK_RWIN => true,
            VK_TAB | VK_F4 => is_down(VK_MENU),
            VK_ESCAPE => is_down(VK_MENU) || is_down(VK_CONTROL),
            _ => false,
        }
    }
}
