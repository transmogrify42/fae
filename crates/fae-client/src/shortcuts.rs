//! Lets the desktop have shortcuts that this computer would otherwise keep, such as Alt+Tab.
//!
//! Only on Linux so far. Elsewhere, this does nothing.

use winit::window::Window;

#[derive(Default)]
pub struct Shortcuts {
    #[cfg(all(unix, not(target_os = "macos")))]
    taken: Option<linux::Taken>,
}

impl Shortcuts {
    /// Takes them for this window, or gives them back. Must be called again whenever the
    /// answer to `wanted` may have changed.
    #[cfg(all(unix, not(target_os = "macos")))]
    pub fn take(&mut self, window: &Window, wanted: bool) {
        if !wanted {
            self.taken = None;
        } else if self.taken.is_none() {
            // Without them, the desktop still gets all other keys.
            self.taken = linux::Taken::new(window);
        }
    }

    #[cfg(not(all(unix, not(target_os = "macos"))))]
    pub fn take(&mut self, _: &Window, _: bool) {}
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
