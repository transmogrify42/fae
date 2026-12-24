//! What people write to each other: in a desktop, or in a room of the managed service. This knows the
//! messages and who may change them, but not how they reach anyone.

use fae_protocol::link::Secret;
use fae_protocol::{Message, Reactions, Said};
use std::borrow::Cow;
use std::collections::VecDeque;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// How many are kept for people who come later.
const MOST: usize = 500;

/// How many characters one can have.
const LONGEST: usize = 4000;

/// Someone can write this many at once, and then one more after each pause. Otherwise one person
/// could push out what the others have written.
const BURST: u32 = 8;
const PAUSE: Duration = Duration::from_millis(500);

/// The largest image, and how much all of them can be. The oldest go first.
const LARGEST_IMAGE: usize = 1 << 20;
const ALL_IMAGES: usize = 32 << 20;

/// What to tell someone who is too fast.
pub const TOO_MANY: &str = "You are sending too many messages. Wait a moment";

/// How many different reactions a message can have, and how long one can be.
const MOST_REACTIONS: usize = 20;
const LONGEST_REACTION: usize = 16;

/// How long someone counts as writing after their client has said so.
const WRITES: Duration = Duration::from_secs(5);

/// Everything that was written lately. `Given` is what agents add to their messages.
pub struct Written<Given = ()> {
    messages: VecDeque<Entry<Given>>,
    next: u64,
    /// Who is writing now, and since when.
    typing: Vec<(u64, Instant)>,
}

impl<Given> Default for Written<Given> {
    fn default() -> Self {
        Self {
            messages: VecDeque::new(),
            next: 0,
            typing: Vec::new(),
        }
    }
}

/// Someone who has written something. They may be gone.
#[derive(Debug, Clone, PartialEq)]
pub struct Author {
    pub id: u64,
    pub name: String,
    /// What they come back with, under another number.
    pub token: Option<Secret>,
    /// The owner can delete everything, and is the same person on every connection.
    pub is_owner: bool,
}

impl Author {
    pub fn new(id: u64, name: &str) -> Self {
        Self {
            id,
            name: name.into(),
            token: None,
            is_owner: false,
        }
    }

    /// Whether this is the same person, who can be here twice or have come back.
    pub fn is(&self, other: &Self) -> bool {
        self.id == other.id
            || (self.token.is_some() && self.token == other.token)
            || (self.is_owner && other.is_owner)
    }
}

pub struct Entry<Given = ()> {
    pub number: u64,
    pub author: Author,
    pub text: String,
    /// In seconds since 1970.
    pub time: u64,
    pub reply_to: u64,
    pub has_changed: bool,
    pub image: Vec<u8>,
    pub has_image: bool,
    pub reactions: Vec<(String, Vec<Author>)>,
    /// None if a person wrote it.
    pub answer: Option<Given>,
}

impl<Given> Entry<Given> {
    /// An empty one.
    pub fn new(author: Author, reply_to: u64, answer: Option<Given>) -> Self {
        let now = SystemTime::now().duration_since(UNIX_EPOCH);
        Self {
            number: 0,
            author,
            text: String::new(),
            time: now.unwrap_or_default().as_secs(),
            reply_to,
            has_changed: false,
            image: Vec::new(),
            has_image: false,
            reactions: Vec::new(),
            answer,
        }
    }

    /// For this person, but without the answer of an agent. Without the image, they know it already.
    pub fn for_person(&self, person: &Author, with_image: bool) -> Said<'_> {
        let reactions = self.reactions.iter().map(|(emoji, people)| Reactions {
            emoji: emoji.as_str().into(),
            names: people.iter().map(|one| one.name.as_str().into()).collect(),
            is_yours: people.iter().any(|one| one.is(person)),
        });
        Said {
            number: self.number,
            person: self.author.id,
            name: self.author.name.as_str().into(),
            text: self.text.as_str().into(),
            time: self.time,
            is_you: self.author.is(person),
            reply_to: self.reply_to,
            has_changed: self.has_changed,
            is_gone: false,
            reactions: reactions.collect(),
            image: if with_image {
                self.image.as_slice().into()
            } else {
                Cow::default()
            },
            has_image: self.has_image,
            answer: None,
        }
    }

    /// Returns whether that changes something.
    pub fn react(&mut self, person: &Author, emoji: &str, is_on: bool) -> bool {
        if !is_emoji(emoji) {
            return false;
        }
        let all = &mut self.reactions;
        match all.iter().position(|(one, _)| one == emoji) {
            Some(place) => {
                let people = &mut all[place].1;
                people.retain(|one| !one.is(person));
                if is_on {
                    people.push(person.clone());
                } else if people.is_empty() {
                    all.remove(place);
                }
            }
            None if is_on && all.len() < MOST_REACTIONS => {
                all.push((emoji.to_owned(), vec![person.clone()]));
            }
            None => return false,
        }
        true
    }
}

/// What people see of a message that was deleted.
pub fn gone(number: u64) -> Said<'static> {
    Said {
        number,
        person: 0,
        name: Cow::default(),
        text: Cow::default(),
        time: 0,
        is_you: false,
        reply_to: 0,
        has_changed: false,
        is_gone: true,
        reactions: Vec::new(),
        image: Cow::default(),
        has_image: false,
        answer: None,
    }
}

/// Splits what was written before into messages that aren't too large: images go one by one.
pub fn in_parts<'a>(all: impl Iterator<Item = Said<'a>>, mut tell: impl FnMut(Vec<Said<'a>>)) {
    let mut part = Vec::new();
    for said in all {
        let is_large = !said.image.is_empty();
        part.push(said);
        if is_large {
            tell(std::mem::take(&mut part));
        }
    }
    if !part.is_empty() {
        tell(part);
    }
}

/// Returns the text without what doesn't belong there. None if there is nothing to send. Fails with
/// what to tell the person.
pub fn clean(message: &Message) -> Result<Option<String>, &'static str> {
    let text = message.text.replace("\r\n", "\n");
    let is_fine = |letter: &char| !letter.is_control() || "\n\t".contains(*letter);
    let text: String = text.trim().chars().filter(is_fine).collect();
    let image = message.image;
    if text.chars().count() > LONGEST {
        Err("This message is too long. The limit is 4000 characters")
    } else if image.len() > LARGEST_IMAGE {
        Err("This image is too large. The limit is 1 MiB")
    } else if !image.is_empty() && !is_image(image) {
        Err("Only PNG, JPEG and WebP images work in the chat")
    } else {
        Ok(Some(text).filter(|text| !text.is_empty() || !image.is_empty()))
    }
}

impl<Given> Written<Given> {
    /// Adds a message, or changes one of theirs. Returns its number, and whether it is new.
    pub fn write(
        &mut self,
        person: &Author,
        text: String,
        message: &Message,
    ) -> Option<(u64, bool)> {
        if message.changes == 0 {
            let number = self.add(Entry {
                text,
                image: message.image.into(),
                has_image: !message.image.is_empty(),
                ..Entry::new(person.clone(), message.reply_to, None)
            });
            return Some((number, true));
        }
        let old = self.find(message.changes)?;
        if !old.author.is(person) {
            return None;
        }
        old.has_changed |= old.text != text;
        old.text = text;
        Some((message.changes, false))
    }

    /// Whether they may delete it. People can do that with their own, and the owner with any.
    pub fn may_remove(&self, person: &Author, number: u64) -> bool {
        let entry = self.get(number);
        entry.is_some_and(|entry| person.is_owner || entry.author.is(person))
    }

    /// Puts back what was written before, in its old order.
    pub fn restore(&mut self, entry: Entry<Given>) {
        self.next = self.next.max(entry.number);
        self.messages.push_back(entry);
        self.save_space();
    }

    /// Returns its number.
    pub fn add(&mut self, mut entry: Entry<Given>) -> u64 {
        self.next += 1;
        entry.number = self.next;
        self.messages.push_back(entry);
        self.save_space();
        self.next
    }

    pub fn remove(&mut self, number: u64) -> Option<Entry<Given>> {
        let place = self.messages.iter().position(|one| one.number == number)?;
        self.messages.remove(place)
    }

    pub fn messages(&self) -> impl Iterator<Item = &Entry<Given>> {
        self.messages.iter()
    }

    pub fn get(&self, number: u64) -> Option<&Entry<Given>> {
        self.messages.iter().find(|one| one.number == number)
    }

    pub fn find(&mut self, number: u64) -> Option<&mut Entry<Given>> {
        self.messages.iter_mut().find(|one| one.number == number)
    }

    /// Returns whether that is news.
    pub fn stop_typing(&mut self, id: u64) -> bool {
        let before = self.typing.len();
        self.typing.retain(|(person, _)| *person != id);
        self.typing.len() < before
    }

    /// Notes that someone is writing. Returns whether that is news.
    pub fn types(&mut self, id: u64) -> bool {
        let was_known = self.stop_typing(id);
        self.typing.push((id, Instant::now()));
        !was_known
    }

    /// Forgets those who have stopped writing or are gone. Returns whether there were some.
    pub fn update_typing(&mut self, is_here: impl Fn(u64) -> bool) -> bool {
        let before = self.typing.len();
        self.typing
            .retain(|(person, since)| since.elapsed() < WRITES && is_here(*person));
        self.typing.len() < before
    }

    /// The others who are writing.
    pub fn typing(&self, id: u64) -> Vec<u64> {
        let others = self.typing.iter().map(|(person, _)| *person);
        others.filter(|person| *person != id).collect()
    }

    /// Forgets the oldest messages and images once there are too many.
    fn save_space(&mut self) {
        while self.messages.len() > MOST {
            self.messages.pop_front();
        }
        let mut all: usize = self.messages.iter().map(|one| one.image.len()).sum();
        for one in &mut self.messages {
            if all <= ALL_IMAGES {
                break;
            }
            all -= std::mem::take(&mut one.image).len();
        }
    }
}

/// Only what browsers show without running anything.
fn is_image(bytes: &[u8]) -> bool {
    bytes.starts_with(b"\x89PNG\r\n\x1a\n")
        || bytes.starts_with(b"\xff\xd8\xff")
        || (bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP"))
}

/// Whether it can be one. It must not be a way to write without the limits for that.
fn is_emoji(text: &str) -> bool {
    let has_words = text.chars().any(|c| c.is_alphabetic() || c.is_control());
    !text.is_empty() && !text.is_ascii() && text.chars().count() <= LONGEST_REACTION && !has_words
}

/// Keeps people from writing too much at once.
pub struct Pace(Instant);

impl Default for Pace {
    fn default() -> Self {
        Self(Instant::now())
    }
}

impl Pace {
    pub fn allows(&mut self, now: Instant) -> bool {
        let next = self.0.max(now) + PAUSE;
        let is_fine = next <= now + PAUSE * BURST;
        if is_fine {
            self.0 = next;
        }
        is_fine
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nobody_can_write_without_end() {
        let mut pace = Pace::default();
        let now = Instant::now();
        let allowed = (0..100).filter(|_| pace.allows(now)).count();
        assert_eq!(allowed, BURST as usize);
        assert!(!pace.allows(now + PAUSE / 2));
        assert!(pace.allows(now + PAUSE * 2));
        let mut written = Written::<()>::default();
        for _ in 0..=MOST {
            written.add(Entry::new(Author::new(1, "Ana"), 0, None));
        }
        assert_eq!(written.messages.len(), MOST);
        written.find(2).unwrap().image = vec![0; ALL_IMAGES + 1];
        written.save_space();
        assert!(written.get(2).unwrap().image.is_empty());
    }

    #[test]
    fn reactions_are_emoji() {
        for wrong in ["", "ok", "a\u{1f44d}"] {
            assert!(!is_emoji(wrong), "{wrong}");
        }
        assert!(is_emoji("\u{2764}\u{fe0f}"));
    }
}
