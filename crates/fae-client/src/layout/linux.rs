//! Linux already describes layouts with XKB. X11 tells their names, and Wayland gives the
//! whole description. A thread listens for changes.

use super::{Known, wayland, x11};
use std::sync::{Arc, Mutex, PoisonError};
use winit::event_loop::OwnedDisplayHandle;
use winit::raw_window_handle::{HasDisplayHandle, RawDisplayHandle};

pub type Error = Box<dyn std::error::Error>;

#[derive(Clone, Default)]
pub struct Layout(Arc<Mutex<Option<Known>>>);

impl Layout {
    pub fn watch(display: OwnedDisplayHandle) -> Self {
        let layout = Self::default();
        let watched = layout.clone();
        // Without it, the desktop only keeps the layout it has.
        std::thread::spawn(move || {
            let wayland = match display.display_handle().map(|handle| handle.as_raw()) {
                Ok(RawDisplayHandle::Wayland(handle)) => Some(handle.display),
                _ => None,
            };
            let _ = match wayland {
                // SAFETY: `display` keeps the connection open while this runs.
                Some(connection) => unsafe { wayland::watch(connection, &watched) },
                None => x11::watch(&watched),
            };
        });
        layout
    }

    /// None if it isn't known, or not yet.
    pub fn now(&self) -> Option<Known> {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    pub fn set(&self, layout: Option<Known>) {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = layout;
    }
}

/// Picks what the desktop needs from the name of XKB's symbols, such as
/// `pc+us+de:2+inet(evdev)+group(alt_shift_toggle)`. Someone with several layouts switches
/// between them on this computer, so the desktop only gets the one in use. The first group
/// is zero.
pub fn pick(symbols: &str, group: usize) -> Option<String> {
    // Some programs replace every sign in the name with an underscore.
    let signs: &[char] = if symbols.contains('+') {
        &['+', '|', ':']
    } else {
        &['_']
    };
    // The only names of files that have one themselves.
    let symbols = symbols
        .replace("_vndr/", "/")
        .replace("srvr_ctrl", "srvrctrl");
    let mut inside = false;
    let parts = symbols.split(|c| {
        inside = (inside || c == '(') && c != ')';
        !inside && signs.contains(&c)
    });

    let mut layouts = Vec::new();
    let mut options = Vec::new();
    let mut last_is_option = false;
    for part in parts.filter(|part| !part.is_empty() && *part != "pc") {
        if let Ok(number) = part.parse::<usize>() {
            // It belongs to the part before it. Those without one count for every group,
            // except the first, which is a layout.
            if last_is_option && let Some(part) = options.pop() {
                layouts.push((number.saturating_sub(1), part));
            }
            last_is_option = false;
        } else if layouts.is_empty() {
            layouts.push((0, part));
            last_is_option = false;
        } else {
            options.push(part);
            last_is_option = true;
        }
    }
    let mut picked: Vec<_> = layouts
        .into_iter()
        .filter(|(its_group, _)| *its_group == group)
        .map(|(_, part)| part)
        .collect();
    if picked.is_empty() {
        return None;
    }
    // Hardware, switching between layouts, and keys that would end the desktop.
    let is_wanted = |part: &&str| {
        let unwanted = ["inet", "group", "terminate", "srvrctrl"];
        let file = part.split('(').next().unwrap_or_default();
        !unwanted.contains(&file) && !part.contains('/')
    };
    picked.extend(options.into_iter().filter(is_wanted));
    Some(picked.join("+"))
}

#[cfg(test)]
mod tests {
    use super::pick;

    #[test]
    fn finds_the_layout_in_use() {
        let two = "pc+us+de(nodeadkeys):2+inet(evdev)+group(alt_shift_toggle)+ctrl(nocaps)";
        for (symbols, group, layout) in [
            ("pc+us+inet(evdev)+terminate(ctrl_alt_bksp)", 0, "us"),
            ("pc+us(altgr-intl)+inet(evdev)", 0, "us(altgr-intl)"),
            (two, 0, "us+ctrl(nocaps)"),
            (two, 1, "de(nodeadkeys)+ctrl(nocaps)"),
            ("pc_de_inet(evdev)", 0, "de"),
            (
                "pc_us_de(mac_nodeadkeys)_2_inet(evdev)",
                1,
                "de(mac_nodeadkeys)",
            ),
            (
                "pc_gb_sun_vndr/usb(x)_inet(evdev)_srvr_ctrl(no_srvr_keys)",
                0,
                "gb",
            ),
        ] {
            assert_eq!(pick(symbols, group).as_deref(), Some(layout), "{symbols}");
        }
        assert_eq!(pick("pc+us+inet(evdev)", 1), None);
        assert_eq!(pick("", 0), None);
    }
}
