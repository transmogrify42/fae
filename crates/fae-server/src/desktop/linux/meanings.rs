//! Types in a desktop that keeps its own keyboard layout. It hears what each key means to whoever
//! types, and finds the key for that in its own.

use super::input::Input;
use super::keymap;
use super::sharing::{Session, Told};
use super::translating::Theirs;
use smithay::input::keyboard::Keysym;
use smithay::input::keyboard::keysyms as names;
use std::collections::BTreeMap;

#[derive(Default)]
pub struct Meanings {
    theirs: Theirs,
    /// What the keys that are down have typed. None if they went as they are.
    held: BTreeMap<u16, Option<Keysym>>,
}

impl Meanings {
    /// Returns false for input that isn't from a keyboard.
    pub fn handle(
        &mut self,
        input: &Input,
        session: &(impl Session + ?Sized),
    ) -> zbus::Result<bool> {
        match input {
            Input::Key { code, down } => self.press_key(*code, *down, session)?,
            Input::Text(text) => {
                for character in text.chars() {
                    let symbol = match character {
                        '\n' => Some(Keysym::Return),
                        '\t' => Some(Keysym::Tab),
                        _ => keymap::symbol(character.into()),
                    };
                    if let Some(symbol) = symbol {
                        session.press_symbol(symbol.raw(), true)?;
                        session.press_symbol(symbol.raw(), false)?;
                    }
                }
            }
            Input::Paste { in_terminal } => {
                let (holds, key) = if *in_terminal {
                    (Keysym::Shift_L, Keysym::Insert)
                } else {
                    (Keysym::Control_L, Keysym::v)
                };
                for (symbol, down) in [(holds, true), (key, true), (key, false), (holds, false)] {
                    session.press_symbol(symbol.raw(), down)?;
                }
            }
            Input::Layout(_)
            | Input::Keymap(_)
            | Input::LayoutInKeymap(_)
            | Input::Characters(_) => self.theirs.learn(input),
            _ => return Ok(false),
        }
        Ok(true)
    }

    /// GNOME would take Shift for held forever, also at its own keyboard.
    pub fn let_go(&mut self, session: &(impl Session + ?Sized)) {
        while let Some((code, symbol)) = self.held.pop_first() {
            // The session may have ended already.
            let _ = pass_on(session, code, symbol, false);
        }
    }

    fn press_key(&mut self, code: u16, down: bool, session: &(impl Session + ?Sized)) -> Told {
        let theirs = self.theirs.symbol(code, down);
        if down {
            self.held.insert(code, theirs);
            return pass_on(session, code, theirs, true);
        }
        match self.held.remove(&code) {
            Some(symbol) => pass_on(session, code, symbol, false),
            None => Ok(()),
        }
    }
}

fn pass_on(
    session: &(impl Session + ?Sized),
    code: u16,
    symbol: Option<Keysym>,
    down: bool,
) -> Told {
    match symbol {
        // The others have its effect already.
        Some(symbol) if symbol.raw() == names::KEY_Caps_Lock => Ok(()),
        Some(symbol) => session.press_symbol(symbol.raw(), down),
        None => session.press_key(code, down),
    }
}
