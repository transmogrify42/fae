//! Files that people drag here from other programs, on Linux with Wayland.
//!
//! winit has events for them, but doesn't send them there. This does it instead.

use winit::event::WindowEvent;
use winit::event_loop::OwnedDisplayHandle;
use winit::window::WindowId;

#[cfg(all(unix, not(target_os = "macos")))]
pub use wayland::Drops;

/// winit does it itself here.
#[cfg(any(target_os = "macos", windows))]
pub struct Drops;

#[cfg(any(target_os = "macos", windows))]
impl Drops {
    pub fn watch(
        _: OwnedDisplayHandle,
        _: impl Fn(WindowId, WindowEvent) + Send + 'static,
    ) -> Self {
        Self
    }

    pub fn allow(&self, _: impl Iterator<Item = WindowId>) {}
}

#[cfg(all(unix, not(target_os = "macos")))]
mod wayland {
    use super::{OwnedDisplayHandle, WindowEvent, WindowId};
    use rustix::event::{PollFd, PollFlags, Timespec, poll};
    use rustix::io::Errno;
    use std::ffi::c_void;
    use std::io::{PipeReader, PipeWriter, Read};
    use std::os::fd::AsFd;
    use std::path::PathBuf;
    use std::ptr::NonNull;
    use std::sync::{Arc, Mutex, PoisonError};
    use std::time::{Duration, Instant};
    use url::Url;
    use wayland_backend::client::Backend;
    use wayland_client::backend::WaylandError;
    use wayland_client::globals::{GlobalListContents, registry_queue_init};
    use wayland_client::protocol::wl_data_device::{self, WlDataDevice};
    use wayland_client::protocol::wl_data_device_manager::{DndAction, WlDataDeviceManager};
    use wayland_client::protocol::wl_data_offer::{self, WlDataOffer};
    use wayland_client::protocol::wl_registry::{self, WlRegistry};
    use wayland_client::protocol::wl_seat::WlSeat;
    use wayland_client::{
        Connection, Dispatch, Proxy, QueueHandle, WEnum, delegate_noop, event_created_child,
    };
    use winit::raw_window_handle::{HasDisplayHandle, RawDisplayHandle};

    type Error = Box<dyn std::error::Error>;
    type Windows = Arc<Mutex<Vec<WindowId>>>;
    type Tell = Box<dyn Fn(WindowId, WindowEvent) + Send>;

    /// How file managers list files.
    const LIST: &str = "text/uri-list";

    /// How long the other program may take to list them, and how many bytes that may be. One
    /// that hangs would otherwise keep people from dropping anything else.
    const PATIENCE: Duration = Duration::from_secs(5);
    const LONGEST: usize = 16 << 20;

    /// Stops when dropped.
    pub struct Drops {
        windows: Windows,
        /// The thread ends when this closes.
        _running: Option<PipeWriter>,
    }

    impl Drops {
        /// Gives `tell` the events that winit sends on other systems.
        pub fn watch(
            display: OwnedDisplayHandle,
            tell: impl Fn(WindowId, WindowEvent) + Send + 'static,
        ) -> Self {
            let windows = Windows::default();
            let allowed = Arc::clone(&windows);
            // Without the pipe, only dropping files doesn't work.
            let running = std::io::pipe().ok().map(|(stop, running)| {
                std::thread::spawn(move || {
                    let handle = display.display_handle().map(|handle| handle.as_raw());
                    if let Ok(RawDisplayHandle::Wayland(handle)) = handle {
                        // SAFETY: `display` keeps the connection open while this runs.
                        let _ =
                            unsafe { watch(handle.display, stop.into(), allowed, Box::new(tell)) };
                    }
                });
                running
            });
            Self {
                windows,
                _running: running,
            }
        }

        /// Says in which windows files may be dropped now.
        pub fn allow(&self, windows: impl Iterator<Item = WindowId>) {
            let mut allowed = self.windows.lock().unwrap_or_else(PoisonError::into_inner);
            allowed.clear();
            allowed.extend(windows);
        }
    }

    /// Runs until the other end of `stop` closes.
    ///
    /// # Safety
    ///
    /// `display` must be a `wl_display` that stays open while this runs.
    unsafe fn watch(
        display: NonNull<c_void>,
        stop: Arc<PipeReader>,
        windows: Windows,
        tell: Tell,
    ) -> Result<(), Error> {
        // SAFETY: the caller promises it.
        let backend = unsafe { Backend::from_foreign_display(display.as_ptr().cast()) };
        let connection = Connection::from_backend(backend);
        let (globals, mut queue) = registry_queue_init::<Watcher>(&connection)?;
        let handle = queue.handle();
        // Older ones can't tell the other program that the files have arrived.
        let manager: WlDataDeviceManager = globals.bind(&handle, 3..=3, ())?;
        let seat: WlSeat = globals.bind(&handle, 1..=1, ())?;
        let mut watcher = Watcher {
            // It has to be the only one in this program. GNOME tells just one of several about a
            // drag, and others stop hearing about the clipboard.
            device: manager.get_data_device(&seat, &handle, ()),
            lists_files: false,
            may_copy: false,
            drag: None,
            stop: Arc::clone(&stop),
            windows,
            tell,
        };
        let result = loop {
            if let Err(reason) = queue.dispatch_pending(&mut watcher) {
                break Err(reason.into());
            }
            // The window sends the rest later if not all of it fits now.
            let _ = connection.flush();
            let Some(events) = queue.prepare_read() else {
                continue;
            };
            let has_events = match wait(&events.connection_fd(), &stop, None) {
                Ok(has_events) => has_events,
                Err(reason) => break Err(reason.into()),
            };
            if !has_events {
                break Ok(());
            }
            match events.read() {
                // The window was faster.
                Err(WaylandError::Io(reason))
                    if reason.kind() == std::io::ErrorKind::WouldBlock => {}
                Err(reason) => break Err(reason.into()),
                Ok(_) => {}
            }
        };
        watcher.end();
        let _ = connection.flush();
        result
    }

    /// Waits until there is something to read. Returns false if there isn't until then, or if
    /// this has to stop.
    fn wait(from: &impl AsFd, stop: &PipeReader, until: Option<Instant>) -> Result<bool, Errno> {
        loop {
            let left = until.map(|until| until.saturating_duration_since(Instant::now()));
            let left = left.and_then(|left| Timespec::try_from(left).ok());
            let mut both = [
                PollFd::new(from, PollFlags::IN),
                PollFd::new(stop, PollFlags::IN),
            ];
            match poll(&mut both, left.as_ref()) {
                Err(Errno::INTR) => {}
                Err(reason) => return Err(reason),
                Ok(_) => return Ok(!both[0].revents().is_empty() && both[1].revents().is_empty()),
            }
        }
    }

    struct Watcher {
        device: WlDataDevice,
        /// Whether the newest offer lists files, and whether they may be copied.
        lists_files: bool,
        may_copy: bool,
        /// What is over a window now.
        drag: Option<Drag>,
        stop: Arc<PipeReader>,
        windows: Windows,
        tell: Tell,
    }

    struct Drag {
        offer: WlDataOffer,
        /// None if this window doesn't take it.
        window: Option<WindowId>,
        /// The compositor agrees that dropping it copies it.
        copies: bool,
    }

    impl Watcher {
        fn enter(&mut self, serial: u32, window: WindowId, offer: WlDataOffer) {
            let windows = self.windows.lock().unwrap_or_else(PoisonError::into_inner);
            let is_taken = self.lists_files && self.may_copy && windows.contains(&window);
            drop(windows);
            let window = is_taken.then_some(window);
            let action = if let Some(window) = window {
                offer.accept(serial, Some(LIST.into()));
                // Nothing here needs their names yet, and asking for them takes a while.
                (self.tell)(window, WindowEvent::HoveredFile(PathBuf::new()));
                DndAction::Copy
            } else {
                offer.accept(serial, None);
                DndAction::None
            };
            offer.set_actions(action, action);
            self.drag = Some(Drag {
                offer,
                window,
                copies: false,
            });
        }

        fn leave(&mut self) {
            if let Some(drag) = self.drag.take() {
                drag.offer.destroy();
                self.stop_showing(drag.window);
            }
        }

        fn stop_showing(&self, window: Option<WindowId>) {
            if let Some(window) = window {
                (self.tell)(window, WindowEvent::HoveredFileCancelled);
            }
        }

        fn take(&mut self, connection: &Connection) {
            let Some(drag) = self.drag.take() else { return };
            // The list can take a while.
            self.stop_showing(drag.window);
            let window = drag.window.filter(|_| drag.copies);
            let list = window.and_then(|_| receive(&drag.offer, connection, &self.stop));
            if list.is_some() {
                // The compositor ends the connection if this comes after a refusal.
                drag.offer.finish();
            }
            drag.offer.destroy();
            let (Some(window), Some(list)) = (window, list) else {
                return;
            };
            let host = rustix::system::uname();
            for file in files(&list, &host.nodename().to_string_lossy()) {
                (self.tell)(window, WindowEvent::DroppedFile(file));
            }
        }

        fn end(&mut self) {
            self.leave();
            self.device.release();
        }
    }

    /// Asks the other program for its list. None if it doesn't give all of it.
    fn receive(offer: &WlDataOffer, connection: &Connection, stop: &PipeReader) -> Option<Vec<u8>> {
        let until = Instant::now() + PATIENCE;
        let (mut from, to) = std::io::pipe().ok()?;
        offer.receive(LIST.into(), to.as_fd());
        connection.flush().ok()?;
        // The list ends when nobody has this open any more.
        drop(to);
        let mut list = Vec::new();
        let mut part = vec![0; 64 << 10];
        while wait(&from, stop, Some(until)).ok()? {
            match from.read(&mut part).ok()? {
                0 => return Some(list),
                size => list.extend_from_slice(&part[..size]),
            }
            if list.len() > LONGEST {
                break;
            }
        }
        None
    }

    /// The files in a list of addresses that are on this computer, which is called `host`.
    fn files(list: &[u8], host: &str) -> Vec<PathBuf> {
        let list = String::from_utf8_lossy(list);
        // A comment isn't an address either.
        let addresses = list.lines().filter_map(|line| Url::parse(line).ok());
        let files = addresses.filter_map(|mut address| {
            if address.scheme() != "file" {
                return None;
            }
            if (address.host_str()).is_some_and(|there| there.eq_ignore_ascii_case(host)) {
                address.set_host(Some("localhost")).ok()?;
            }
            address.to_file_path().ok()
        });
        files.collect()
    }

    impl Dispatch<WlDataDevice, ()> for Watcher {
        fn event(
            watcher: &mut Self,
            _: &WlDataDevice,
            event: wl_data_device::Event,
            (): &(),
            connection: &Connection,
            _: &QueueHandle<Self>,
        ) {
            match event {
                // What it has comes next, and then what it is for.
                wl_data_device::Event::DataOffer { .. } => {
                    (watcher.lists_files, watcher.may_copy) = (false, false);
                }
                wl_data_device::Event::Enter {
                    serial,
                    surface,
                    id: Some(offer),
                    ..
                } => {
                    watcher.leave();
                    // This is also how winit makes them.
                    let window = WindowId::from(surface.id().as_ptr() as u64);
                    watcher.enter(serial, window, offer);
                }
                wl_data_device::Event::Leave => watcher.leave(),
                wl_data_device::Event::Drop => watcher.take(connection),
                // Others look after the clipboard.
                wl_data_device::Event::Selection { id: Some(offer) } => offer.destroy(),
                _ => {}
            }
        }

        event_created_child!(Self, WlDataDevice, [
            wl_data_device::EVT_DATA_OFFER_OPCODE => (WlDataOffer, ()),
        ]);
    }

    impl Dispatch<WlDataOffer, ()> for Watcher {
        fn event(
            watcher: &mut Self,
            offer: &WlDataOffer,
            event: wl_data_offer::Event,
            (): &(),
            _: &Connection,
            _: &QueueHandle<Self>,
        ) {
            match event {
                wl_data_offer::Event::Offer { mime_type } if mime_type == LIST => {
                    watcher.lists_files = true;
                }
                wl_data_offer::Event::SourceActions {
                    source_actions: WEnum::Value(actions),
                } => watcher.may_copy = actions.contains(DndAction::Copy),
                wl_data_offer::Event::Action { dnd_action } => {
                    let drag = watcher.drag.as_mut().filter(|drag| drag.offer == *offer);
                    if let Some(drag) = drag {
                        drag.copies = dnd_action == WEnum::Value(DndAction::Copy);
                    }
                }
                _ => {}
            }
        }
    }

    delegate_noop!(Watcher: ignore WlDataDeviceManager);
    delegate_noop!(Watcher: ignore WlSeat);

    impl Dispatch<WlRegistry, GlobalListContents> for Watcher {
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

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn finds_the_files_in_a_list() {
            let list = "# From a test\r\n\
                file:///home/me/a%20photo%20%231.jpg\r\n\
                file://localhost/home/me/Gr%C3%BC%C3%9Fe/\r\n\
                file://Desk-1/tmp/100%25\r\n\
                file://elsewhere/tmp/not-here\r\n\
                https://example.com/tmp/page\r\n\
                /tmp/no-address\r\n\
                \r\n\
                file:///tmp/last";
            let wanted = [
                "/home/me/a photo #1.jpg",
                "/home/me/Grüße/",
                "/tmp/100%",
                "/tmp/last",
            ];
            assert_eq!(files(list.as_bytes(), "desk-1"), wanted.map(PathBuf::from));
            assert!(files(b"", "desk-1").is_empty());
        }

        #[test]
        fn names_need_not_be_text() {
            use std::os::unix::ffi::OsStrExt;
            let found = files(b"file:///tmp/%FF%0A", "");
            assert_eq!(found[0].as_os_str().as_bytes(), b"/tmp/\xff\n");
        }

        #[test]
        fn waiting_ends() {
            let (stop, running) = std::io::pipe().unwrap();
            let (from, to) = std::io::pipe().unwrap();
            let soon = Some(Instant::now() + Duration::from_millis(20));
            assert_eq!(wait(&from, &stop, soon), Ok(false));
            drop(to);
            assert_eq!(wait(&from, &stop, None), Ok(true));
            drop(running);
            assert_eq!(wait(&from, &stop, None), Ok(false));
        }
    }
}
