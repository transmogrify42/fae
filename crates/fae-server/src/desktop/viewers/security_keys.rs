//! People's security keys, for apps in the desktop.

use super::{List, Viewers};
use fae_protocol::{KeyAction, KeyAnswer, KeyCall, SecurityKey, ToClient, ctaphid};
use serde_json::json;
use std::collections::{HashMap, HashSet};
use tokio::sync::{oneshot, watch};

/// The most that one person can offer.
const MOST: usize = 4;

/// The fields are those of [`KeyAnswer`].
#[derive(Debug, Clone, PartialEq)]
pub struct Reply {
    pub code: u8,
    pub data: Vec<u8>,
}

#[derive(Default)]
pub(super) struct Keys {
    /// Someone may have others now.
    pub changed: watch::Sender<()>,
}

/// Of one person.
#[derive(Default)]
pub struct OwnKeys {
    may_offer: bool,
    keys: Vec<SecurityKey>,
    /// Those who wait for an answer, by their sessions.
    waiting: HashMap<u32, oneshot::Sender<Reply>>,
    /// For the audit log.
    used_by: HashSet<String>,
}

impl OwnKeys {
    pub fn set_may_offer(&mut self, may: bool) {
        // Whoever waits for an answer gets none.
        *self = Self {
            may_offer: may,
            ..Self::default()
        };
    }
}

impl Viewers {
    /// What this returns changes with the keys.
    pub fn watch_keys(&self) -> watch::Receiver<()> {
        self.list().keys.changed.subscribe()
    }

    /// Everyone's, with whose they are.
    pub fn keys(&self) -> Vec<(u64, SecurityKey)> {
        let list = self.list();
        let viewers = list.viewers.iter();
        let keys = viewers.flat_map(|viewer| {
            let keys = viewer.member.keys.keys.iter();
            keys.map(|key| (viewer.id, *key))
        });
        keys.collect()
    }

    /// The answer never comes if the person leaves, and only commands get one.
    pub fn call_key(&self, person: u64, call: &KeyCall) -> oneshot::Receiver<Reply> {
        let (reply, replied) = oneshot::channel();
        let mut list = self.list();
        let viewer = list.find_mut(person);
        let Some(viewer) = viewer.filter(|viewer| viewer.member.keys.may_offer) else {
            return replied;
        };
        viewer.tell(&ToClient::KeyCall(*call));
        let keys = &mut viewer.member.keys;
        match call.action {
            KeyAction::Command {
                app, code, data, ..
            } => {
                keys.waiting.insert(call.session, reply);
                if !ctaphid::is_harmless(code, data) && keys.used_by.insert(app.to_owned()) {
                    self.note(viewer, "asked for a security key", json!({ "app": app }));
                }
            }
            KeyAction::Cancel => {}
            KeyAction::End => {
                keys.waiting.remove(&call.session);
            }
        }
        replied
    }

    pub fn set_keys(&self, id: u64, mut all: Vec<SecurityKey>) {
        let mut list = self.list();
        let List { viewers, keys, .. } = &mut *list;
        let viewer = viewers.iter_mut().find(|viewer| viewer.id == id);
        let Some(viewer) = viewer.filter(|viewer| viewer.member.keys.may_offer) else {
            return;
        };
        all.truncate(MOST);
        viewer.member.keys.keys = all;
        keys.changed.send_replace(());
    }

    pub fn key_answered(&self, id: u64, answer: &KeyAnswer) {
        let mut list = self.list();
        let viewer = list.find_mut(id);
        let waits = viewer.and_then(|viewer| viewer.member.keys.waiting.remove(&answer.session));
        if let Some(waits) = waits {
            // The app may have gone.
            let _ = waits.send(Reply {
                code: answer.code,
                data: answer.data.to_vec(),
            });
        }
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::super::tests::nobody;
    use super::*;
    use crate::desktop::client::Client;
    use crate::desktop::keys::Grant;

    #[test]
    fn only_the_owner_offers_keys_and_only_while_they_are_there() {
        let viewers = nobody();
        let (owner, mut to_owner) = viewers.join(Grant::owner(), Client::default(), None);
        let guest = Grant::guest("Bo", fae_protocol::Access::Control).unwrap();
        let (guest, mut to_guest) = viewers.join(guest, Client::default(), None);
        let wants = ToClient::WantKeys(true).to_bytes();
        assert!(std::iter::from_fn(|| to_owner.try_recv().ok()).any(|told| *told == *wants));
        assert!(std::iter::from_fn(|| to_guest.try_recv().ok()).all(|told| *told != *wants));

        let key = SecurityKey {
            number: 2,
            abilities: ctaphid::CBOR,
        };
        viewers.set_keys(guest.id, vec![key]);
        assert!(viewers.keys().is_empty());
        viewers.set_keys(owner.id, vec![key; MOST + 1]);
        assert_eq!(viewers.keys(), vec![(owner.id, key); MOST]);

        let call = KeyCall {
            session: 7,
            action: KeyAction::Command {
                key: 2,
                app: "Browser",
                code: ctaphid::CBOR_COMMAND,
                data: &[2],
            },
        };
        let answer = KeyAnswer {
            session: 7,
            code: ctaphid::CBOR_COMMAND,
            data: &[0],
        };
        let mut replied = viewers.call_key(owner.id, &call);
        viewers.key_answered(guest.id, &answer);
        assert!(replied.try_recv().is_err());
        viewers.key_answered(owner.id, &answer);
        assert_eq!(replied.try_recv().unwrap().data, [0]);

        let mut replied = viewers.call_key(owner.id, &call);
        drop(owner);
        assert_eq!(
            replied.try_recv(),
            Err(oneshot::error::TryRecvError::Closed)
        );
        assert!(viewers.keys().is_empty());
    }
}
