//! Types text that no key has, such as what an input method writes.
//!
//! Apps only take keys. So the text borrows keys that keyboards don't have, one for each
//! character, and the keymap says what they type. Apps look that up when they get to it, so a
//! key can only be lent again after a while.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

/// Keys that have a name in XKB, but do nothing in any layout tried so far.
const SPARE: [u16; 15] = [
    95, 112, 141, 146, 160, 170, 175, 176, 189, 194, 209, 211, 214, 222, 240,
];

/// How long apps have to look up a key.
const SETTLED: Duration = Duration::from_millis(100);

/// More than this can't be waiting.
const MOST: usize = 20_000;

const TAB: u16 = 15;
const ENTER: u16 = 28;

#[derive(Debug, Clone, Copy)]
enum Item {
    Character(char),
    Key { code: u16, down: bool },
}

/// Something to do now.
#[derive(Debug, Default, PartialEq)]
pub struct Batch {
    /// What the keymap has to change, before the keys.
    pub lent: Vec<(u16, char)>,
    pub steps: Vec<Step>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Step {
    /// Down and up at once, for a character of the text.
    Write(u16),
    Press {
        code: u16,
        down: bool,
    },
}

#[derive(Default)]
pub struct Typing {
    waiting: VecDeque<Item>,
    /// What each spare key types, and when it was last used.
    spare: [Option<(char, Instant)>; SPARE.len()],
}

impl Typing {
    pub fn is_done(&self) -> bool {
        self.waiting.is_empty()
    }

    pub fn write(&mut self, text: &str) {
        for character in text.chars() {
            self.add(Item::Character(character));
        }
    }

    /// Lets this key wait for the text before it.
    pub fn press(&mut self, code: u16, down: bool) {
        self.add(Item::Key { code, down });
    }

    fn add(&mut self, item: Item) {
        if self.waiting.len() < MOST {
            self.waiting.push_back(item);
        }
    }

    /// The keymap is another one now.
    pub fn forget(&mut self) {
        self.spare = Default::default();
    }

    /// Returns as much as can be done now. Call it again in a moment if that isn't all.
    pub fn next(&mut self, now: Instant) -> Batch {
        let mut batch = Batch::default();
        while let Some(&item) = self.waiting.front() {
            match item {
                Item::Key { code, down } => batch.steps.push(Step::Press { code, down }),
                Item::Character(character) => {
                    let code = match character {
                        '\n' => Some(ENTER),
                        '\t' => Some(TAB),
                        character if character.is_control() => None,
                        character => match self.lend(character, now, &mut batch.lent) {
                            Some(code) => Some(code),
                            None => return batch,
                        },
                    };
                    if let Some(code) = code {
                        batch.steps.push(Step::Write(code));
                    }
                }
            }
            self.waiting.pop_front();
        }
        batch
    }

    /// None if all keys are still needed. Otherwise the key, and what has to change for it.
    pub fn borrow(&mut self, wanted: char, now: Instant) -> Option<(u16, Vec<(u16, char)>)> {
        let mut lent = Vec::new();
        let code = self.lend(wanted, now, &mut lent)?;
        Some((code, lent))
    }

    /// None if all keys are still needed.
    fn lend(&mut self, wanted: char, now: Instant, lent: &mut Vec<(u16, char)>) -> Option<u16> {
        let has_it = |key: &Option<(char, Instant)>| key.is_some_and(|(has, _)| has == wanted);
        let place = self.spare.iter().position(has_it).or_else(|| {
            let used = |place: &usize| self.spare[*place].map(|(_, used)| used);
            let place = (0..SPARE.len()).min_by_key(used)?;
            let is_free = used(&place).is_none_or(|used| now.duration_since(used) >= SETTLED);
            is_free.then(|| {
                lent.push((SPARE[place], wanted));
                place
            })
        })?;
        self.spare[place] = Some((wanted, now));
        Some(SPARE[place])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What a batch types.
    fn text(batch: &Batch, known: &mut Vec<(u16, char)>) -> String {
        known.retain(|(code, _)| batch.lent.iter().all(|(lent, _)| lent != code));
        known.extend(&batch.lent);
        let steps = batch.steps.iter().map(|step| match *step {
            Step::Write(code) => known.iter().find(|(lent, _)| *lent == code).unwrap().1,
            Step::Press { .. } => '\n',
        });
        steps.collect()
    }

    #[test]
    fn long_text_waits_for_free_keys() {
        let now = Instant::now();
        let mut typing = Typing::default();
        let mut known = Vec::new();
        typing.write("\u{3053}\u{3093}\u{3053}");
        let batch = typing.next(now);
        assert_eq!((batch.lent.len(), batch.steps.len()), (2, 3));
        assert_eq!(text(&batch, &mut known), "\u{3053}\u{3093}\u{3053}");
        assert!(typing.is_done());

        // Two keys are taken already, but one of them types the first of these.
        typing.write("\u{3093}abcdefghijklmnop");
        typing.press(ENTER, true);
        let batch = typing.next(now);
        assert_eq!(text(&batch, &mut known), "\u{3093}abcdefghijklm");
        assert_eq!(typing.next(now), Batch::default());
        let batch = typing.next(now + SETTLED);
        assert_eq!(text(&batch, &mut known), "nop\n");
        assert!(typing.is_done());

        typing.forget();
        typing.write("a\u{7}");
        let batch = typing.next(now + SETTLED);
        assert_eq!((batch.lent.len(), batch.steps.len()), (1, 1));
    }

    #[test]
    fn no_layout_needs_the_borrowed_keys() {
        for layout in ["us", "de", "fr", "jp", "kr", "br", "ru"] {
            let keymap = crate::desktop::linux::keymap::with_layout(layout).unwrap();
            for code in SPARE {
                assert!(
                    crate::desktop::linux::keymap::is_unused(&keymap, code),
                    "{layout} {code}"
                );
            }
        }
    }
}
