//! What an app says about one of its windows.

use super::Result;
use x11rb::NONE;
use x11rb::properties::{WmHints, WmSizeHints};
use x11rb::protocol::xproto::{Atom, AtomEnum, ConnectionExt as _, Window};
use x11rb::rust_connection::RustConnection;

x11rb::atom_manager! {
    pub Atoms: AtomsCookie {
        FAE_CLOSE,
        UTF8_STRING,
        WM_DELETE_WINDOW,
        WM_PROTOCOLS,
        WM_STATE,
        WM_TAKE_FOCUS,
        _GTK_FRAME_EXTENTS,
        _MOTIF_WM_HINTS,
        _NET_ACTIVE_WINDOW,
        _NET_CLIENT_LIST,
        _NET_CLIENT_LIST_STACKING,
        _NET_CLOSE_WINDOW,
        _NET_CURRENT_DESKTOP,
        _NET_DESKTOP_GEOMETRY,
        _NET_DESKTOP_VIEWPORT,
        _NET_FRAME_EXTENTS,
        _NET_NUMBER_OF_DESKTOPS,
        _NET_SUPPORTED,
        _NET_SUPPORTING_WM_CHECK,
        _NET_WM_ICON,
        _NET_WM_MOVERESIZE,
        _NET_WM_NAME,
        _NET_WM_STATE,
        _NET_WM_STATE_FULLSCREEN,
        _NET_WM_STATE_MAXIMIZED_HORZ,
        _NET_WM_STATE_MAXIMIZED_VERT,
        _NET_WM_STATE_MODAL,
        _NET_WM_WINDOW_TYPE,
        _NET_WM_WINDOW_TYPE_DESKTOP,
        _NET_WM_WINDOW_TYPE_DIALOG,
        _NET_WM_WINDOW_TYPE_DOCK,
        _NET_WM_WINDOW_TYPE_NORMAL,
        _NET_WM_WINDOW_TYPE_NOTIFICATION,
        _NET_WM_WINDOW_TYPE_SPLASH,
        _NET_WM_WINDOW_TYPE_TOOLBAR,
        _NET_WM_WINDOW_TYPE_UTILITY,
        _NET_WORKAREA,
    }
}

impl Atoms {
    /// What apps can count on.
    pub fn supported(&self) -> [Atom; 27] {
        [
            self._NET_ACTIVE_WINDOW,
            self._NET_CLIENT_LIST,
            self._NET_CLIENT_LIST_STACKING,
            self._NET_CLOSE_WINDOW,
            self._NET_CURRENT_DESKTOP,
            self._NET_DESKTOP_GEOMETRY,
            self._NET_DESKTOP_VIEWPORT,
            self._NET_FRAME_EXTENTS,
            self._NET_NUMBER_OF_DESKTOPS,
            self._NET_SUPPORTED,
            self._NET_SUPPORTING_WM_CHECK,
            self._NET_WM_ICON,
            self._NET_WM_MOVERESIZE,
            self._NET_WM_NAME,
            self._NET_WM_STATE,
            self._NET_WM_STATE_FULLSCREEN,
            self._NET_WM_STATE_MAXIMIZED_HORZ,
            self._NET_WM_STATE_MAXIMIZED_VERT,
            self._NET_WM_STATE_MODAL,
            self._NET_WM_WINDOW_TYPE,
            self._NET_WM_WINDOW_TYPE_DIALOG,
            self._NET_WM_WINDOW_TYPE_NORMAL,
            self._NET_WM_WINDOW_TYPE_SPLASH,
            self._NET_WM_WINDOW_TYPE_TOOLBAR,
            self._NET_WM_WINDOW_TYPE_UTILITY,
            self._NET_WORKAREA,
            // Apps with a title bar of their own draw it without a shadow then.
            self._GTK_FRAME_EXTENTS,
        ]
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Role {
    Normal,
    Dialog,
    /// Something that shows for a moment, such as a picture while the app starts.
    Other,
}

/// How large a window can be.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Limits {
    least: (u16, u16),
    most: (u16, u16),
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            least: (1, 1),
            most: (u16::MAX, u16::MAX),
        }
    }
}

impl Limits {
    fn new(hints: &WmSizeHints) -> Self {
        let all = Self::default();
        let size = |size: Option<(i32, i32)>, other: (u16, u16)| {
            let side = |side: i32, other| match u16::try_from(side) {
                Ok(side) if side > 0 => side,
                _ => other,
            };
            size.map_or(other, |size| (side(size.0, other.0), side(size.1, other.1)))
        };
        let least = size(hints.min_size.or(hints.base_size), all.least);
        let most = size(hints.max_size, all.most);
        Self {
            least,
            most: (most.0.max(least.0), most.1.max(least.1)),
        }
    }

    pub fn are_fixed(&self) -> bool {
        self.least == self.most
    }

    pub fn nearest(&self, width: u16, height: u16) -> (u16, u16) {
        (
            width.clamp(self.least.0, self.most.0),
            height.clamp(self.least.1, self.most.1),
        )
    }
}

pub struct About {
    pub title: String,
    /// A PNG file, or empty.
    pub icon: Vec<u8>,
    pub role: Role,
    /// The window that a dialog belongs to, or none.
    pub parent: Window,
    /// It has to be answered before the app goes on.
    pub is_modal: bool,
    pub is_full_screen: bool,
    pub wants_frame: bool,
    pub limits: Limits,
    /// Whether to give it the keys, and whether to tell it to take them.
    pub takes_keys: bool,
    pub asks_for_keys: bool,
    /// Whether it can be asked to close.
    pub can_close: bool,
}

/// The longest property that this reads, in units of four bytes. Icons come in several sizes.
const LONGEST: u32 = 1 << 20;

/// How large an icon should be.
const ICON: u32 = 64;

impl About {
    pub fn read(connection: &RustConnection, atoms: &Atoms, window: Window) -> Result<Self> {
        let read = |name: Atom| -> Result<_> {
            Ok(connection.get_property(false, window, name, AtomEnum::ANY, 0, LONGEST)?)
        };
        // All questions go out before the first answer.
        let name = read(atoms._NET_WM_NAME)?;
        let old_name = read(AtomEnum::WM_NAME.into())?;
        let icon = read(atoms._NET_WM_ICON)?;
        let types = read(atoms._NET_WM_WINDOW_TYPE)?;
        let states = read(atoms._NET_WM_STATE)?;
        let parent = read(AtomEnum::WM_TRANSIENT_FOR.into())?;
        let motif = read(atoms._MOTIF_WM_HINTS)?;
        let own_frame = read(atoms._GTK_FRAME_EXTENTS)?;
        let protocols = read(atoms.WM_PROTOCOLS)?;
        let sizes = WmSizeHints::get_normal_hints(connection, window)?;
        let hints = WmHints::get(connection, window)?;

        let numbers = |reply: x11rb::cookie::Cookie<'_, _, _>| -> Result<Vec<u32>> {
            let reply: x11rb::protocol::xproto::GetPropertyReply = reply.reply()?;
            Ok(reply.value32().map(Iterator::collect).unwrap_or_default())
        };
        let (name, old_name) = (name.reply()?.value, old_name.reply()?.value);
        let title = if name.is_empty() {
            read_old_text(&old_name)
        } else {
            String::from_utf8_lossy(&name).into_owned()
        };
        let (types, states) = (numbers(types)?, numbers(states)?);
        let parent = numbers(parent)?.first().copied().unwrap_or(NONE);
        let motif = numbers(motif)?;
        let protocols = numbers(protocols)?;
        let sizes = sizes.reply().ok().flatten();
        let hints = hints.reply().ok().flatten();
        Ok(Self {
            title: title.chars().filter(|c| !c.is_control()).collect(),
            icon: best_icon(&numbers(icon)?).unwrap_or_default(),
            role: role(atoms, &types, parent),
            parent,
            is_modal: states.contains(&atoms._NET_WM_STATE_MODAL),
            is_full_screen: states.contains(&atoms._NET_WM_STATE_FULLSCREEN),
            // The third number counts if the second bit of the first is set.
            wants_frame: own_frame.reply()?.value.is_empty()
                && !matches!(motif[..], [flags, _, 0, ..] if flags & 2 != 0),
            limits: sizes.as_ref().map(Limits::new).unwrap_or_default(),
            takes_keys: hints.and_then(|hints| hints.input).unwrap_or(true),
            asks_for_keys: protocols.contains(&atoms.WM_TAKE_FOCUS),
            can_close: protocols.contains(&atoms.WM_DELETE_WINDOW),
        })
    }
}

fn role(atoms: &Atoms, types: &[Atom], parent: Window) -> Role {
    // The first one that is known counts.
    let known = types.iter().find_map(|kind| {
        if *kind == atoms._NET_WM_WINDOW_TYPE_NORMAL {
            Some(Role::Normal)
        } else if [
            atoms._NET_WM_WINDOW_TYPE_DIALOG,
            atoms._NET_WM_WINDOW_TYPE_UTILITY,
            atoms._NET_WM_WINDOW_TYPE_TOOLBAR,
        ]
        .contains(kind)
        {
            Some(Role::Dialog)
        } else if [
            atoms._NET_WM_WINDOW_TYPE_SPLASH,
            atoms._NET_WM_WINDOW_TYPE_DOCK,
            atoms._NET_WM_WINDOW_TYPE_DESKTOP,
            atoms._NET_WM_WINDOW_TYPE_NOTIFICATION,
        ]
        .contains(kind)
        {
            Some(Role::Other)
        } else {
            None
        }
    });
    known.unwrap_or(if parent == NONE {
        Role::Normal
    } else {
        Role::Dialog
    })
}

/// Text from before Unicode, unless the app has put that there anyway.
fn read_old_text(text: &[u8]) -> String {
    match str::from_utf8(text) {
        Ok(text) => text.to_owned(),
        Err(_) => text.iter().copied().map(char::from).collect(),
    }
}

/// Chooses one of the icons in the property, and turns it into a PNG file. Each starts with its
/// width and height.
pub fn best_icon(mut all: &[u32]) -> Option<Vec<u8>> {
    let mut best: Option<(u32, u32, &[u32])> = None;
    while let [width, height, rest @ ..] = all {
        let count = width.checked_mul(*height)? as usize;
        let pixels = rest.get(..count).filter(|_| count > 0)?;
        // The smallest that is large enough, or else the largest.
        let is_better = best.is_none_or(|(old, ..)| {
            if old < ICON {
                *width > old
            } else {
                (ICON..old).contains(width)
            }
        });
        if is_better {
            best = Some((*width, *height, pixels));
        }
        all = &rest[count..];
    }
    let (width, height, pixels) = best?;
    let pixels = pixels.iter().flat_map(|pixel| {
        let [blue, green, red, alpha] = pixel.to_le_bytes();
        [red, green, blue, alpha]
    });
    as_png(width, height, &pixels.collect::<Vec<u8>>())
}

pub fn as_png(width: u32, height: u32, pixels: &[u8]) -> Option<Vec<u8>> {
    let mut file = Vec::new();
    let mut encoder = png::Encoder::new(&mut file, width, height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().ok()?;
    writer.write_image_data(pixels).ok()?;
    writer.finish().ok()?;
    Some(file)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn width_of_best(widths: &[u32]) -> Option<u32> {
        let icon = |width: &u32| [vec![*width, 1], vec![0xff00_0000; *width as usize]].concat();
        let all: Vec<u32> = widths.iter().flat_map(icon).collect();
        let file = best_icon(&all)?;
        let decoder = png::Decoder::new(std::io::Cursor::new(file));
        Some(decoder.read_info().unwrap().info().width)
    }

    #[test]
    fn the_best_icon_is_a_bit_larger_than_needed() {
        assert_eq!(width_of_best(&[16, 256, 96, 48]), Some(96));
        assert_eq!(width_of_best(&[16, 48, 32]), Some(48));
        assert_eq!(width_of_best(&[]), None);
        // This one says that it is larger than what follows.
        assert_eq!(best_icon(&[64, 64, 1, 2, 3]), None);
    }

    #[test]
    fn sizes_stay_within_limits() {
        let hints = WmSizeHints {
            min_size: Some((300, 200)),
            max_size: Some((800, 0)),
            ..WmSizeHints::new()
        };
        let limits = Limits::new(&hints);
        assert_eq!(limits.nearest(100, 100), (300, 200));
        assert_eq!(limits.nearest(1000, 1000), (800, 1000));
        assert!(!limits.are_fixed());
    }
}
