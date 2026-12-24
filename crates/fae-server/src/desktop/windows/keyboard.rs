//! Presses keys, and types text.

use super::screen::send;
use std::error::Error;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyboardLayout, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBD_EVENT_FLAGS, KEYBDINPUT,
    KEYEVENTF_EXTENDEDKEY, KEYEVENTF_KEYUP, KEYEVENTF_SCANCODE, KEYEVENTF_UNICODE, MAPVK_VK_TO_VSC,
    MAPVK_VSC_TO_VK_EX, MapVirtualKeyExW, MapVirtualKeyW, VIRTUAL_KEY, VK_PAUSE, VK_RETURN, VK_TAB,
    VkKeyScanExW,
};

use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};

type Result<T> = std::result::Result<T, Box<dyn Error>>;

/// Stands before the number of keys that keyboards got later.
const LATER: u16 = 0xe000;

/// Linux's number for Pause, which has no single number on Windows.
const PAUSE: u16 = 119;

/// The number that keyboards have for a key, by Linux's number.
fn scan_code(code: u16) -> Option<u16> {
    Some(match code {
        // Linux took over the numbers of the first keyboards.
        1..=83 | 86..=88 => code,
        89 => 0x73,
        92 => 0x79,
        93 => 0x70,
        94 => 0x7b,
        96 => LATER | 0x1c,
        97 => LATER | 0x1d,
        98 => LATER | 0x35,
        99 => LATER | 0x37,
        100 => LATER | 0x38,
        102..=104 => LATER | (code - 102 + 0x47),
        105 => LATER | 0x4b,
        106 => LATER | 0x4d,
        107..=111 => LATER | (code - 107 + 0x4f),
        113 => LATER | 0x20,
        114 => LATER | 0x2e,
        115 => LATER | 0x30,
        117 => 0x59,
        121 => 0x7e,
        122 => 0x72,
        123 => 0x71,
        124 => 0x7d,
        125..=127 => LATER | (code - 125 + 0x5b),
        128 => LATER | 0x68,
        140 => LATER | 0x21,
        155 => LATER | 0x6c,
        156 => LATER | 0x66,
        158 => LATER | 0x6a,
        159 => LATER | 0x69,
        163 => LATER | 0x19,
        164 => LATER | 0x22,
        165 => LATER | 0x10,
        166 => LATER | 0x24,
        172 => LATER | 0x32,
        173 => LATER | 0x67,
        183..=193 => code - 183 + 0x64,
        194 => 0x76,
        217 => LATER | 0x65,
        _ => return None,
    })
}

/// The key that types this in the program that has the keyboard, and what else it takes.
pub fn key_for(character: char) -> Option<(u16, u8)> {
    let mut units = [0; 2];
    let &mut [unit] = character.encode_utf16(&mut units) else {
        return None;
    };
    // SAFETY: these only ask. Each program has its own layout.
    let (key, number) = unsafe {
        let program = GetWindowThreadProcessId(GetForegroundWindow(), None);
        let layout = GetKeyboardLayout(program);
        let key = VkKeyScanExW(unit, layout);
        let name = u32::from(key as u16 & 0xff);
        (key, MapVirtualKeyExW(name, MAPVK_VK_TO_VSC, Some(layout)))
    };
    // Those that type have the same numbers as on Linux.
    let code = u16::try_from(number).ok();
    let code = code.filter(|code| key != -1 && (1..=88).contains(code))?;
    match key >> 8 {
        taken @ 0..=1 => Some((code, taken as u8)),
        // AltGr is Control and Alt.
        taken @ 6..=7 => Some((code, taken as u8 - 4)),
        _ => None,
    }
}

pub fn press(code: u16, down: bool) -> Result<()> {
    let up = if down {
        KEYBD_EVENT_FLAGS(0)
    } else {
        KEYEVENTF_KEYUP
    };
    if code == PAUSE {
        return send(&[key(VK_PAUSE, 0, up)]);
    }
    let Some(code) = scan_code(code) else {
        return Ok(());
    };
    let later = if code & LATER == LATER {
        KEYEVENTF_EXTENDEDKEY
    } else {
        KEYBD_EVENT_FLAGS(0)
    };
    // Windows goes by the number. Wine only knows the key's name.
    // SAFETY: this only asks.
    let known = unsafe { MapVirtualKeyW(code.into(), MAPVK_VSC_TO_VK_EX) };
    send(&[key(
        VIRTUAL_KEY(known as u16),
        code & 0xff,
        KEYEVENTF_SCANCODE | later | up,
    )])
}

/// Types this, whatever the keyboard has.
pub fn write(text: &str) -> Result<()> {
    let mut steps = Vec::new();
    for unit in text.replace("\r\n", "\n").encode_utf16() {
        let (known, unit, how) = match unit {
            0x0a | 0x0d => (VK_RETURN, 0, KEYBD_EVENT_FLAGS(0)),
            0x09 => (VK_TAB, 0, KEYBD_EVENT_FLAGS(0)),
            unit => (VIRTUAL_KEY(0), unit, KEYEVENTF_UNICODE),
        };
        steps.push(key(known, unit, how));
        steps.push(key(known, unit, how | KEYEVENTF_KEYUP));
    }
    send(&steps)
}

fn key(known: VIRTUAL_KEY, scan: u16, how: KEYBD_EVENT_FLAGS) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: known,
                wScan: scan,
                dwFlags: how,
                ..KEYBDINPUT::default()
            },
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_have_the_numbers_of_keyboards() {
        // Escape, Up, Page Up, End, Down, Page Down, Delete, the left Windows key and F13.
        let keys = [1, 103, 104, 107, 108, 109, 111, 125, 183];
        let numbers = [
            1, 0xe048, 0xe049, 0xe04f, 0xe050, 0xe051, 0xe053, 0xe05b, 0x64,
        ];
        assert_eq!(keys.map(|key| scan_code(key).unwrap()), numbers);
        assert_eq!(scan_code(116), None);
    }
}
