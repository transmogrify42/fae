//! What people write to each other. The apps in the desktop never see it, and it is gone when the
//! desktop ends.

use super::agents::Given;
use super::{List, Viewer, Viewers};
use crate::desktop::policies::Action;
use fae_protocol::link::Secret;
use fae_protocol::{Access, Message, Reactions, Said, ToClient};
use serde_json::json;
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

/// How many different reactions a message can have, and how long one can be.
const MOST_REACTIONS: usize = 20;
const LONGEST_REACTION: usize = 16;

/// How long someone counts as writing after their client has said so.
const WRITES: Duration = Duration::from_secs(5);

/// Everything that was written lately.
#[derive(Default)]
pub(super) struct Written {
    messages: VecDeque<Entry>,
    next: u64,
    /// Who is writing now, and since when.
    typing: Vec<(u64, Instant)>,
}

/// Someone who has written something. They may be gone.
#[derive(Clone)]
pub(super) struct Author {
    pub id: u64,
    token: Option<Secret>,
    is_owner: bool,
    pub name: String,
}

impl Author {
    pub fn agent(id: u64, name: &str) -> Self {
        Self {
            id,
            token: None,
            is_owner: false,
            name: name.into(),
        }
    }

    pub fn of(viewer: &Viewer) -> Self {
        let member = &viewer.member;
        Self {
            id: viewer.id,
            token: member.token,
            is_owner: member.who.access == Access::Owner,
            name: member.who.name.clone(),
        }
    }

    /// Whether this is the same person, who can be here twice or have come back.
    pub fn is(&self, viewer: &Viewer) -> bool {
        let is_owner = viewer.member.who.access == Access::Owner;
        viewer.is_same(self.id, self.token) || (is_owner && self.is_owner)
    }
}

pub(super) struct Entry {
    pub number: u64,
    pub author: Author,
    pub text: String,
    /// In seconds since 1970.
    time: u64,
    pub reply_to: u64,
    has_changed: bool,
    pub image: Vec<u8>,
    has_image: bool,
    reactions: Vec<(String, Vec<Author>)>,
    /// None if a person wrote it.
    pub answer: Option<Given>,
}

impl Entry {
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

    /// For this person. Without the image, they know it already.
    fn for_viewer(&self, viewer: &Viewer, with_image: bool) -> Said<'_> {
        let reactions = self.reactions.iter().map(|(emoji, people)| Reactions {
            emoji: emoji.as_str().into(),
            names: people.iter().map(|one| one.name.as_str().into()).collect(),
            is_yours: people.iter().any(|one| one.is(viewer)),
        });
        Said {
            number: self.number,
            person: self.author.id,
            name: self.author.name.as_str().into(),
            text: self.text.as_str().into(),
            time: self.time,
            is_you: self.author.is(viewer),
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
            answer: self.answer.as_ref().map(|given| given.for_viewer(viewer)),
        }
    }
}

impl Written {
    /// Gives someone who has just come everything that was written.
    pub fn catch_up(&self, viewer: &Viewer) {
        if !viewer.member.may_chat {
            return;
        }
        let mut texts = Vec::new();
        for message in &self.messages {
            let is_large = !message.image.is_empty();
            texts.push(message.for_viewer(viewer, true));
            // Images go one by one, so that no message gets too large.
            if is_large {
                viewer.tell(&ToClient::Said(std::mem::take(&mut texts)));
            }
        }
        if !texts.is_empty() {
            viewer.tell(&ToClient::Said(texts));
        }
    }

    /// Returns its number.
    pub fn add(&mut self, mut entry: Entry) -> u64 {
        if self.messages.len() == MOST {
            self.messages.pop_front();
        }
        self.next += 1;
        entry.number = self.next;
        self.messages.push_back(entry);
        self.save_space();
        self.next
    }

    fn remove(&mut self, number: u64) -> Option<Entry> {
        let place = self.messages.iter().position(|one| one.number == number)?;
        self.messages.remove(place)
    }

    pub fn messages(&self) -> impl Iterator<Item = &Entry> {
        self.messages.iter()
    }

    pub fn get(&self, number: u64) -> Option<&Entry> {
        self.messages.iter().find(|one| one.number == number)
    }

    pub fn find(&mut self, number: u64) -> Option<&mut Entry> {
        self.messages.iter_mut().find(|one| one.number == number)
    }

    /// Returns whether that is news.
    fn stop_typing(&mut self, id: u64) -> bool {
        let before = self.typing.len();
        self.typing.retain(|(person, _)| *person != id);
        self.typing.len() < before
    }

    /// Forgets the oldest images once there are too many.
    fn save_space(&mut self) {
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
pub(super) struct Pace(Instant);

impl Default for Pace {
    fn default() -> Self {
        Self(Instant::now())
    }
}

impl Pace {
    fn allows(&mut self, now: Instant) -> bool {
        let next = self.0.max(now) + PAUSE;
        let is_fine = next <= now + PAUSE * BURST;
        if is_fine {
            self.0 = next;
        }
        is_fine
    }
}

impl List {
    /// Shows a message to everyone who sees it. If it isn't new, they have its image already.
    pub(super) fn show_message(&self, number: u64, is_new: bool) {
        let Some(message) = self
            .written
            .messages
            .iter()
            .find(|one| one.number == number)
        else {
            return;
        };
        let viewers = self.viewers.iter();
        for viewer in viewers.filter(|one| one.member.may_chat) {
            let said = message.for_viewer(viewer, is_new);
            viewer.tell(&ToClient::Said(vec![said]));
        }
    }

    fn show_typing(&self) {
        for viewer in self.viewers.iter().filter(|viewer| viewer.member.may_chat) {
            let others = self.written.typing.iter().map(|(person, _)| *person);
            let others = others.filter(|person| *person != viewer.id);
            viewer.tell(&ToClient::Typing(others.collect()));
        }
    }
}

impl Viewers {
    /// Shows everyone who may chat what this person has written.
    pub fn say(&self, id: u64, message: &Message) {
        let text = message.text.replace("\r\n", "\n");
        let is_fine = |letter: &char| !letter.is_control() || "\n\t".contains(*letter);
        let text: String = text.trim().chars().filter(is_fine).collect();
        let length = text.chars().count();
        let image = message.image;
        let mut list = self.list();
        let list = &mut *list;
        let Some(viewer) = list.viewers.iter_mut().find(|viewer| viewer.id == id) else {
            return;
        };
        if (length == 0 && image.is_empty()) || !self.may_chat(viewer) {
            return;
        }
        let problem = if length > LONGEST {
            Some("This message is too long. The limit is 4000 characters")
        } else if image.len() > LARGEST_IMAGE {
            Some("This image is too large. The limit is 1 MiB")
        } else if !image.is_empty() && !is_image(image) {
            Some("Only PNG, JPEG and WebP images work in the chat")
        } else if !viewer.member.pace.allows(Instant::now()) {
            Some("You are sending too many messages. Wait a moment")
        } else {
            None
        };
        if let Some(reason) = problem {
            viewer.tell(&ToClient::Blocked(reason));
            return;
        }
        // What it says is only for the people there.
        let what = json!({ "characters": length, "imageBytes": image.len() });
        self.note(viewer, "wrote in the chat", what);
        let written = &mut list.written;
        let is_new = message.changes == 0;
        let number = if is_new {
            written.add(Entry {
                text,
                image: image.into(),
                has_image: !image.is_empty(),
                ..Entry::new(Author::of(viewer), message.reply_to, None)
            })
        } else {
            let old = written.find(message.changes);
            let Some(old) = old.filter(|old| old.author.is(viewer)) else {
                return;
            };
            old.has_changed |= old.text != text;
            old.text = text;
            message.changes
        };
        let stopped = written.stop_typing(id);
        list.show_message(number, is_new);
        if stopped {
            list.show_typing();
        }
        if is_new {
            self.ask_agent(list, id, number);
        }
    }

    pub fn react(&self, id: u64, message: u64, emoji: &str, is_on: bool) {
        let mut list = self.list();
        let list = &mut *list;
        let Some(viewer) = list.viewers.iter_mut().find(|viewer| viewer.id == id) else {
            return;
        };
        if !is_emoji(emoji) || !self.may_chat(viewer) {
            return;
        }
        let Some(entry) = list.written.find(message) else {
            return;
        };
        let all = &mut entry.reactions;
        let place = all.iter().position(|(one, _)| one == emoji);
        match place {
            Some(place) => {
                let people = &mut all[place].1;
                people.retain(|one| !one.is(viewer));
                if is_on {
                    people.push(Author::of(viewer));
                } else if people.is_empty() {
                    all.remove(place);
                }
            }
            None if is_on && all.len() < MOST_REACTIONS => {
                all.push((emoji.to_owned(), vec![Author::of(viewer)]));
            }
            None => return,
        }
        list.show_message(message, false);
    }

    /// Deletes a message. People can do that with their own, and the owner with any.
    pub fn unsay(&self, id: u64, message: u64) {
        let mut list = self.list();
        let list = &mut *list;
        let Some(viewer) = list.viewers.iter().find(|viewer| viewer.id == id) else {
            return;
        };
        let is_owner = viewer.member.who.access == Access::Owner;
        let old = list.written.get(message);
        if !old.is_some_and(|old| is_owner || old.author.is(viewer)) {
            return;
        }
        list.stop_answer(message);
        let old = list.written.remove(message);
        let (Some(old), Some(viewer)) = (old, list.find(id)) else {
            return;
        };
        self.note(
            viewer,
            "deleted from the chat",
            json!({ "from": old.author.name }),
        );
        let gone = Said {
            number: message,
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
        };
        let gone = ToClient::Said(vec![gone]);
        for viewer in list.viewers.iter().filter(|viewer| viewer.member.may_chat) {
            viewer.tell(&gone);
        }
    }

    /// Shows the others that someone is writing.
    pub fn types_in_chat(&self, id: u64) {
        let mut list = self.list();
        let now = Instant::now();
        if !list.find(id).is_some_and(|viewer| viewer.member.may_chat) {
            return;
        }
        let was_known = list.written.stop_typing(id);
        list.written.typing.push((id, now));
        if !was_known {
            list.show_typing();
        }
    }

    /// Forgets those who have stopped writing. Call this from time to time.
    pub fn update_typing(&self) {
        let mut list = self.list();
        let before = list.written.typing.len();
        let list = &mut *list;
        let (typing, viewers) = (&mut list.written.typing, &list.viewers);
        typing.retain(|(person, since)| {
            since.elapsed() < WRITES && viewers.iter().any(|viewer| viewer.id == *person)
        });
        if typing.len() < before {
            list.show_typing();
        }
    }

    /// If not, this tells them once.
    fn may_chat(&self, viewer: &mut Viewer) -> bool {
        let may = viewer.member.may_chat;
        if !may && self.deny_action(viewer, Action::Chat) {
            let reason = "You don't have permission to chat in this desktop";
            viewer.tell(&ToClient::Blocked(reason));
        }
        may
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::nobody;
    use super::*;
    use crate::desktop::client::Client;
    use crate::desktop::keys::Grant;

    fn guest(name: &str) -> Grant {
        Grant::guest(name, Access::Watching).unwrap()
    }

    /// What someone reads, and whether they wrote it.
    async fn read(messages: &mut tokio::sync::mpsc::Receiver<std::sync::Arc<[u8]>>) -> Vec<String> {
        let mut texts = Vec::new();
        while let Ok(message) = messages.try_recv() {
            let message = fae_protocol::receive(&mut &*message)
                .await
                .unwrap()
                .unwrap();
            if let Ok(Some(ToClient::Said(all))) = message.to_client() {
                texts.extend(all.iter().map(|one| {
                    let who = if one.is_you { "you" } else { &one.name };
                    let mut text = format!("{who}: {}", one.text);
                    for reaction in &one.reactions {
                        text += &format!(" {}{}", reaction.emoji, reaction.names.len());
                    }
                    if one.is_gone { "gone".into() } else { text }
                }));
            }
        }
        texts
    }

    fn plain(text: &str) -> Message<'_> {
        Message {
            text,
            ..Message::default()
        }
    }

    #[tokio::test]
    async fn everyone_sees_what_was_written_also_before_they_came() {
        let viewers = nobody();
        let join = |who| viewers.join(who, Client::default(), None);
        let (ana, mut to_ana) = join(guest("Ana"));
        viewers.say(ana.id, &plain(" <b>one</b>\u{7} "));
        viewers.say(ana.id, &plain(" \n "));
        assert_eq!(read(&mut to_ana).await, ["you: <b>one</b>"]);
        let (bo, mut to_bo) = join(guest("Bo"));
        viewers.react(bo.id, 1, "\u{1f44d}", true);
        viewers.react(ana.id, 1, "\u{1f44d}", true);
        viewers.react(ana.id, 1, "\u{1f44d}", false);
        assert_eq!(
            read(&mut to_bo).await,
            [
                "Ana: <b>one</b>",
                "Ana: <b>one</b> \u{1f44d}1",
                "Ana: <b>one</b> \u{1f44d}2",
                "Ana: <b>one</b> \u{1f44d}1"
            ]
        );
    }

    #[tokio::test]
    async fn people_only_change_what_is_theirs() {
        let viewers = nobody();
        let join = |who| viewers.join(who, Client::default(), None);
        let (ana, _to_ana) = join(guest("Ana"));
        let (bo, mut to_bo) = join(guest("Bo"));
        let (owner, _to_owner) = join(Grant::owner());
        viewers.say(ana.id, &plain("one"));
        read(&mut to_bo).await;
        let change = Message {
            changes: 1,
            ..plain("two")
        };
        viewers.say(bo.id, &change);
        viewers.unsay(bo.id, 1);
        assert!(read(&mut to_bo).await.is_empty());
        viewers.say(ana.id, &change);
        assert_eq!(read(&mut to_bo).await, ["Ana: two"]);
        viewers.unsay(owner.id, 1);
        assert_eq!(read(&mut to_bo).await, ["gone"]);
        for wrong in ["", "ok", "a\u{1f44d}"] {
            assert!(!is_emoji(wrong), "{wrong}");
        }
        assert!(is_emoji("\u{2764}\u{fe0f}"));
    }

    #[tokio::test]
    async fn nobody_can_write_without_end() {
        let mut pace = Pace::default();
        let now = Instant::now();
        let allowed = (0..100).filter(|_| pace.allows(now)).count();
        assert_eq!(allowed, BURST as usize);
        assert!(!pace.allows(now + PAUSE / 2));
        assert!(pace.allows(now + PAUSE * 2));
        let viewers = nobody();
        let (ana, mut to_ana) = viewers.join(guest("Ana"), Client::default(), None);
        viewers.say(ana.id, &plain(&"x".repeat(LONGEST + 1)));
        let image = |image| Message {
            image,
            ..plain("look")
        };
        viewers.say(ana.id, &image(b"<svg onload='alert(1)'>"));
        assert!(read(&mut to_ana).await.is_empty());
        viewers.say(ana.id, &image(b"\xff\xd8\xff"));
        assert_eq!(read(&mut to_ana).await, ["you: look"]);
        let mut list = viewers.list();
        let entry = list.written.find(1).unwrap();
        entry.image = vec![0; ALL_IMAGES + 1];
        list.written.save_space();
        assert!(list.written.messages[0].image.is_empty());
    }
}
