use super::Known;
use super::linux::{Error, Layout};
use std::ffi::c_void;
use std::fs::File;
use std::os::fd::OwnedFd;
use std::os::unix::fs::FileExt;
use std::ptr::NonNull;
use std::sync::Arc;
use wayland_backend::client::Backend;
use wayland_client::globals::{GlobalListContents, registry_queue_init};
use wayland_client::protocol::wl_keyboard::{self, WlKeyboard};
use wayland_client::protocol::wl_registry::{self, WlRegistry};
use wayland_client::protocol::wl_seat::{self, WlSeat};
use wayland_client::{Connection, Dispatch, QueueHandle, WEnum};

/// Runs until the connection ends. It has to be the window's own one, because the
/// compositor tells only the program in use which of several layouts is on.
///
/// # Safety
///
/// `display` must be a `wl_display` that stays open while this runs.
pub unsafe fn watch(display: NonNull<c_void>, layout: &Layout) -> Result<(), Error> {
    // SAFETY: the caller promises it.
    let backend = unsafe { Backend::from_foreign_display(display.as_ptr().cast()) };
    let connection = Connection::from_backend(backend);
    let (globals, mut queue) = registry_queue_init::<Watcher>(&connection)?;
    let _seat: WlSeat = globals.bind(&queue.handle(), 1..=1, ())?;
    let mut watcher = Watcher {
        layout: layout.clone(),
        keyboard: None,
        keymap: None,
        group: 0,
    };
    loop {
        queue.blocking_dispatch(&mut watcher)?;
    }
}

struct Watcher {
    layout: Layout,
    keyboard: Option<WlKeyboard>,
    keymap: Option<Arc<str>>,
    group: u8,
}

impl Dispatch<WlSeat, ()> for Watcher {
    fn event(
        watcher: &mut Self,
        seat: &WlSeat,
        event: wl_seat::Event,
        (): &(),
        _: &Connection,
        queue: &QueueHandle<Self>,
    ) {
        if let wl_seat::Event::Capabilities {
            capabilities: WEnum::Value(capabilities),
        } = event
        {
            let has_keyboard = capabilities.contains(wl_seat::Capability::Keyboard);
            if !has_keyboard {
                watcher.keyboard = None;
            } else if watcher.keyboard.is_none() {
                watcher.keyboard = Some(seat.get_keyboard(queue, ()));
            }
        }
    }
}

impl Dispatch<WlKeyboard, ()> for Watcher {
    fn event(
        watcher: &mut Self,
        _: &WlKeyboard,
        event: wl_keyboard::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            wl_keyboard::Event::Keymap { fd, size, .. } => {
                watcher.keymap = read(fd, size);
            }
            wl_keyboard::Event::Modifiers { group, .. } => watcher.group = group as u8,
            _ => return,
        }
        let keymap = watcher.keymap.clone();
        let known = keymap.map(|keymap| Known::Keymap(keymap, watcher.group));
        watcher.layout.set(known);
    }
}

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

fn read(keymap: OwnedFd, size: u32) -> Option<Arc<str>> {
    let mut text = vec![0; size as usize];
    // Not from where the file stands, because the window reads it too.
    File::from(keymap).read_exact_at(&mut text, 0).ok()?;
    // It ends with a zero.
    let text = String::from_utf8(text).ok()?;
    Some(text.trim_end_matches('\0').into())
}
