//! Lets people type with their own keyboard's layout in a desktop that keeps another one, because
//! someone else sits there.

use super::input::Input;
use super::keymap;
use smithay::input::keyboard::keysyms as names;
use smithay::input::keyboard::xkb::{
    KEYMAP_FORMAT_TEXT_V1, KeyDirection, Keycode, Keymap, Keysym, State,
};
use std::collections::BTreeMap;
use x11rb::protocol::xproto::KeyButMask;

/// X11 numbers keys this much higher than Linux.
pub const KEYS: u16 = 8;

/// The keyboard of whoever types.
#[derive(Default)]
pub struct Theirs {
    /// None until someone has said what they have.
    state: Option<State>,
}

/// What to do with a key.
#[derive(Debug, PartialEq)]
pub enum Meaning {
    /// It is the same here.
    Same,
    /// Here, it has to be another key, which types this.
    Types(char),
    /// It has nothing to do here.
    Nothing,
}

impl Theirs {
    /// Takes in one of the ways to describe a layout.
    pub fn learn(&mut self, input: &Input) {
        let current = self.state.as_ref().map(State::get_keymap);
        let new = match input {
            Input::Layout(layout) => {
                // This computer may know the language but not one of the options after it.
                let language = layout.split('+').next().unwrap_or_default();
                let mut tries = [layout, language].into_iter();
                tries.find_map(|layout| keymap::compile(keymap::with_layout(layout)?))
            }
            Input::Keymap(text) => keymap::checked(text).and_then(keymap::compile),
            Input::Characters(characters) => {
                let current =
                    current.map_or_else(|| keymap::with_layout("us"), |now| text_of(&now));
                let new = current.and_then(|text| {
                    keymap::with_characters(text.clone(), characters).or(Some(text))
                });
                new.and_then(keymap::compile)
            }
            Input::LayoutInKeymap(number) => {
                if let Some(state) = &mut self.state {
                    state.update_mask(0, 0, 0, 0, 0, (*number).into());
                }
                return;
            }
            _ => return,
        };
        if let Some(new) = new {
            self.state = Some(State::new(&new));
        }
    }

    /// What this key types for them. None if it isn't known, or if it is on the number pad, whose
    /// keys are the same everywhere.
    pub fn symbol(&mut self, code: u16, down: bool) -> Option<Keysym> {
        let symbol = self.take(code, down)?;
        let is_on_pad = matches!(code, 55 | 69 | 71..=83 | 96 | 98 | 117 | 121);
        (!is_on_pad && symbol != Keysym::NoSymbol).then_some(symbol)
    }

    /// Returns what the key types, and remembers it if it changes what others type.
    fn take(&mut self, code: u16, down: bool) -> Option<Keysym> {
        let state = self.state.as_mut()?;
        let place = Keycode::new(u32::from(code + KEYS));
        let symbol = state.key_get_one_sym(place);
        let way = if down {
            KeyDirection::Down
        } else {
            KeyDirection::Up
        };
        state.update_key(place, way);
        Some(symbol)
    }

    /// What this key means to them, and `here` in this desktop.
    pub fn press(&mut self, code: u16, down: bool, here: &Here, held: KeyButMask) -> Meaning {
        let Some(theirs) = self.take(code, down) else {
            return Meaning::Same;
        };
        let ours = here.symbol(code, held);
        if theirs == ours {
            return Meaning::Same;
        }
        // What Alt would do with the character that it helps to type is something else.
        if theirs.raw() == names::KEY_ISO_Level3_Shift {
            return Meaning::Nothing;
        }
        keymap::character(theirs).map_or(Meaning::Same, Meaning::Types)
    }
}

fn text_of(keymap: &Keymap) -> Option<String> {
    Some(keymap.get_as_string(KEYMAP_FORMAT_TEXT_V1))
}

/// What the keys type in this desktop, as X11 tells all apps.
#[derive(Default)]
pub struct Here {
    pub first: u8,
    pub symbols_per_key: u8,
    pub symbols: Vec<u32>,
}

impl Here {
    fn symbol(&self, code: u16, held: KeyButMask) -> Keysym {
        let held = u16::from(held);
        let has = |mask: KeyButMask| held & u16::from(mask) != 0;
        let is_shifted = usize::from(has(KeyButMask::SHIFT));
        // Which of several layouts is on.
        let layout = usize::from(held >> 13 & 1);
        // The third and fourth of the first layout come after both of the second.
        let column = if has(KeyButMask::MOD5) && layout == 0 {
            4
        } else {
            layout * 2
        };
        let per_key = usize::from(self.symbols_per_key);
        let key = usize::from(code + KEYS).checked_sub(self.first.into());
        let symbol = |column: usize| {
            let at = key.filter(|_| column < per_key)? * per_key + column;
            self.symbols.get(at).copied().filter(|symbol| *symbol != 0)
        };
        let alone = symbol(column);
        let found = Keysym::new(symbol(column + is_shifted).or(alone).unwrap_or(0));
        let is_letter = |symbol: Keysym| keymap::other_case(symbol).is_some();
        let needs_case = is_shifted == 1 && symbol(column + 1).is_none();
        if is_letter(found) && (needs_case || has(KeyButMask::LOCK)) {
            return keymap::other_case(found).unwrap_or(found);
        }
        found
    }
}

/// Which keys stand in for others that are down.
pub type StandIns = BTreeMap<u16, u16>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_german_types_on_an_american_keyboard() {
        // Only the keys from Q to right bracket, and Z.
        let rows = [(16_u16, 'q'), (21, 'y'), (26, '['), (44, 'z')];
        let mut here = Here {
            first: 8,
            symbols_per_key: 2,
            symbols: vec![0; 2 * 248],
        };
        for (code, character) in rows {
            let at = usize::from(code) * 2;
            here.symbols[at] = character.into();
            here.symbols[at + 1] = if character == '[' {
                '{'
            } else {
                character.to_ascii_uppercase()
            }
            .into();
        }
        let nothing = KeyButMask::default();
        let mut theirs = Theirs::default();
        assert_eq!(theirs.press(21, true, &here, nothing), Meaning::Same);
        theirs.learn(&Input::Layout("de".into()));
        let mut hit = |code, held| {
            let meaning = theirs.press(code, true, &here, held);
            theirs.press(code, false, &here, held);
            meaning
        };
        assert_eq!(hit(16, nothing), Meaning::Same);
        assert_eq!(hit(21, nothing), Meaning::Types('z'));
        assert_eq!(hit(44, KeyButMask::CONTROL), Meaning::Types('y'));
        assert_eq!(hit(26, nothing), Meaning::Types('\u{fc}'));
        // The key for accents, and one that types nothing.
        assert_eq!(hit(13, nothing), Meaning::Types('\u{301}'));
        assert_eq!(hit(105, nothing), Meaning::Same);
        let alt_gr = 100;
        assert_eq!(theirs.press(alt_gr, true, &here, nothing), Meaning::Nothing);
        assert_eq!(theirs.press(16, true, &here, nothing), Meaning::Types('@'));
    }
}
