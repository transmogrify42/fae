//! Descriptions of keyboards in XKB's text format.

use fae_protocol::Character;
use smithay::input::keyboard::keysyms as names;
use smithay::input::keyboard::xkb::{
    self, COMPILE_NO_FLAGS, CONTEXT_NO_FLAGS, Context, KEYMAP_FORMAT_TEXT_V1, Keycode, Keymap,
    Keysym,
};
use std::collections::BTreeMap;
use std::fmt::Write;

/// A normal keyboard with this layout. None if it could mean anything other than a few of
/// XKB's own files.
pub fn with_layout(layout: &str) -> Option<String> {
    let is_safe = |c: char| c.is_ascii_alphanumeric() || "_-()+".contains(c);
    if layout.is_empty() || layout.len() > 200 || !layout.chars().all(is_safe) {
        return None;
    }
    Some(format!(
        r#"xkb_keymap {{
            xkb_keycodes {{ include "evdev+aliases(qwerty)" }};
            xkb_types {{ include "complete" }};
            xkb_compat {{ include "complete" }};
            xkb_symbols {{ include "pc+{layout}+inet(evdev)" }};
        }};"#
    ))
}

/// Makes a viewer's own keymap usable here. None if that isn't possible. This is against
/// accidents: whoever wants to harm the desktop on purpose can do that by typing.
pub fn checked(keymap: &str) -> Option<String> {
    // Complete ones have about 60 KB, and no need for this computer's files.
    let has_file = keymap.to_ascii_lowercase().contains("include");
    // XKB's library can't take a zero.
    if keymap.len() > 1 << 20 || has_file || keymap.contains('\0') {
        return None;
    }
    // The person's own computer may have a key that ends its screen. Here, it would end the
    // desktop and lose their work.
    Some(keymap.replace("Terminate()", "NoAction()"))
}

/// Where the right Alt key is, which is AltGr on many keyboards.
const RIGHT_ALT: u16 = 100;

/// With Shift, AltGr and both.
const LEVELS: usize = 4;

/// Changes a complete keymap so that its first layout types these characters. None if it does
/// already, or can't.
pub fn with_characters(keymap: String, characters: &[Character]) -> Option<String> {
    let keymap = compile(keymap)?;
    let types = |code: Keycode, level| match keymap.key_get_syms_by_level(code, 0, level) {
        [one] => *one,
        _ => Keysym::NoSymbol,
    };
    let mut changed: BTreeMap<Keycode, [Keysym; LEVELS]> = BTreeMap::new();
    let mut has_alt_gr = true;
    for character in characters {
        let code = Keycode::new(u32::from(character.code) + 8);
        let level = usize::from(character.level);
        if character.character == 0 && character.code == RIGHT_ALT {
            has_alt_gr = types(code, 0).raw() == names::KEY_ISO_Level3_Shift;
            continue;
        }
        let Some(wanted) = symbol(character.character).filter(|_| level < LEVELS) else {
            continue;
        };
        let now = changed.get(&code).map(|levels| levels[level]);
        if now.unwrap_or_else(|| types(code, level as u32)) != wanted {
            let old = || [0, 1, 2, 3].map(|level| types(code, level));
            changed.entry(code).or_insert_with(old)[level] = wanted;
        }
    }
    let mut lines = String::new();
    for (code, levels) in changed {
        let Some(name) = keymap.key_get_name(code) else {
            continue;
        };
        let has_case = match [levels[0], levels[1]].map(Keysym::key_char) {
            [Some(small), Some(large)] => {
                small != large && small.to_uppercase().eq(std::iter::once(large))
            }
            _ => false,
        };
        let kind = match (levels[2..] == [Keysym::NoSymbol; 2], has_case) {
            (true, true) => "ALPHABETIC",
            (true, false) => "TWO_LEVEL",
            (false, true) => "FOUR_LEVEL_SEMIALPHABETIC",
            (false, false) => "FOUR_LEVEL",
        };
        let levels = levels.map(xkb::keysym_get_name).join(", ");
        // Two names are for no more than two levels.
        let levels = levels
            .strip_suffix(", NoSymbol, NoSymbol")
            .unwrap_or(&levels);
        let _ = writeln!(
            lines,
            "key <{name}> {{ type[Group1] = \"{kind}\", symbols[Group1] = [ {levels} ] }};"
        );
    }
    if !has_alt_gr {
        lines.push_str(
            "key <RALT> { type[Group1] = \"ONE_LEVEL\", symbols[Group1] = [ ISO_Level3_Shift ] };\n\
             modifier_map Mod5 { <RALT> };\n",
        );
    }
    if lines.is_empty() {
        return None;
    }
    with_lines(&keymap, &lines)
}

/// Changes a complete keymap so that these keys type these characters, whatever else is down.
pub fn with_text(keymap: String, keys: &[(u16, char)]) -> Option<String> {
    let keymap = compile(keymap)?;
    let mut lines = String::new();
    for &(code, character) in keys {
        let name = keymap.key_get_name(Keycode::new(u32::from(code) + 8))?;
        let symbol = xkb::keysym_get_name(Keysym::from_char(character));
        // This type takes notice of Shift and Caps Lock. Otherwise apps would make a capital
        // letter by themselves.
        let _ = writeln!(
            lines,
            "key <{name}> {{ type[Group1] = \"ALPHABETIC\", \
             symbols[Group1] = [ {symbol}, {symbol} ] }};"
        );
    }
    with_lines(&keymap, &lines)
}

/// The key that types this, without any other.
pub fn key_of(keymap: String, character: char) -> Option<u16> {
    let keymap = compile(keymap)?;
    let state = xkb::State::new(&keymap);
    let symbol = Keysym::from_char(character);
    let codes = keymap.min_keycode().raw()..=keymap.max_keycode().raw();
    let mut codes = codes.map(Keycode::new);
    let code = codes.find(|code| state.key_get_one_sym(*code) == symbol)?;
    u16::try_from(code.raw() - 8).ok()
}

pub fn compile(keymap: String) -> Option<Keymap> {
    let context = Context::new(CONTEXT_NO_FLAGS);
    Keymap::new_from_string(&context, keymap, KEYMAP_FORMAT_TEXT_V1, COMPILE_NO_FLAGS)
}

/// The kind of key that has capital letters and AltGr. XKB's library, at least version 1.13, leaves out
/// what no key uses yet. Without it, such a key would only type its small letter.
const SEMIALPHABETIC: &str = r#"
type "FOUR_LEVEL_SEMIALPHABETIC" {
    modifiers= Shift+Lock+LevelThree;
    map[Shift]= 2;
    map[Lock]= 2;
    map[LevelThree]= 3;
    map[Lock+LevelThree]= 3;
    preserve[Lock+LevelThree]= Lock;
    map[Shift+LevelThree]= 4;
    map[Shift+Lock+LevelThree]= 4;
    preserve[Shift+Lock+LevelThree]= Lock;
};"#;

/// Adds these to the symbols.
fn with_lines(keymap: &Keymap, lines: &str) -> Option<String> {
    // What comes last counts, and the symbols are the last section.
    let mut text = keymap.get_as_string(KEYMAP_FORMAT_TEXT_V1);
    let last_section = text.rfind("};").and_then(|end| text[..end].rfind("};"))?;
    text.insert_str(last_section, lines);
    if !text.contains("type \"FOUR_LEVEL_SEMIALPHABETIC\"") {
        let types = text.find("\nxkb_types ")?;
        let end = types + text[types..].find("\n};")?;
        text.insert_str(end, SEMIALPHABETIC);
    }
    Some(text)
}

/// The keys that add something to the next letter, and the combining characters that stand for them.
const DEAD: [(u32, u32); 13] = [
    (0x300, names::KEY_dead_grave),
    (0x301, names::KEY_dead_acute),
    (0x302, names::KEY_dead_circumflex),
    (0x303, names::KEY_dead_tilde),
    (0x304, names::KEY_dead_macron),
    (0x306, names::KEY_dead_breve),
    (0x307, names::KEY_dead_abovedot),
    (0x308, names::KEY_dead_diaeresis),
    (0x30a, names::KEY_dead_abovering),
    (0x30b, names::KEY_dead_doubleacute),
    (0x30c, names::KEY_dead_caron),
    (0x327, names::KEY_dead_cedilla),
    (0x328, names::KEY_dead_ogonek),
];

/// What XKB calls a character. A combining one stands for the dead key that adds it.
pub fn symbol(character: u32) -> Option<Keysym> {
    if let Some((_, dead)) = DEAD.iter().find(|(combining, _)| *combining == character) {
        return Some((*dead).into());
    }
    let character = char::from_u32(character).filter(|c| !c.is_control())?;
    // XKB's library has this too, but not in RHEL 8.
    let symbol = Keysym::from_char(character);
    (symbol != Keysym::NoSymbol).then_some(symbol)
}

/// The other way around. None for what types nothing by itself, and for the number pad, whose keys
/// are the same everywhere.
pub fn character(symbol: Keysym) -> Option<char> {
    if let Some((combining, _)) = DEAD.iter().find(|(_, dead)| *dead == symbol.raw()) {
        return char::from_u32(*combining);
    }
    if (names::KEY_KP_Space..=names::KEY_KP_Equal).contains(&symbol.raw()) {
        return None;
    }
    symbol
        .key_char()
        .filter(|character| !character.is_control())
}

/// The parts of a keymap, as files that XKB can put together again: the folder of each, and what is in
/// it. None if it isn't right.
pub fn as_files(keymap: String) -> Option<Vec<(&'static str, String)>> {
    const PARTS: [(&str, &str); 4] = [
        ("keycodes", "xkb_keycodes"),
        ("types", "xkb_types"),
        ("compat", "xkb_compatibility"),
        ("symbols", "xkb_symbols"),
    ];
    let text = compile(keymap)?.get_as_string(KEYMAP_FORMAT_TEXT_V1);
    let part = |start: &str| {
        let part = &text[text.find(&format!("\n{start} "))?..];
        // Only the end of a part has no space in front of it.
        Some(part[..part.find("\n};")? + 3].to_owned())
    };
    let parts = PARTS.iter();
    parts
        .map(|(folder, start)| Some((*folder, part(start)?)))
        .collect()
}

/// The capital letter of a small one, and the other way around.
pub fn other_case(symbol: Keysym) -> Option<Keysym> {
    let letter = symbol.key_char()?;
    let one = |mut letters: Box<dyn Iterator<Item = char>>| letters.next().filter(|c| *c != letter);
    let other =
        one(Box::new(letter.to_uppercase())).or_else(|| one(Box::new(letter.to_lowercase())))?;
    Some(Keysym::from_char(other))
}

/// Whether a key has a name but types nothing.
#[cfg(test)]
pub fn is_unused(keymap: &str, code: u16) -> bool {
    let keymap = compile(keymap.into()).unwrap();
    let code = Keycode::new(u32::from(code) + 8);
    keymap.key_get_name(code).is_some() && keymap.num_layouts_for_key(code) == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_key_for_warming_up_types_nothing() {
        for layout in ["us", "de", "fr"] {
            let keymap = with_layout(layout).unwrap();
            assert!(is_unused(&keymap, super::super::keyboard::UNKNOWN));
        }
    }

    #[test]
    fn a_layout_can_only_name_files_of_xkb() {
        let keymap = with_layout("de(nodeadkeys)+ctrl(nocaps)").unwrap();
        assert!(keymap.contains("\"pc+de(nodeadkeys)+ctrl(nocaps)+inet(evdev)\""));
        for bad in [
            "",
            "../../etc/passwd",
            "us\" }; //",
            "us\n",
            &"us+".repeat(100),
        ] {
            assert_eq!(with_layout(bad), None, "{bad}");
        }
    }

    #[test]
    fn a_keymap_can_not_read_files_or_end_the_desktop() {
        assert_eq!(checked("xkb_symbols { include \"/etc/passwd\" };"), None);
        assert_eq!(checked("INCLUDE \"evdev\""), None);
        assert_eq!(checked("a\0b"), None);
        let safe = checked("{ action= Terminate(); };").unwrap();
        assert_eq!(safe, "{ action= NoAction(); };");
    }

    fn learned(code: u16, level: u8, character: char) -> Character {
        Character {
            code,
            level,
            character: character.into(),
        }
    }

    /// What this keymap types with these keys held down.
    fn typed(keymap: &str, held: &[u32], code: u16) -> Keysym {
        let mut state = xkb::State::new(&compile(keymap.into()).expect("it is right"));
        for key in held {
            state.update_key((key + 8).into(), xkb::KeyDirection::Down);
        }
        state.key_get_one_sym((u32::from(code) + 8).into())
    }

    #[test]
    fn keys_type_what_was_learned() {
        const SHIFT: u32 = 42;
        const ALT_GR: u32 = RIGHT_ALT as u32;
        const CAPS: u32 = 58;
        let us = with_layout("us").unwrap();
        // The first is on the key for a semicolon, and L has an at sign on a Mac.
        let german = [
            learned(39, 0, '\u{f6}'),
            learned(39, 1, '\u{d6}'),
            learned(13, 0, '\u{301}'),
            learned(RIGHT_ALT, 0, '\0'),
            learned(38, 2, '@'),
        ];
        let keymap = with_characters(us, &german).unwrap();
        let types = |held: &[u32], code| typed(&keymap, held, code).key_char();
        assert_eq!(types(&[], 39), Some('\u{f6}'));
        assert_eq!(types(&[SHIFT], 39), Some('\u{d6}'));
        assert_eq!(types(&[CAPS], 39), Some('\u{d6}'));
        assert_eq!(typed(&keymap, &[], 13).raw(), names::KEY_dead_acute);
        assert_eq!(types(&[ALT_GR], 38), Some('@'));
        // The rest stays.
        assert_eq!(types(&[SHIFT], 13), Some('+'));
        assert_eq!(types(&[SHIFT], 38), Some('L'));
        assert_eq!(types(&[SHIFT], 30), Some('A'));
        // It knows all that now, and can still learn more.
        assert_eq!(with_characters(keymap.clone(), &german), None);
        let more = with_characters(keymap, &[learned(18, 2, '\u{20ac}')]).unwrap();
        assert_eq!(typed(&more, &[ALT_GR], 18).key_char(), Some('\u{20ac}'));
        assert_eq!(typed(&more, &[ALT_GR], 38).key_char(), Some('@'));
    }

    #[test]
    fn spare_keys_type_text() {
        let us = with_layout("us").unwrap();
        let text = [(95, '\u{65e5}'), (112, '\u{e9}'), (141, '\u{1f600}')];
        let keymap = with_text(us, &text).unwrap();
        for (code, character) in text {
            for held in [&[][..], &[42], &[58]] {
                assert_eq!(typed(&keymap, held, code).key_char(), Some(character));
            }
        }
        let again = with_text(keymap, &[(95, 'x')]).unwrap();
        assert_eq!(typed(&again, &[], 95).key_char(), Some('x'));
        assert_eq!(typed(&again, &[], 112).key_char(), Some('\u{e9}'));
    }

    #[test]
    fn a_keymap_is_the_same_from_files() {
        let folder = std::env::temp_dir().join(format!("fae-keymap-{}", std::process::id()));
        let keymap = with_text(with_layout("de").unwrap(), &[(95, '\u{65e5}')]).unwrap();
        for (name, text) in as_files(keymap).unwrap() {
            std::fs::create_dir_all(folder.join(name)).unwrap();
            std::fs::write(folder.join(name).join("fae"), text).unwrap();
        }
        let mut files = Context::new(xkb::CONTEXT_NO_DEFAULT_INCLUDES);
        assert!(files.include_path_append(&folder));
        let text = "xkb_keymap { xkb_keycodes { include \"fae\" }; xkb_types { include \"fae\" }; \
                    xkb_compat { include \"fae\" }; xkb_symbols { include \"fae\" }; };";
        let format = KEYMAP_FORMAT_TEXT_V1;
        let made = Keymap::new_from_string(&files, text.into(), format, COMPILE_NO_FLAGS);
        std::fs::remove_dir_all(&folder).unwrap();
        let made = made.unwrap().get_as_string(format);
        assert_eq!(typed(&made, &[], 95).key_char(), Some('\u{65e5}'));
        assert_eq!(typed(&made, &[], 21).key_char(), Some('z'));
        assert_eq!(typed(&made, &[RIGHT_ALT.into()], 16).key_char(), Some('@'));
    }

    #[test]
    fn nothing_changes_without_a_reason() {
        let us = with_layout("us").unwrap();
        let same = [learned(30, 0, 'a'), learned(30, 1, 'A'), learned(3, 1, '@')];
        assert_eq!(with_characters(us.clone(), &same), None);
        let wrong = [
            learned(30, 4, 'x'),
            learned(30, 0, '\n'),
            learned(999, 0, 'x'),
        ];
        assert_eq!(with_characters(us, &wrong), None);
    }
}
