//! Lets people type with their own keyboard's layout, although the computer keeps the one of
//! whoever sits there.
//!
//! This knows what browsers say about their keys. Other clients only name their layout, and these
//! systems don't have those of Linux. Their keys work by where they are on the keyboard.

use super::Computer;
use fae_protocol::Character;
use std::collections::BTreeMap;
use std::error::Error;

type Result<T> = std::result::Result<T, Box<dyn Error>>;

const SHIFT: [u16; 2] = [42, 54];
const CAPS_LOCK: u16 = 58;
const ALT_GR: u16 = 100;
/// Control, the left Alt, and the keys for Windows or commands.
const FOR_SHORTCUTS: [u16; 5] = [29, 97, 56, 125, 126];

/// What a key stands for while it is down.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Standing {
    /// For another one, which types here what they mean.
    For(u16),
    /// For nothing that has to be let go.
    Alone,
}

/// The keyboard of whoever types.
#[derive(Default)]
pub struct Theirs {
    /// What a key types. The number says what it takes, as the protocol has it.
    characters: BTreeMap<(u16, u8), char>,
    /// What is down that changes what others do.
    held: Vec<u16>,
    is_caps_locked: bool,
    standing: BTreeMap<u16, Standing>,
}

impl Theirs {
    pub fn learn(&mut self, characters: &[Character]) {
        for one in characters {
            if let Some(character) = char::from_u32(one.character) {
                self.characters.insert((one.code, one.level), character);
            }
        }
    }

    pub fn press(&mut self, code: u16, down: bool, computer: &mut impl Computer) -> Result<()> {
        self.hold(code, down);
        if !down {
            return match self.standing.remove(&code) {
                Some(Standing::For(other)) => computer.press(other, false),
                Some(Standing::Alone) => Ok(()),
                None => computer.press(code, false),
            };
        }
        // Here it may be Alt, which would open a menu.
        let types_more = self.characters.keys().any(|(_, level)| *level >= 2);
        if self.is_alt_gr(code) && (code != ALT_GR || types_more) {
            self.standing.insert(code, Standing::Alone);
            return Ok(());
        }
        let level = self.level();
        let Some(meant) = self.characters.get(&(code, level)).copied() else {
            return computer.press(code, true);
        };
        // Accents wait for the next key, which only the key itself does.
        let is_accent = ('\u{300}'..='\u{36f}').contains(&meant);
        let here = computer.key_for(meant);
        if is_accent || here == Some((code, level)) {
            return computer.press(code, true);
        }
        let is_shortcut = FOR_SHORTCUTS.iter().any(|key| self.held.contains(key));
        match here {
            Some((other, _)) if is_shortcut => {
                self.standing.insert(code, Standing::For(other));
                computer.press(other, true)
            }
            _ if is_shortcut => computer.press(code, true),
            _ => {
                self.standing.insert(code, Standing::Alone);
                let text = if self.is_caps_locked && level == 0 {
                    meant.to_uppercase().to_string()
                } else {
                    meant.to_string()
                };
                computer.write(&text)
            }
        }
    }

    fn hold(&mut self, code: u16, down: bool) {
        self.held.retain(|held| *held != code);
        let matters =
            SHIFT.contains(&code) || FOR_SHORTCUTS.contains(&code) || self.is_alt_gr(code);
        if down && matters {
            self.held.push(code);
        }
        self.is_caps_locked ^= down && code == CAPS_LOCK;
    }

    /// Zero as the character says that a key is this one.
    fn is_alt_gr(&self, code: u16) -> bool {
        code == ALT_GR || self.characters.get(&(code, 0)) == Some(&'\0')
    }

    /// One for Shift and two for AltGr.
    fn level(&self) -> u8 {
        let is_shifted = SHIFT.iter().any(|key| self.held.contains(key));
        let types_more = self.held.iter().any(|key| self.is_alt_gr(*key));
        u8::from(is_shifted) + 2 * u8::from(types_more)
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Canvas, Image, Wake};
    use super::*;
    use fae_protocol::Monitor;

    /// One with an American keyboard that writes down what happens.
    #[derive(Default)]
    struct American(Vec<String>);

    impl Computer for American {
        const NAME: &str = "Test";

        fn open() -> Result<Self> {
            Ok(Self::default())
        }

        fn watch(&mut self, _: Wake) -> Result<()> {
            Ok(())
        }

        fn monitors(&mut self) -> Vec<Monitor> {
            Vec::new()
        }

        fn look(&mut self, _: &mut Canvas) -> Result<bool> {
            Ok(false)
        }

        fn cursor(&mut self) -> Option<Image> {
            None
        }

        fn key_for(&mut self, character: char) -> Option<(u16, u8)> {
            match character {
                'q' => Some((16, 0)),
                'y' => Some((21, 0)),
                'Y' => Some((21, 1)),
                'z' => Some((44, 0)),
                _ => None,
            }
        }

        fn press(&mut self, code: u16, down: bool) -> Result<()> {
            self.0
                .push(format!("{code}{}", if down { "+" } else { "-" }));
            Ok(())
        }

        fn write(&mut self, text: &str) -> Result<()> {
            self.0.push(text.into());
            Ok(())
        }

        fn move_to(&mut self, _: i32, _: i32) -> Result<()> {
            Ok(())
        }

        fn click(&mut self, _: u16, _: bool) -> Result<()> {
            Ok(())
        }

        fn scroll(&mut self, _: i32, _: i32) -> Result<()> {
            Ok(())
        }
    }

    #[test]
    fn a_german_types_on_an_american_keyboard() {
        let mut theirs = Theirs::default();
        let mut here = American::default();
        let characters = [
            (16, 0, 'q'),
            (16, 2, '@'),
            (21, 0, 'z'),
            (21, 1, 'Z'),
            (26, 0, 'ü'),
            (13, 0, '\u{301}'),
        ];
        let characters = characters.map(|(code, level, character)| Character {
            code,
            level,
            character: character.into(),
        });
        theirs.learn(&characters);
        let mut hit = |codes: &[u16]| {
            for code in codes {
                theirs.press(*code, true, &mut here).unwrap();
            }
            for code in codes.iter().rev() {
                theirs.press(*code, false, &mut here).unwrap();
            }
            std::mem::take(&mut here.0).join(" ")
        };
        assert_eq!(hit(&[16]), "16+ 16-");
        assert_eq!(hit(&[21]), "z");
        assert_eq!(hit(&[42, 21]), "42+ Z 42-");
        assert_eq!(hit(&[29, 21]), "29+ 44+ 44- 29-");
        assert_eq!(hit(&[100, 16]), "@");
        assert_eq!(hit(&[13]), "13+ 13-");
        assert_eq!(hit(&[105]), "105+ 105-");
        assert_eq!(hit(&[58]), "58+ 58-");
        assert_eq!(hit(&[26]), "Ü");
    }
}
