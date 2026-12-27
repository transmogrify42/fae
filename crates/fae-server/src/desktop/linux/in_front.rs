//! Which window someone uses, as every window manager says it.

use super::kinds::Kinds;
use super::windows::best_icon;
use super::x_display::XDisplay;
use crate::desktop::recordings::Front;
use std::error::Error;
use x11rb::NONE;
use x11rb::protocol::xproto::{Atom, AtomEnum, ConnectionExt as _, Window};
use x11rb::rust_connection::RustConnection;

type Result<T> = std::result::Result<T, Box<dyn Error>>;

x11rb::atom_manager! {
    Atoms: Cookies {
        _NET_ACTIVE_WINDOW,
        _NET_WM_ICON,
        _NET_WM_NAME,
    }
}

/// The longest name, in units of four bytes, and the longest icons.
const LONGEST: u32 = 256;
const LONGEST_ICONS: u32 = 1 << 20;

/// Someone who knows it.
pub trait Look: Send {
    /// Empty if there is none, or if the desktop doesn't say.
    fn now(&mut self) -> Front;

    /// Of the app that `now` has told last, as a PNG file.
    fn icon(&self) -> Option<Vec<u8>>;

    /// Where the window of the app that `now` has told last is: its left and upper edge, and where
    /// its right and lower edge end. None if nobody knows it.
    fn area(&self) -> Option<[i32; 4]>;
}

pub type InFront = Box<dyn Look>;

/// Asks an X server.
pub struct Windows {
    display: XDisplay,
    /// None until someone asks.
    open: Option<(RustConnection, Atoms, Window)>,
    /// The window that was in front the last time.
    window: Window,
    kinds: Kinds,
}

impl Windows {
    pub fn in_front(display: XDisplay) -> InFront {
        Box::new(Self {
            display,
            open: None,
            window: NONE,
            kinds: Kinds::default(),
        })
    }

    fn look(&mut self) -> Result<Front> {
        if self.open.is_none() {
            let connection = self.display.connect()?;
            let atoms = Atoms::new(&connection)?.reply()?;
            let root = x11rb::connection::Connection::setup(&connection).roots[0].root;
            self.open = Some((connection, atoms, root));
        }
        let (connection, atoms, root) = self.open.as_ref().ok_or("it is open now")?;
        let read = |window, name: Atom| -> Result<_> {
            let value = connection.get_property(false, window, name, AtomEnum::ANY, 0, LONGEST)?;
            Ok(value.reply()?)
        };
        let active = read(*root, atoms._NET_ACTIVE_WINDOW)?;
        let mut window = active.value32().and_then(|mut ids| ids.next());
        if window.is_none() {
            // Without a window manager, it is the one that gets the keys.
            window = Some(connection.get_input_focus()?.reply()?.focus);
        }
        // Zero is no window, and one is the whole screen.
        let Some(window) = window.filter(|&id| id > 1 && id != *root && id != NONE) else {
            return Ok(Front::default());
        };
        self.window = window;
        let class = read(window, AtomEnum::WM_CLASS.into())?.value;
        // One of two names, with a zero after each. The second one is what people know.
        let mut names = class.split(|byte| *byte == 0);
        let first = String::from_utf8_lossy(names.next().unwrap_or_default());
        let name = names.next().filter(|name| !name.is_empty());
        let name = name.map_or_else(|| first.clone(), String::from_utf8_lossy);
        let mut title = read(window, atoms._NET_WM_NAME)?.value;
        if title.is_empty() {
            title = read(window, AtomEnum::WM_NAME.into())?.value;
        }
        let app = self.kinds.of(&[&name, &first]);
        Ok(Front {
            kind: app.kind.into(),
            app: if app.name.is_empty() {
                name.into_owned()
            } else {
                app.name
            },
            title: String::from_utf8_lossy(&title).into_owned(),
        })
    }
}

impl Look for Windows {
    fn now(&mut self) -> Front {
        let front = self.look();
        // The window can have closed just now. If it's the connection, the next one may work.
        front.unwrap_or_else(|_| {
            self.open = None;
            Front::default()
        })
    }

    fn icon(&self) -> Option<Vec<u8>> {
        let (connection, atoms, _) = self.open.as_ref()?;
        let (window, name) = (self.window, atoms._NET_WM_ICON);
        let icons = connection.get_property(false, window, name, AtomEnum::ANY, 0, LONGEST_ICONS);
        let icons: Vec<_> = icons.ok()?.reply().ok()?.value32()?.collect();
        best_icon(&icons)
    }

    fn area(&self) -> Option<[i32; 4]> {
        let (connection, _, root) = self.open.as_ref()?;
        let size = connection.get_geometry(self.window).ok()?;
        let corner = connection.translate_coordinates(self.window, *root, 0, 0);
        let (size, corner) = (size.reply().ok()?, corner.ok()?.reply().ok()?);
        let (left, top) = (corner.dst_x.into(), corner.dst_y.into());
        let (width, height) = (i32::from(size.width), i32::from(size.height));
        Some([left, top, left + width, top + height])
    }
}
