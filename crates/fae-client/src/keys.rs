//! Numbers the keys and mouse buttons as Linux does, which is what the protocol uses.

use winit::event::MouseButton;
use winit::keyboard::KeyCode;

pub const ESCAPE: u16 = 1;
pub const ENTER: u16 = 28;
pub const LEFT_CONTROL: u16 = 29;
pub const F: u16 = 33;
pub const LEFT_SHIFT: u16 = 42;
pub const Z: u16 = 44;
pub const V: u16 = 47;
pub const COMMA: u16 = 51;
pub const PERIOD: u16 = 52;
pub const RIGHT_SHIFT: u16 = 54;
pub const LEFT_ALT: u16 = 56;
pub const KEYPAD_ENTER: u16 = 96;
pub const RIGHT_CONTROL: u16 = 97;
pub const LEFT_SUPER: u16 = 125;
pub const RIGHT_SUPER: u16 = 126;

/// None for keys that Linux desktops have no number for.
pub fn key(code: KeyCode) -> Option<u16> {
    Some(match code {
        KeyCode::Escape => 1,
        KeyCode::Digit1 => 2,
        KeyCode::Digit2 => 3,
        KeyCode::Digit3 => 4,
        KeyCode::Digit4 => 5,
        KeyCode::Digit5 => 6,
        KeyCode::Digit6 => 7,
        KeyCode::Digit7 => 8,
        KeyCode::Digit8 => 9,
        KeyCode::Digit9 => 10,
        KeyCode::Digit0 => 11,
        KeyCode::Minus => 12,
        KeyCode::Equal => 13,
        KeyCode::Backspace => 14,
        KeyCode::Tab => 15,
        KeyCode::KeyQ => 16,
        KeyCode::KeyW => 17,
        KeyCode::KeyE => 18,
        KeyCode::KeyR => 19,
        KeyCode::KeyT => 20,
        KeyCode::KeyY => 21,
        KeyCode::KeyU => 22,
        KeyCode::KeyI => 23,
        KeyCode::KeyO => 24,
        KeyCode::KeyP => 25,
        KeyCode::BracketLeft => 26,
        KeyCode::BracketRight => 27,
        KeyCode::Enter => ENTER,
        KeyCode::ControlLeft => LEFT_CONTROL,
        KeyCode::KeyA => 30,
        KeyCode::KeyS => 31,
        KeyCode::KeyD => 32,
        KeyCode::KeyF => F,
        KeyCode::KeyG => 34,
        KeyCode::KeyH => 35,
        KeyCode::KeyJ => 36,
        KeyCode::KeyK => 37,
        KeyCode::KeyL => 38,
        KeyCode::Semicolon => 39,
        KeyCode::Quote => 40,
        KeyCode::Backquote => 41,
        KeyCode::ShiftLeft => LEFT_SHIFT,
        KeyCode::Backslash => 43,
        KeyCode::KeyZ => 44,
        KeyCode::KeyX => 45,
        KeyCode::KeyC => 46,
        KeyCode::KeyV => 47,
        KeyCode::KeyB => 48,
        KeyCode::KeyN => 49,
        KeyCode::KeyM => 50,
        KeyCode::Comma => COMMA,
        KeyCode::Period => PERIOD,
        KeyCode::Slash => 53,
        KeyCode::ShiftRight => RIGHT_SHIFT,
        KeyCode::NumpadMultiply => 55,
        KeyCode::AltLeft => LEFT_ALT,
        KeyCode::Space => 57,
        KeyCode::CapsLock => 58,
        KeyCode::F1 => 59,
        KeyCode::F2 => 60,
        KeyCode::F3 => 61,
        KeyCode::F4 => 62,
        KeyCode::F5 => 63,
        KeyCode::F6 => 64,
        KeyCode::F7 => 65,
        KeyCode::F8 => 66,
        KeyCode::F9 => 67,
        KeyCode::F10 => 68,
        KeyCode::NumLock => 69,
        KeyCode::ScrollLock => 70,
        KeyCode::Numpad7 => 71,
        KeyCode::Numpad8 => 72,
        KeyCode::Numpad9 => 73,
        KeyCode::NumpadSubtract => 74,
        KeyCode::Numpad4 => 75,
        KeyCode::Numpad5 => 76,
        KeyCode::Numpad6 => 77,
        KeyCode::NumpadAdd => 78,
        KeyCode::Numpad1 => 79,
        KeyCode::Numpad2 => 80,
        KeyCode::Numpad3 => 81,
        KeyCode::Numpad0 => 82,
        KeyCode::NumpadDecimal => 83,
        KeyCode::Lang5 => 85,
        KeyCode::IntlBackslash => 86,
        KeyCode::F11 => 87,
        KeyCode::F12 => 88,
        KeyCode::IntlRo => 89,
        KeyCode::Lang3 => 90,
        KeyCode::Lang4 => 91,
        KeyCode::Convert => 92,
        KeyCode::KanaMode => 93,
        KeyCode::NonConvert => 94,
        KeyCode::NumpadEnter => KEYPAD_ENTER,
        KeyCode::ControlRight => RIGHT_CONTROL,
        KeyCode::NumpadDivide => 98,
        KeyCode::PrintScreen => 99,
        KeyCode::AltRight => 100,
        KeyCode::Home => 102,
        KeyCode::ArrowUp => 103,
        KeyCode::PageUp => 104,
        KeyCode::ArrowLeft => 105,
        KeyCode::ArrowRight => 106,
        KeyCode::End => 107,
        KeyCode::ArrowDown => 108,
        KeyCode::PageDown => 109,
        KeyCode::Insert => 110,
        KeyCode::Delete => 111,
        KeyCode::AudioVolumeMute => 113,
        KeyCode::AudioVolumeDown => 114,
        KeyCode::AudioVolumeUp => 115,
        KeyCode::Power => 116,
        KeyCode::NumpadEqual => 117,
        KeyCode::Pause => 119,
        KeyCode::NumpadComma => 121,
        KeyCode::Lang1 => 122,
        KeyCode::Lang2 => 123,
        KeyCode::IntlYen => 124,
        KeyCode::SuperLeft => LEFT_SUPER,
        KeyCode::SuperRight => RIGHT_SUPER,
        KeyCode::ContextMenu => 127,
        KeyCode::BrowserStop => 128,
        KeyCode::Again => 129,
        KeyCode::Props => 130,
        KeyCode::Undo => 131,
        KeyCode::Copy => 133,
        KeyCode::Open => 134,
        KeyCode::Paste => 135,
        KeyCode::Find => 136,
        KeyCode::Cut => 137,
        KeyCode::Help => 138,
        KeyCode::Sleep => 142,
        KeyCode::WakeUp => 143,
        KeyCode::LaunchMail => 155,
        KeyCode::BrowserFavorites => 156,
        KeyCode::BrowserBack => 158,
        KeyCode::BrowserForward => 159,
        KeyCode::Eject => 161,
        KeyCode::MediaTrackNext => 163,
        KeyCode::MediaPlayPause => 164,
        KeyCode::MediaTrackPrevious => 165,
        KeyCode::MediaStop => 166,
        KeyCode::BrowserHome => 172,
        KeyCode::BrowserRefresh => 173,
        KeyCode::NumpadParenLeft => 179,
        KeyCode::NumpadParenRight => 180,
        KeyCode::F13 => 183,
        KeyCode::F14 => 184,
        KeyCode::F15 => 185,
        KeyCode::F16 => 186,
        KeyCode::F17 => 187,
        KeyCode::F18 => 188,
        KeyCode::F19 => 189,
        KeyCode::F20 => 190,
        KeyCode::F21 => 191,
        KeyCode::F22 => 192,
        KeyCode::F23 => 193,
        KeyCode::F24 => 194,
        KeyCode::BrowserSearch => 217,
        KeyCode::MediaSelect => 226,
        _ => return None,
    })
}

pub fn button(button: MouseButton) -> u16 {
    match button {
        MouseButton::Left => 0x110,
        MouseButton::Right => 0x111,
        MouseButton::Middle => 0x112,
        MouseButton::Back => 0x116,
        MouseButton::Forward => 0x115,
        MouseButton::Other(number) => number,
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    use winit::keyboard::PhysicalKey;
    use winit::platform::scancode::PhysicalKeyExtScancode;

    #[test]
    fn numbers_match_those_of_linux() {
        for number in 1..=247 {
            if let PhysicalKey::Code(code) = PhysicalKey::from_scancode(number)
                && let Some(ours) = key(code)
            {
                let linux = PhysicalKey::Code(code).to_scancode();
                assert_eq!(linux, Some(ours.into()), "{code:?}");
            }
        }
    }
}
