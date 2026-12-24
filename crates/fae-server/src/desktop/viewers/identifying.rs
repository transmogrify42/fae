//! People's smart cards, for apps in the desktop.

use super::{List, Viewers};
use fae_protocol::{CardAction, CardAnswer, CardCall, CardReader, ToClient};
use serde_json::json;
use std::collections::{HashMap, HashSet};
use tokio::sync::{oneshot, watch};

/// What PC/SC allows.
const MOST_READERS: usize = 16;
const LONGEST_NAME: usize = 127;
const LONGEST_ABOUT: usize = 33;

/// One of someone's readers. The fields are those of [`CardReader`].
#[derive(Debug, Clone, PartialEq)]
pub struct Reader {
    pub name: String,
    pub state: u32,
    pub about: Vec<u8>,
}

/// The fields are those of [`CardAnswer`].
#[derive(Debug, Clone, PartialEq)]
pub struct Answer {
    pub result: u32,
    pub protocol: u32,
    pub data: Vec<u8>,
}

#[derive(Default)]
pub(super) struct Cards {
    /// Whether an app has looked for some since the desktop started.
    are_wanted: bool,
    /// Something about the readers may be different.
    pub changed: watch::Sender<()>,
}

/// Of one person.
#[derive(Default)]
pub struct OwnCards {
    pub may_offer: bool,
    /// None until they have said.
    readers: Option<Vec<Reader>>,
    /// Those who wait for an answer about a card.
    waiting: HashMap<u32, oneshot::Sender<Answer>>,
    /// For the audit log.
    used_by: HashSet<String>,
}

impl OwnCards {
    pub fn set_may_offer(&mut self, may: bool) {
        if !may {
            // Whoever waits for an answer gets none.
            *self = Self::default();
        }
        self.may_offer = may;
    }
}

impl Cards {
    pub fn are_wanted(&self) -> bool {
        self.are_wanted
    }
}

impl Viewers {
    /// An app looks for cards. What this returns changes with the readers.
    pub fn want_cards(&self) -> watch::Receiver<()> {
        let mut list = self.list();
        if !std::mem::replace(&mut list.cards.are_wanted, true) {
            for viewer in &list.viewers {
                if viewer.member.cards.may_offer {
                    viewer.tell(&ToClient::WantCards(true));
                }
            }
        }
        list.cards.changed.subscribe()
    }

    /// Everyone's, and whether that is all of them.
    pub fn readers(&self) -> (Vec<Reader>, bool) {
        let list = self.list();
        let mut all: Vec<Reader> = Vec::new();
        let mut is_all = true;
        for viewer in &list.viewers {
            let cards = &viewer.member.cards;
            is_all &= cards.readers.is_some() || !cards.may_offer;
            for reader in cards.readers.iter().flatten() {
                if all.len() < MOST_READERS && all.iter().all(|one| one.name != reader.name) {
                    all.push(reader.clone());
                }
            }
        }
        (all, is_all)
    }

    /// Whose reader has this name.
    pub fn owner_of_reader(&self, name: &str) -> Option<u64> {
        let list = self.list();
        let mut viewers = list.viewers.iter();
        let owner = viewers.find(|viewer| {
            let mut readers = viewer.member.cards.readers.iter().flatten();
            readers.any(|reader| reader.name == name)
        });
        owner.map(|viewer| viewer.id)
    }

    /// The answer never comes if the person leaves.
    pub fn call_card(&self, person: u64, call: &CardCall) -> oneshot::Receiver<Answer> {
        let (answer, answered) = oneshot::channel();
        let mut list = self.list();
        let viewer = list.find_mut(person);
        let Some(viewer) = viewer.filter(|viewer| viewer.member.cards.may_offer) else {
            return answered;
        };
        viewer.member.cards.waiting.insert(call.card, answer);
        viewer.tell(&ToClient::CardCall(*call));
        if let CardAction::Connect { app, .. } = call.action
            && viewer.member.cards.used_by.insert(app.to_owned())
        {
            self.note(viewer, "asked for a smart card", json!({ "app": app }));
        }
        answered
    }

    pub fn set_readers(&self, id: u64, readers: &[CardReader]) {
        let mut list = self.list();
        let List { viewers, cards, .. } = &mut *list;
        let viewer = viewers.iter_mut().find(|viewer| viewer.id == id);
        let Some(viewer) = viewer.filter(|viewer| viewer.member.cards.may_offer) else {
            return;
        };
        let fits = |reader: &&CardReader| {
            let length = reader.name.len();
            let is_name = (1..=LONGEST_NAME).contains(&length) && !reader.name.contains('\0');
            is_name && reader.about.len() <= LONGEST_ABOUT
        };
        let readers = readers.iter().filter(fits).take(MOST_READERS);
        let readers = readers.map(|reader| Reader {
            name: reader.name.to_owned(),
            state: reader.state,
            about: reader.about.to_vec(),
        });
        viewer.member.cards.readers = Some(readers.collect());
        cards.changed.send_replace(());
    }

    pub fn card_answered(&self, id: u64, answer: &CardAnswer) {
        let mut list = self.list();
        let viewer = list.find_mut(id);
        let waits = viewer.and_then(|viewer| viewer.member.cards.waiting.remove(&answer.card));
        if let Some(waits) = waits {
            // The app may have gone.
            let _ = waits.send(Answer {
                result: answer.result,
                protocol: answer.protocol,
                data: answer.data.to_vec(),
            });
        }
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::super::tests::{join, nobody};
    use super::*;
    use crate::desktop::client::Client;
    use crate::desktop::keys::Grant;

    #[test]
    fn only_the_owner_offers_cards_and_only_while_they_are_there() {
        let viewers = nobody();
        let (owner, mut to_owner) = join(&viewers);
        let guest = Grant::guest("Bo", fae_protocol::Access::Control).unwrap();
        let (guest, mut to_guest) = viewers.join(guest, Client::default(), None);
        while to_owner.try_recv().is_ok() || to_guest.try_recv().is_ok() {}
        let changed = viewers.want_cards();
        let wants = ToClient::WantCards(true).to_bytes();
        assert_eq!(*to_owner.try_recv().unwrap(), *wants);
        assert!(to_guest.try_recv().is_err());
        assert_eq!(viewers.readers(), (vec![], false));

        let reader = CardReader {
            name: "Desk",
            state: 0x20,
            about: b";",
        };
        viewers.set_readers(guest.id, &[reader]);
        assert!(!changed.has_changed().unwrap() && viewers.owner_of_reader("Desk").is_none());
        viewers.set_readers(owner.id, &[reader]);
        assert!(changed.has_changed().unwrap());
        let (readers, is_all) = viewers.readers();
        assert!(is_all && readers[0].name == "Desk" && readers[0].about == b";");
        assert_eq!(viewers.owner_of_reader("Desk"), Some(owner.id));

        let call = CardCall {
            card: 7,
            action: CardAction::Begin,
        };
        assert!(viewers.call_card(guest.id, &call).try_recv().is_err());
        let mut answered = viewers.call_card(owner.id, &call);
        let answer = CardAnswer {
            card: 7,
            data: b"yes",
            ..CardAnswer::default()
        };
        viewers.card_answered(guest.id, &answer);
        assert!(answered.try_recv().is_err());
        viewers.card_answered(owner.id, &answer);
        assert_eq!(answered.try_recv().unwrap().data, b"yes");

        let mut answered = viewers.call_card(owner.id, &call);
        drop(owner);
        assert_eq!(
            answered.try_recv(),
            Err(oneshot::error::TryRecvError::Closed)
        );
        assert_eq!(viewers.readers(), (vec![], true));
    }
}
