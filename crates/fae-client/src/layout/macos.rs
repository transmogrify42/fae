use super::Known;
use std::ffi::{CStr, c_char, c_void};
use winit::event_loop::OwnedDisplayHandle;

pub struct Layout;

impl Layout {
    pub fn watch(_: OwnedDisplayHandle) -> Self {
        Self
    }

    /// None if XKB has nothing like it. Must be called on the main thread.
    pub fn now(&self) -> Option<Known> {
        let name = name()?;
        let name = name.strip_prefix("com.apple.keylayout.")?;
        let layout = LAYOUTS.iter().find(|(apple, _)| *apple == name)?;
        Some(Known::Name(layout.1.to_owned()))
    }
}

/// Apple's keyboards have some signs in other places, for which XKB has `mac` variants.
const LAYOUTS: [(&str, &str); 48] = [
    ("ABC", "us"),
    ("ABC-AZERTY", "fr(mac)"),
    ("ABC-Extended", "us"),
    ("ABC-QWERTZ", "de(mac)"),
    ("Australian", "us"),
    ("Austrian", "at(mac)"),
    ("Belgian", "be"),
    ("Brazilian", "br"),
    ("Brazilian-ABNT2", "br"),
    ("Brazilian-Pro", "us"),
    ("British", "gb(mac)"),
    ("British-PC", "gb"),
    ("Canadian", "us"),
    ("Canadian-CSA", "ca(multix)"),
    ("Colemak", "us(colemak)"),
    ("Croatian", "hr"),
    ("Croatian-PC", "hr"),
    ("Czech", "cz"),
    ("Czech-QWERTY", "cz(qwerty)"),
    ("Danish", "dk(mac)"),
    ("Dutch", "nl(mac)"),
    ("Dvorak", "us(dvorak)"),
    ("Estonian", "ee"),
    ("Finnish", "fi(mac)"),
    ("French", "fr(mac)"),
    ("French-PC", "fr"),
    ("German", "de(mac)"),
    ("Greek", "gr"),
    ("Hebrew", "il"),
    ("Hungarian", "hu"),
    ("Icelandic", "is(mac)"),
    ("Irish", "ie"),
    ("Italian-Pro", "it(mac)"),
    ("Norwegian", "no(mac)"),
    ("Polish", "pl(qwertz)"),
    ("PolishPro", "pl"),
    ("Portuguese", "pt(mac)"),
    ("Russian", "ru(mac)"),
    ("RussianWin", "ru"),
    ("Slovak", "sk"),
    ("Slovenian", "si"),
    ("Spanish-ISO", "es"),
    ("Swedish-Pro", "se(mac)"),
    ("SwissFrench", "ch(fr_mac)"),
    ("SwissGerman", "ch(de_mac)"),
    ("Turkish-QWERTY-PC", "tr"),
    ("US", "us"),
    ("USInternational-PC", "us(intl)"),
];

/// Apple's name for the layout in use.
fn name() -> Option<String> {
    let mut name = [0 as c_char; 256];
    // SAFETY: these are Apple's declarations. The source is released once, and the name
    // that it owns is copied before that.
    unsafe {
        let source = TISCopyCurrentKeyboardLayoutInputSource();
        if source.is_null() {
            return None;
        }
        let id = TISGetInputSourceProperty(source, kTISPropertyInputSourceID);
        let size = name.len() as isize;
        let copied = !id.is_null() && CFStringGetCString(id, name.as_mut_ptr(), size, UTF_8) != 0;
        CFRelease(source);
        copied.then(|| CStr::from_ptr(name.as_ptr()).to_string_lossy().into_owned())
    }
}

const UTF_8: u32 = 0x0800_0100;

#[link(name = "Carbon", kind = "framework")]
unsafe extern "C" {
    static kTISPropertyInputSourceID: *const c_void;
    fn TISCopyCurrentKeyboardLayoutInputSource() -> *const c_void;
    fn TISGetInputSourceProperty(source: *const c_void, key: *const c_void) -> *const c_void;
}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFRelease(object: *const c_void);
    fn CFStringGetCString(
        string: *const c_void,
        buffer: *mut c_char,
        size: isize,
        encoding: u32,
    ) -> u8;
}
