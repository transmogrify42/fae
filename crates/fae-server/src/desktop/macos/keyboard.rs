//! Presses keys, and types text.

use objc2_core_graphics::{CGEvent, CGEventField, CGEventFlags, CGEventTapLocation};
use std::collections::HashMap;
use std::error::Error;
use std::ffi::{c_char, c_long, c_void};

type Result<T> = std::result::Result<T, Box<dyn Error>>;

/// What macOS takes at once.
const LONGEST: usize = 20;

const CAPS_LOCK: u16 = 58;

/// The numbers that macOS has for keys, by Linux's.
const KEYS: [(u16, u16); 111] = [
    (1, 53),
    (2, 18),
    (3, 19),
    (4, 20),
    (5, 21),
    (6, 23),
    (7, 22),
    (8, 26),
    (9, 28),
    (10, 25),
    (11, 29),
    (12, 27),
    (13, 24),
    (14, 51),
    (15, 48),
    (16, 12),
    (17, 13),
    (18, 14),
    (19, 15),
    (20, 17),
    (21, 16),
    (22, 32),
    (23, 34),
    (24, 31),
    (25, 35),
    (26, 33),
    (27, 30),
    (28, 36),
    (29, 59),
    (30, 0),
    (31, 1),
    (32, 2),
    (33, 3),
    (34, 5),
    (35, 4),
    (36, 38),
    (37, 40),
    (38, 37),
    (39, 41),
    (40, 39),
    (41, 50),
    (42, 56),
    (43, 42),
    (44, 6),
    (45, 7),
    (46, 8),
    (47, 9),
    (48, 11),
    (49, 45),
    (50, 46),
    (51, 43),
    (52, 47),
    (53, 44),
    (54, 60),
    (55, 67),
    (56, 58),
    (57, 49),
    (59, 122),
    (60, 120),
    (61, 99),
    (62, 118),
    (63, 96),
    (64, 97),
    (65, 98),
    (66, 100),
    (67, 101),
    (68, 109),
    (69, 71),
    (71, 89),
    (72, 91),
    (73, 92),
    (74, 78),
    (75, 86),
    (76, 87),
    (77, 88),
    (78, 69),
    (79, 83),
    (80, 84),
    (81, 85),
    (82, 82),
    (83, 65),
    (86, 10),
    (87, 103),
    (88, 111),
    (89, 94),
    (96, 76),
    (97, 62),
    (98, 75),
    (100, 61),
    (102, 115),
    (103, 126),
    (104, 116),
    (105, 123),
    (106, 124),
    (107, 119),
    (108, 125),
    (109, 121),
    (110, 114),
    (111, 117),
    (117, 81),
    (122, 104),
    (123, 102),
    (124, 93),
    (125, 55),
    (126, 54),
    (127, 110),
    (183, 105),
    (184, 107),
    (185, 113),
    (186, 106),
    (187, 64),
];

fn key(code: u16) -> Option<u16> {
    let at = KEYS.binary_search_by_key(&code, |(linux, _)| *linux).ok()?;
    Some(KEYS[at].1)
}

/// What a key changes while it is down.
fn flag(code: u16) -> CGEventFlags {
    match code {
        42 | 54 => CGEventFlags::MaskShift,
        29 | 97 => CGEventFlags::MaskControl,
        56 | 100 => CGEventFlags::MaskAlternate,
        125 | 126 => CGEventFlags::MaskCommand,
        _ => CGEventFlags::empty(),
    }
}

#[derive(Default)]
pub struct Keyboard {
    /// The keys that are down, by Linux's numbers.
    down: Vec<u16>,
    /// The Mac's own Caps Lock belongs to whoever sits there.
    is_caps_locked: bool,
    layout: Layout,
}

impl Keyboard {
    /// What the keys that are down change. macOS wants to hear it with each event.
    pub fn flags(&self) -> CGEventFlags {
        let held = self.down.iter().map(|code| flag(*code));
        held.fold(CGEventFlags::empty(), |all, one| all | one)
    }

    pub fn press(&mut self, code: u16, down: bool) -> Result<()> {
        if code == CAPS_LOCK {
            self.is_caps_locked ^= down;
            return Ok(());
        }
        let Some(key) = key(code) else {
            return Ok(());
        };
        let repeats = down && self.down.contains(&code);
        self.down.retain(|other| *other != code);
        if down {
            self.down.push(code);
        }
        let event = event(key, down)?;
        // macOS itself marks the arrows and others that are far from the letters.
        let own = CGEventFlags::MaskSecondaryFn | CGEventFlags::MaskNumericPad;
        let mut flags = CGEvent::flags(Some(&event)) & own | self.flags();
        flags.set(CGEventFlags::MaskAlphaShift, self.is_caps_locked);
        CGEvent::set_flags(Some(&event), flags);
        let again = CGEventField::KeyboardEventAutorepeat;
        CGEvent::set_integer_value_field(Some(&event), again, repeats.into());
        CGEvent::post(CGEventTapLocation::HIDEventTap, Some(&event));
        Ok(())
    }

    /// The key that types this, and what else it takes. It has to be asked on the main thread.
    pub fn key_for(&mut self, character: char) -> Option<(u16, u8)> {
        self.layout.key_for(character)
    }
}

fn event(key: u16, down: bool) -> Result<objc2_core_foundation::CFRetained<CGEvent>> {
    let event = CGEvent::new_keyboard_event(None, key, down);
    event.ok_or_else(|| "macOS can't press keys".into())
}

/// Types this, whatever the keyboard has.
pub fn write(text: &str) -> Result<()> {
    let text = text.replace("\r\n", "\n");
    for (at, line) in text.split(['\n', '\r']).enumerate() {
        if at > 0 {
            tap(key(28).unwrap_or(36), &[])?;
        }
        for (at, part) in line.split('\t').enumerate() {
            if at > 0 {
                tap(key(15).unwrap_or(48), &[])?;
            }
            for part in parts(part) {
                tap(0, &part)?;
            }
        }
    }
    Ok(())
}

/// In pieces that macOS takes, without dividing a character.
fn parts(text: &str) -> Vec<Vec<u16>> {
    let mut parts: Vec<Vec<u16>> = Vec::new();
    for character in text.chars() {
        let mut units = [0; 2];
        let units = character.encode_utf16(&mut units);
        match parts.last_mut() {
            Some(last) if last.len() + units.len() <= LONGEST => last.extend_from_slice(units),
            _ => parts.push(units.to_vec()),
        }
    }
    parts
}

/// Presses a key and lets it go. It types this instead of its own character, if there is any.
fn tap(key: u16, text: &[u16]) -> Result<()> {
    for down in [true, false] {
        let event = event(key, down)?;
        if !text.is_empty() {
            // SAFETY: the text is as long as this says, and macOS copies it.
            unsafe {
                CGEvent::keyboard_set_unicode_string(Some(&event), text.len() as _, text.as_ptr());
            }
        }
        // Otherwise Shift, which may still be down, would change it.
        CGEvent::set_flags(Some(&event), CGEventFlags::empty());
        CGEvent::post(CGEventTapLocation::HIDEventTap, Some(&event));
    }
    Ok(())
}

/// What the keys type on this Mac.
#[derive(Default)]
struct Layout {
    /// Which layout this is about.
    name: Option<String>,
    keys: HashMap<char, (u16, u8)>,
}

impl Layout {
    fn key_for(&mut self, character: char) -> Option<(u16, u8)> {
        let source = Source::now()?;
        let name = source.name();
        if name != self.name || name.is_none() {
            self.keys = source.keys();
            self.name = name;
        }
        self.keys.get(&character).copied()
    }
}

/// The keyboard layout in use.
struct Source(*const c_void);

impl Drop for Source {
    fn drop(&mut self) {
        // SAFETY: `now` got it to keep, and nothing else has it.
        unsafe { CFRelease(self.0) };
    }
}

impl Source {
    fn now() -> Option<Self> {
        // SAFETY: this only asks.
        let source = unsafe { TISCopyCurrentKeyboardLayoutInputSource() };
        (!source.is_null()).then_some(Self(source))
    }

    fn name(&self) -> Option<String> {
        let mut name = [0_u8; 256];
        // SAFETY: the name belongs to the source, and is copied while that is there. There is
        // room for as much as this says.
        let is_copied = unsafe {
            let id = TISGetInputSourceProperty(self.0, kTISPropertyInputSourceID);
            let size = name.len() as c_long;
            !id.is_null() && CFStringGetCString(id, name.as_mut_ptr().cast(), size, UTF_8) != 0
        };
        let length = name.iter().position(|byte| *byte == 0)?;
        is_copied.then(|| String::from_utf8_lossy(&name[..length]).into_owned())
    }

    /// What every key types.
    fn keys(&self) -> HashMap<char, (u16, u8)> {
        let mut keys = HashMap::new();
        // SAFETY: the data belongs to the source, which is there until the end of this.
        let layout = unsafe {
            let data = TISGetInputSourceProperty(self.0, kTISPropertyUnicodeKeyLayoutData);
            if data.is_null() {
                return keys;
            }
            CFDataGetBytePtr(data)
        };
        // SAFETY: this only asks for a number.
        let kind = u32::from(unsafe { LMGetKbdType() });
        // Those that take less come first.
        for level in 0..4 {
            // How the old toolbox wrote Shift and Option.
            let held = u32::from(level & 1) << 1 | u32::from(level >> 1) << 3;
            for (code, key) in KEYS {
                let mut dead = 0;
                let (mut length, mut text) = (0, [0_u16; 4]);
                // SAFETY: the layout is complete, and there is room for four units.
                let failed = unsafe {
                    UCKeyTranslate(
                        layout,
                        key,
                        KEY_DOWN,
                        held,
                        kind,
                        WITHOUT_DEAD_KEYS,
                        &mut dead,
                        text.len(),
                        &mut length,
                        text.as_mut_ptr(),
                    )
                };
                let text = text.get(..length).filter(|_| failed == 0);
                let text = text.and_then(|text| String::from_utf16(text).ok());
                let mut characters = text.iter().flat_map(|text| text.chars());
                if let (Some(character), None) = (characters.next(), characters.next())
                    && !character.is_control()
                {
                    keys.entry(character).or_insert((code, level));
                }
            }
        }
        keys
    }
}

const UTF_8: u32 = 0x0800_0100;
const KEY_DOWN: u16 = 0;
const WITHOUT_DEAD_KEYS: u32 = 1;

// These parts of Carbon have no crate, and nothing newer does the same.
#[link(name = "Carbon", kind = "framework")]
unsafe extern "C" {
    static kTISPropertyInputSourceID: *const c_void;
    static kTISPropertyUnicodeKeyLayoutData: *const c_void;
    fn TISCopyCurrentKeyboardLayoutInputSource() -> *const c_void;
    fn TISGetInputSourceProperty(source: *const c_void, what: *const c_void) -> *const c_void;
    fn LMGetKbdType() -> u8;
    fn UCKeyTranslate(
        layout: *const u8,
        key: u16,
        action: u16,
        held: u32,
        keyboard: u32,
        options: u32,
        dead: *mut u32,
        room: usize,
        length: *mut usize,
        text: *mut u16,
    ) -> i32;
}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFRelease(value: *const c_void);
    fn CFDataGetBytePtr(data: *const c_void) -> *const u8;
    fn CFStringGetCString(text: *const c_void, to: *mut c_char, size: c_long, encoding: u32) -> u8;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_have_the_numbers_of_macs() {
        assert!(KEYS.is_sorted_by(|a, b| a.0 < b.0));
        // Escape, A, the left Command key and Up.
        assert_eq!([1, 30, 125, 103].map(key), [53, 0, 55, 126].map(Some));
        assert_eq!(key(99), None);
    }

    #[test]
    fn long_text_goes_in_pieces() {
        let pieces = parts(
            &"a".repeat(19)
                .chars()
                .chain(['😀', 'b'])
                .collect::<String>(),
        );
        assert_eq!(pieces.iter().map(Vec::len).collect::<Vec<_>>(), [19, 3]);
        assert!(parts("").is_empty());
    }
}
