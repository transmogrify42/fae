use super::Known;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::GetKeyboardLayoutNameW;
use winit::event_loop::OwnedDisplayHandle;

pub struct Layout;

impl Layout {
    pub fn watch(_: OwnedDisplayHandle) -> Self {
        Self
    }

    /// None if XKB has nothing like it. Must be called on the window's thread, because
    /// Windows has a layout for each.
    pub fn now(&self) -> Option<Known> {
        // Eight hexadecimal digits and a zero.
        let mut name = [0u16; 9];
        // SAFETY: Windows writes at most nine characters.
        if unsafe { GetKeyboardLayoutNameW(name.as_mut_ptr()) } == 0 {
            return None;
        }
        let number = u32::from_str_radix(&String::from_utf16_lossy(&name[..8]), 16).ok()?;
        let layout = LAYOUTS.iter().find(|(windows, _)| *windows == number)?;
        Some(Known::Name(layout.1.to_owned()))
    }
}

/// From Microsoft's list of keyboard identifiers.
const LAYOUTS: [(u32, &str); 47] = [
    (0x0000_0405, "cz"),
    (0x0001_0405, "cz(qwerty)"),
    (0x0000_0406, "dk"),
    (0x0000_0407, "de"),
    (0x0001_0407, "de"),
    (0x0000_0807, "ch"),
    (0x0000_0408, "gr"),
    (0x0000_0409, "us"),
    (0x0001_0409, "us(dvorak)"),
    (0x0002_0409, "us(intl)"),
    (0x0006_0409, "us(colemak)"),
    (0x0000_0809, "gb"),
    (0x0000_1009, "ca"),
    (0x0001_1009, "ca(multix)"),
    (0x0000_1809, "ie"),
    (0x0000_040a, "es"),
    (0x0000_080a, "latam"),
    (0x0000_040b, "fi"),
    (0x0000_040c, "fr"),
    (0x0000_080c, "be"),
    (0x0000_0c0c, "ca(fr-legacy)"),
    (0x0000_100c, "ch(fr)"),
    (0x0000_040d, "il"),
    (0x0000_040e, "hu"),
    (0x0000_040f, "is"),
    (0x0000_0410, "it"),
    (0x0000_0411, "jp"),
    (0x0000_0412, "kr"),
    (0x0000_0413, "nl"),
    (0x0000_0813, "be"),
    (0x0000_0414, "no"),
    (0x0000_0415, "pl"),
    (0x0001_0415, "pl(qwertz)"),
    (0x0000_0416, "br"),
    (0x0000_0816, "pt"),
    (0x0000_0418, "ro"),
    (0x0000_0419, "ru"),
    (0x0000_041a, "hr"),
    (0x0000_041b, "sk"),
    (0x0000_041d, "se"),
    (0x0000_041f, "tr"),
    (0x0000_0422, "ua"),
    (0x0000_0424, "si"),
    (0x0000_0425, "ee"),
    (0x0000_0426, "lv"),
    (0x0000_0427, "lt"),
    (0x0000_0804, "us"),
];
