//! What people write to each other. The apps in the desktop never see it, and it is gone when the
//! desktop ends.

use super::{Viewer, Viewers};
use crate::desktop::policies::Action;
use fae_protocol::link::Secret;
use fae_protocol::{Access, Chat, Said, ToClient};
use serde_json::json;
use std::collections::VecDeque;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// How many are kept for people who come later.
const MOST: usize = 500;

/// How many characters one can have.
const LONGEST: usize = 2000;

/// Someone can write this many at once, and then one more after each pause. Otherwise one person
/// could push out what the others have written.
const BURST: u32 = 8;
const PAUSE: Duration = Duration::from_millis(500);

/// Everything that was written lately.
#[derive(Default)]
pub(super) struct Written {
    messages: VecDeque<Message>,
    next: u64,
    /// Whether guests see what was written before they came.
    shows_earlier: bool,
}

struct Message {
    number: u64,
    /// Who wrote it.
    person: u64,
    token: Option<Secret>,
    is_from_owner: bool,
    name: String,
    text: String,
    /// In seconds since 1970.
    time: u64,
}

impl Message {
    /// For this person.
    fn for_viewer(&self, viewer: &Viewer) -> Said<'_> {
        let is_owner = viewer.member.who.access == Access::Owner;
        Said {
            number: self.number,
            person: self.person,
            name: self.name.as_str().into(),
            text: self.text.as_str().into(),
            time: self.time,
            is_you: viewer.is_same(self.person, self.token) || (is_owner && self.is_from_owner),
        }
    }
}

impl Written {
    pub fn rules(&self, viewer: &Viewer) -> ToClient<'static> {
        ToClient::Chat(Chat {
            is_allowed: viewer.member.may_chat,
            shows_earlier: self.shows_earlier,
        })
    }

    /// Gives someone who has just come what was written before, if they may see it.
    pub fn catch_up(&self, viewer: &Viewer) {
        let is_owner = viewer.member.who.access == Access::Owner;
        let sees_earlier = is_owner || self.shows_earlier;
        if viewer.member.may_chat && sees_earlier && !self.messages.is_empty() {
            let all = self.messages.iter().map(|one| one.for_viewer(viewer));
            viewer.tell(&ToClient::Said(all.collect()));
        }
    }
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

impl Viewers {
    /// Shows everyone who may chat what this person has written.
    pub fn say(&self, id: u64, text: &str) {
        let text = text.replace("\r\n", "\n");
        let is_fine = |letter: &char| !letter.is_control() || *letter == '\n';
        let text: String = text.trim().chars().filter(is_fine).collect();
        let length = text.chars().count();
        if length == 0 {
            return;
        }
        let mut list = self.list();
        let Some(viewer) = list.find_mut(id) else {
            return;
        };
        if !viewer.member.may_chat {
            if self.deny_action(viewer, Action::Chat) {
                let reason = "You don't have permission to chat in this desktop";
                viewer.tell(&ToClient::Blocked(reason));
            }
            return;
        }
        let problem = if length > LONGEST {
            Some("This message is too long. The limit is 2000 characters")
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
        self.note(viewer, "wrote in the chat", json!({ "characters": length }));
        let member = &viewer.member;
        let time = SystemTime::now().duration_since(UNIX_EPOCH);
        let mut message = Message {
            number: 0,
            person: id,
            token: member.token,
            is_from_owner: member.who.access == Access::Owner,
            name: member.who.name.clone(),
            text,
            time: time.unwrap_or_default().as_secs(),
        };
        let written = &mut list.written;
        written.next += 1;
        message.number = written.next;
        if written.messages.len() == MOST {
            written.messages.pop_front();
        }
        for viewer in list.viewers.iter().filter(|viewer| viewer.member.may_chat) {
            viewer.tell(&ToClient::Said(vec![message.for_viewer(viewer)]));
        }
        list.written.messages.push_back(message);
    }

    /// Decides whether guests who come later see what was written before. Only the owner may.
    pub fn show_earlier(&self, is_on: bool) {
        let mut list = self.list();
        list.written.shows_earlier = is_on;
        for viewer in &list.viewers {
            viewer.tell(&list.written.rules(viewer));
        }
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
                    format!("{who}: {}", one.text)
                }));
            }
        }
        texts
    }

    #[tokio::test]
    async fn earlier_messages_are_only_for_the_owner_unless_they_allow_it() {
        let viewers = nobody();
        let join = |who| viewers.join(who, Client::default(), None);
        let (ana, mut to_ana) = join(guest("Ana"));
        viewers.say(ana.id, " <b>one</b>\u{7} ");
        viewers.say(ana.id, " \n ");
        assert_eq!(read(&mut to_ana).await, ["you: <b>one</b>"]);
        let (_bo, mut to_bo) = join(guest("Bo"));
        let (_owner, mut to_owner) = join(Grant::owner());
        assert!(read(&mut to_bo).await.is_empty());
        assert_eq!(read(&mut to_owner).await, ["Ana: <b>one</b>"]);
        viewers.show_earlier(true);
        let (_cy, mut to_cy) = join(guest("Cy"));
        viewers.say(ana.id, "two");
        assert_eq!(read(&mut to_bo).await, ["Ana: two"]);
        assert_eq!(read(&mut to_cy).await, ["Ana: <b>one</b>", "Ana: two"]);
    }

    #[tokio::test]
    async fn nobody_can_write_without_end() {
        let mut pace = Pace::default();
        let now = Instant::now();
        assert_eq!(
            (0..100).filter(|_| pace.allows(now)).count(),
            BURST as usize
        );
        assert!(!pace.allows(now + PAUSE / 2));
        assert!(pace.allows(now + PAUSE * 2));
        let viewers = nobody();
        let (ana, mut to_ana) = viewers.join(guest("Ana"), Client::default(), None);
        viewers.say(ana.id, &"x".repeat(LONGEST + 1));
        assert!(read(&mut to_ana).await.is_empty());
    }
}
