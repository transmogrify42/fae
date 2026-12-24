//! What people write to each other in a desktop. The apps there never see it, and it is gone when the
//! desktop ends.

use super::agents::Given;
use super::{List, Viewer, Viewers};
use crate::chat::{self, Author, clean, gone};
use crate::desktop::policies::Action;
use fae_protocol::{Access, Message, Said, ToClient};
use serde_json::json;
use std::time::Instant;

pub(super) type Written = chat::Written<Given>;
pub(super) type Entry = chat::Entry<Given>;

pub(super) fn author_of(viewer: &Viewer) -> Author {
    let member = &viewer.member;
    Author {
        token: member.token,
        is_owner: member.who.access == Access::Owner,
        ..Author::new(viewer.id, &member.who.name)
    }
}

/// Without the image, they know the message already.
fn said_to<'a>(entry: &'a Entry, viewer: &Viewer, with_image: bool) -> Said<'a> {
    Said {
        answer: entry.answer.as_ref().map(|given| given.for_viewer(viewer)),
        ..entry.for_person(&author_of(viewer), with_image)
    }
}

/// Gives someone who has just come everything that was written.
pub(super) fn catch_up(written: &Written, viewer: &Viewer) {
    if viewer.member.may_chat {
        let all = written.messages().map(|entry| said_to(entry, viewer, true));
        chat::in_parts(all, |part| viewer.tell(&ToClient::Said(part)));
    }
}

impl List {
    /// Shows a message to everyone who sees it. If it isn't new, they have its image already.
    pub(super) fn show_message(&self, number: u64, is_new: bool) {
        let Some(message) = self.written.get(number) else {
            return;
        };
        let viewers = self.viewers.iter();
        for viewer in viewers.filter(|one| one.member.may_chat) {
            viewer.tell(&ToClient::Said(vec![said_to(message, viewer, is_new)]));
        }
    }

    fn show_typing(&self) {
        for viewer in self.viewers.iter().filter(|viewer| viewer.member.may_chat) {
            viewer.tell(&ToClient::Typing(self.written.typing(viewer.id)));
        }
    }
}

impl Viewers {
    /// Shows everyone who may chat what this person has written.
    pub fn say(&self, id: u64, message: &Message) {
        let mut list = self.list();
        let list = &mut *list;
        let Some(viewer) = list.viewers.iter_mut().find(|viewer| viewer.id == id) else {
            return;
        };
        let text = clean(message);
        if text == Ok(None) || !self.may_chat(viewer) {
            return;
        }
        let text = match text {
            Ok(text) if viewer.member.pace.allows(Instant::now()) => text.unwrap_or_default(),
            Ok(_) => return viewer.tell(&ToClient::Blocked(chat::TOO_MANY)),
            Err(reason) => return viewer.tell(&ToClient::Blocked(reason)),
        };
        // What it says is only for the people there.
        let length = text.chars().count();
        let what = json!({ "characters": length, "imageBytes": message.image.len() });
        self.note(viewer, "wrote in the chat", what);
        let author = author_of(viewer);
        let Some((number, is_new)) = list.written.write(&author, text, message) else {
            return;
        };
        let stopped = list.written.stop_typing(id);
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
        if !self.may_chat(viewer) {
            return;
        }
        let entry = list.written.find(message);
        if entry.is_some_and(|entry| entry.react(&author_of(viewer), emoji, is_on)) {
            list.show_message(message, false);
        }
    }

    /// Deletes a message.
    pub fn unsay(&self, id: u64, message: u64) {
        let mut list = self.list();
        let list = &mut *list;
        let author = list.find(id).map(author_of);
        if !author.is_some_and(|author| list.written.may_remove(&author, message)) {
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
        let gone = ToClient::Said(vec![gone(message)]);
        for viewer in list.viewers.iter().filter(|viewer| viewer.member.may_chat) {
            viewer.tell(&gone);
        }
    }

    /// Shows the others that someone is writing.
    pub fn types_in_chat(&self, id: u64) {
        let mut list = self.list();
        let may = |viewer: &Viewer| viewer.member.may_chat;
        if list.find(id).is_some_and(may) && list.written.types(id) {
            list.show_typing();
        }
    }

    /// Forgets those who have stopped writing. Call this from time to time.
    pub fn update_typing(&self) {
        let mut list = self.list();
        let List {
            written, viewers, ..
        } = &mut *list;
        if written.update_typing(|person| viewers.iter().any(|viewer| viewer.id == person)) {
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
    }

    #[tokio::test]
    async fn wrong_messages_go_nowhere() {
        let viewers = nobody();
        let (ana, mut to_ana) = viewers.join(guest("Ana"), Client::default(), None);
        viewers.say(ana.id, &plain(&"x".repeat(5000)));
        let image = |image| Message {
            image,
            ..plain("look")
        };
        viewers.say(ana.id, &image(b"<svg onload='alert(1)'>"));
        assert!(read(&mut to_ana).await.is_empty());
        viewers.say(ana.id, &image(b"\xff\xd8\xff"));
        assert_eq!(read(&mut to_ana).await, ["you: look"]);
    }
}
