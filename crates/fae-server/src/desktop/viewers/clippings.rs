//! Whose history something belongs to that was copied or pasted here, and what each may do with one.
//!
//! What is copied belongs to whoever typed or clicked last, and only if they may copy it out. The
//! others also get it on their clipboard, but it isn't theirs, so it isn't in their history.

use super::{Viewer, Viewers};
use crate::desktop::clippings::{self, Collector, CopiedFrom, message};
use crate::desktop::policies::{Action, Keeping, Subject, What};
use fae_protocol::{Access, Clipping, Kind, Rules, Settings, Told};
use serde_json::json;
use std::time::Instant;

/// How a client takes part in this.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Collects {
    /// It doesn't know about histories, so nobody could see what is in there.
    Nobody,
    TheDesktop,
    TheClient,
}

impl Viewers {
    /// Without this, nobody has a history here.
    pub fn keep_clippings(&self, history: Collector) {
        self.list().history = Some(history);
    }

    /// Someone's client knows about histories.
    pub fn starts_clippings(&self, id: u64, collects: bool) {
        let settings = clippings::settings();
        let mut list = self.list();
        let title = list.history.as_ref().map(|history| history.title.clone());
        let Some((viewer, title)) = list.find_mut(id).zip(title) else {
            return;
        };
        viewer.member.collects = if collects {
            Collects::TheClient
        } else {
            Collects::TheDesktop
        };
        let rules = self.rules(viewer, settings, title);
        viewer.tell_bytes(message(&Told::Rules { rules }, &[]));
    }

    /// Tells everyone what they may do now, after something about that has changed.
    pub fn tell_clipping_rules(&self) {
        let settings = clippings::settings();
        let list = self.list();
        let Some(history) = &list.history else { return };
        for viewer in list
            .viewers
            .iter()
            .filter(|viewer| viewer.knows_clippings())
        {
            let rules = self.rules(viewer, settings.clone(), history.title.clone());
            viewer.tell_bytes(message(&Told::Rules { rules }, &[]));
        }
    }

    /// None if they aren't there.
    pub fn clipping_rules(&self, id: u64) -> Option<Rules> {
        let settings = Settings::default();
        Some(self.rules(self.list().find(id)?, settings, String::new()))
    }

    fn rules(&self, viewer: &Viewer, settings: Settings, desktop: String) -> Rules {
        // It would stay empty for someone who can neither copy nor paste.
        let kinds = [Kind::Text, Kind::RichText, Kind::Image];
        let ways = [Action::CopyOut, Action::PasteIn];
        let is_useful = ways.into_iter().any(|way| {
            (kinds.into_iter()).any(|kind| self.may_use_clipboard(viewer, way, kind, 0).is_ok())
        });
        let may = |keeping| is_useful && self.may_keep(viewer, keeping);
        // What is on the server belongs to the account that this runs with.
        let is_owner = viewer.member.who.access == Access::Owner;
        Rules {
            sign_in: is_owner && may(Keeping::SignIn),
            certificate: is_owner && may(Keeping::Certificate),
            this_computer: may(Keeping::ThisComputer),
            settings,
            desktop,
        }
    }

    fn may_keep(&self, viewer: &Viewer, keeping: Keeping) -> bool {
        let subject = Subject::new(&viewer.member.who, viewer.member.client);
        let (action, what) = (Action::KeepClipboard, What::Kept(keeping));
        let verdict = self.policies.decide_about(&subject, action, 0, what);
        verdict.is_allowed
    }

    /// Whether the desktop that a clipping comes from lets them have it.
    pub fn may_have(&self, id: u64, clipping: &Clipping) -> bool {
        let list = self.list();
        let Some(viewer) = list.find(id) else {
            return false;
        };
        let subject = Subject::new(&viewer.member.who, viewer.member.client);
        let desktop = (clipping.display, &clipping.name[..]);
        clipping
            .kinds
            .iter()
            .all(|kind| (self.policies).may_copy_out_of(desktop, &subject, *kind, clipping.bytes))
    }

    /// The number and the name of this desktop, for the policies.
    pub fn this_desktop(&self) -> (u32, String) {
        let list = self.list();
        let desktop = list.history.as_ref().map(Collector::desktop);
        desktop.unwrap_or_default()
    }

    /// Adds what someone has copied to their history, or tells their client to do that.
    pub(super) fn remember_copied(
        &self,
        viewer: &Viewer,
        history: &Collector,
        number: u64,
        things: &[(Kind, Vec<u8>)],
        from: &CopiedFrom,
    ) {
        match viewer.member.collects {
            Collects::Nobody => {}
            Collects::TheClient => {
                viewer.tell_bytes(clippings::copied(number, history.source(from), from));
            }
            Collects::TheDesktop => {
                let is_owner = viewer.member.who.access == Access::Owner;
                if is_owner && self.may_keep(viewer, Keeping::SignIn) {
                    let gets = |kind| viewer.member.gets.contains(kind);
                    let things = things.iter().filter(|(kind, _)| gets(kind));
                    history.collect(things.cloned().collect(), Some(from));
                }
            }
        }
    }

    /// The same for what an app here has pasted from someone's own computer.
    pub fn remember_pasted(&self, id: u64, number: u64, things: &[(Kind, Vec<u8>)]) {
        let list = self.list();
        let Some((viewer, history)) = list.find(id).zip(list.history.as_ref()) else {
            return;
        };
        // It has been to their computer and back. If it was a secret, it still is.
        let was_copied_here = things
            .iter()
            .any(|thing| list.copied.things.contains(thing));
        let may_have = |(kind, data): &(Kind, Vec<u8>)| {
            let may = self.may_use_clipboard(viewer, Action::CopyOut, *kind, data.len());
            may.is_ok()
        };
        if was_copied_here || things.is_empty() || !things.iter().all(may_have) {
            return;
        }
        match viewer.member.collects {
            Collects::Nobody => {}
            Collects::TheClient => viewer.tell_bytes(message(&Told::Pasted { number }, &[])),
            Collects::TheDesktop => {
                let is_owner = viewer.member.who.access == Access::Owner;
                if is_owner && self.may_keep(viewer, Keeping::SignIn) {
                    history.collect(things.to_vec(), None);
                }
            }
        }
    }

    /// Whether they have typed or clicked since then. Otherwise it wasn't them who has pasted
    /// something, but a program that looks at everything on the clipboard.
    pub fn has_used_since(&self, id: u64, then: Instant) -> bool {
        let list = self.list();
        let used = list.find(id).and_then(|viewer| viewer.member.used);
        used.is_some_and(|used| used > then)
    }

    /// Whether anyone here has a client that shows the history.
    pub fn show_clippings(&self) -> bool {
        self.list().viewers.iter().any(Viewer::knows_clippings)
    }

    /// Tells the owner's clients that there is something new.
    pub fn clippings_changed(&self) {
        let list = self.list();
        for viewer in list
            .viewers
            .iter()
            .filter(|viewer| viewer.knows_clippings())
        {
            if viewer.member.who.access == Access::Owner {
                viewer.tell_bytes(message(&Told::Changed, &[]));
            }
        }
    }

    /// For the audit log. It never has what is in the history.
    pub fn note_clippings(&self, id: u64, what: &str) {
        if let Some(viewer) = self.list().find(id) {
            self.note(viewer, "clipboard history", json!({ "change": what }));
        }
    }
}

impl Viewer {
    fn knows_clippings(&self) -> bool {
        self.member.collects != Collects::Nobody
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::nobody_with;
    use super::*;
    use crate::desktop::client::Client;
    use crate::desktop::keys::Grant;
    use crate::desktop::policies::Policies;
    use fae_protocol::{ToClient, receive};
    use std::sync::Arc;
    use tokio::sync::mpsc;

    async fn told(messages: &mut mpsc::Receiver<Arc<[u8]>>) -> Vec<Told> {
        let mut all = Vec::new();
        while let Ok(message) = messages.try_recv() {
            let message = receive(&mut &message[..]).await.unwrap().unwrap();
            if let ToClient::Clippings(what) = message.to_client().unwrap().unwrap() {
                all.push(what.read().unwrap());
            }
        }
        all
    }

    #[tokio::test]
    async fn only_whoever_has_copied_something_hears_that() {
        let text = "permit (principal, action, resource);";
        let viewers = nobody_with(super::super::tests::policies("whose", text));
        let history = Collector::start(viewers.clone(), "wing".into(), 1, None).unwrap();
        viewers.keep_clippings(history);
        let guest = |name| {
            let grant = Grant::guest(name, Access::Control).unwrap();
            viewers.join(grant, Client::default(), None)
        };
        let ((ana, mut to_ana), (ben, mut to_ben)) = (guest("Ana"), guest("Ben"));
        let from = CopiedFrom::default();
        let copy = |text: &str| {
            let things = vec![(Kind::Text, text.into())];
            viewers.copy_out(things, None, Some(&from));
        };
        // Someone with an older client doesn't hear of any of this.
        viewers.types(ana.id);
        copy("early");
        assert_eq!(told(&mut to_ana).await, []);

        viewers.starts_clippings(ana.id, true);
        viewers.starts_clippings(ben.id, true);
        let rules = told(&mut to_ana).await;
        assert!(matches!(&rules[..], [Told::Rules { rules }]
            if rules.this_computer && !rules.on_server() && rules.desktop == "wing"));
        told(&mut to_ben).await;

        copy("hers");
        assert!(matches!(
            &told(&mut to_ana).await[..],
            [Told::Copied { number: 2, .. }]
        ));
        assert_eq!(told(&mut to_ben).await, []);
        // A secret is in no history, and stays out of it when it comes back.
        viewers.copy_out(vec![(Kind::Text, b"pw".to_vec())], None, None);
        viewers.remember_pasted(ana.id, 1, &[(Kind::Text, b"pw".to_vec())]);
        assert_eq!(told(&mut to_ana).await, []);
        viewers.remember_pasted(ana.id, 2, &[(Kind::Text, b"from home".to_vec())]);
        assert_eq!(told(&mut to_ana).await, [Told::Pasted { number: 2 }]);
        assert_eq!(told(&mut to_ben).await, []);
        let clipping = Clipping {
            kinds: vec![Kind::Text],
            ..Clipping::default()
        };
        assert!(viewers.may_have(ben.id, &clipping));
    }

    #[tokio::test]
    async fn guests_keep_nothing_on_the_server() {
        let viewers = nobody_with(Policies::standard());
        let guest = Grant::guest("Ana", Access::Control).unwrap();
        let (ana, _to_ana) = viewers.join(guest, Client::default(), None);
        let (owner, _to_owner) = viewers.join(Grant::owner(), Client::default(), None);
        assert!(!viewers.clipping_rules(ana.id).unwrap().on_server());
        assert!(viewers.clipping_rules(owner.id).unwrap().sign_in);
        let clipping = Clipping {
            kinds: vec![Kind::Text],
            ..Clipping::default()
        };
        assert!(viewers.may_have(owner.id, &clipping) && !viewers.may_have(ana.id, &clipping));
    }
}
