//! Who everyone is to the others, and what each of them may do.

use super::{List, Viewer, Viewers};
use crate::desktop::keys::Grant;
use crate::desktop::policies::{Action, Subject, role};
use crate::desktop::strangers::Origin;
use fae_protocol::link::Secret;
use fae_protocol::{Access, LARGEST_TEXT, Person, ToClient};
use serde_json::{Value, json};
use std::borrow::Cow;
use std::collections::HashSet;
use std::sync::Arc;

/// Why a client that can't block it has to stay away.
const CAPTURED: &str =
    "This desktop blocks screen capture. To connect, use the Fae client on Windows";

const TOO_LARGE: &str = "This text is too large to copy. The limit is 1 MiB";

const NO_LONGER: &str = "You no longer have permission to use this desktop";

/// Someone who is connected.
pub(super) struct Member {
    pub who: Grant,
    /// Where they come from. None if they come through the desktop's own folder.
    pub origin: Option<Origin>,
    /// What they came with, or can come back with. The same person can use it twice.
    pub token: Option<Secret>,
    /// Whether the policies let them have control, if the owner does.
    pub may_control: bool,
    pub may_draw: bool,
    pub may_capture: bool,
    /// Whether their client says that it can block capturing its window.
    pub blocks_capture: bool,
    /// Whether they ask the owner for control.
    pub asks: bool,
    /// What they tried and may not do. Each is only written down once, until that changes.
    pub denied: HashSet<Action>,
}

impl Member {
    pub fn new(
        who: Grant,
        origin: Option<Origin>,
        token: Option<Secret>,
        blocks_capture: bool,
    ) -> Self {
        Self {
            who,
            origin,
            token,
            may_control: false,
            may_draw: false,
            may_capture: false,
            blocks_capture,
            asks: false,
            denied: HashSet::new(),
        }
    }

    /// What they can really do.
    fn access(&self) -> Access {
        match self.who.access {
            Access::Control if !self.may_control => Access::Watching,
            access => access,
        }
    }

    /// For the audit log.
    fn about(&self) -> Value {
        json!({
            "person": self.who.name,
            "role": role(self.who.access),
            "address": self.origin.map(|origin| origin.to_string()),
        })
    }
}

/// Adds more to a JSON object.
fn with(mut about: Value, more: Value) -> Value {
    if let (Value::Object(about), Value::Object(more)) = (&mut about, more) {
        about.extend(more);
    }
    about
}

/// Without a policy to name, nothing allows it.
fn denied(action: Action, why: &[String]) -> Value {
    json!({ "action": action.name(), "policies": why })
}

impl Viewer {
    /// Whether this is the one with that number, or came with the same token.
    fn is_same(&self, id: u64, token: Option<Secret>) -> bool {
        self.id == id || (token.is_some() && self.member.token == token)
    }

    pub(super) fn tell(&self, message: &ToClient) {
        // Someone who is stuck gets removed when there is something to show.
        let _ = self.messages.try_send(message.to_bytes().into());
    }
}

impl List {
    fn people(&self, you: Option<u64>) -> Vec<Person<'_>> {
        let people = self.viewers.iter().map(|viewer| Person {
            number: viewer.id,
            name: viewer.member.who.name.as_str().into(),
            access: viewer.member.access(),
            is_you: you == Some(viewer.id),
            asks_for_control: viewer.member.asks,
            // Of guests, there is only the name that the owner gave them.
            picture: match viewer.member.who.access {
                Access::Owner => self.portrait.as_slice().into(),
                _ => Cow::default(),
            },
        });
        people.collect()
    }

    fn stop_asking(&mut self, id: u64, token: Option<Secret>) {
        for viewer in self.viewers.iter_mut().filter(|v| v.is_same(id, token)) {
            viewer.member.asks = false;
        }
    }

    pub(super) fn has_owner(&self) -> bool {
        let mut viewers = self.viewers.iter();
        viewers.any(|viewer| viewer.member.who.access == Access::Owner)
    }

    /// Tells everyone who is connected now.
    pub(super) fn announce(&mut self) {
        for viewer in &self.viewers {
            viewer.tell(&ToClient::People(self.people(Some(viewer.id))));
        }
        self.offer_fit();
    }
}

impl Viewers {
    pub fn set_portrait(&self, picture: Vec<u8>) {
        let mut list = self.list();
        list.portrait = picture;
        list.announce();
    }

    /// Everyone who is connected, as a message.
    pub fn people(&self) -> Vec<u8> {
        ToClient::People(self.list().people(None)).to_bytes()
    }

    /// Fails with a reason for someone who may not connect.
    pub fn may_join(
        &self,
        who: &Grant,
        origin: Option<Origin>,
        blocks_capture: bool,
    ) -> Result<(), String> {
        let subject = Subject::new(who, origin);
        let needed = [
            (
                Action::Join,
                "You don't have permission to use this desktop",
            ),
            (Action::CaptureScreen, CAPTURED),
        ];
        for (action, reason) in needed {
            if action == Action::CaptureScreen && blocks_capture {
                continue;
            }
            let verdict = self.policies.decide(&subject, action, 0);
            if !verdict.is_allowed {
                let about = Member::new(who.clone(), origin, None, blocks_capture).about();
                let why = denied(action, &verdict.because);
                self.audit.write("denied", with(about, why));
                return Err(reason.into());
            }
        }
        Ok(())
    }

    /// Whether other programs may capture this person's window.
    pub(super) fn may_capture(&self, member: &Member) -> bool {
        let subject = Subject::new(&member.who, member.origin);
        let verdict = self.policies.decide(&subject, Action::CaptureScreen, 0);
        verdict.is_allowed
    }

    /// Writes down that a stranger couldn't get in.
    pub fn refused(&self, origin: Origin, reason: &str) {
        let about = json!({ "address": origin.to_string(), "reason": reason });
        self.audit.write("refused", about);
    }

    pub(super) fn has_joined(&self, member: &Member) {
        self.audit.write("joined", member.about());
    }

    pub(super) fn has_left(&self, member: &Member) {
        self.audit.write("left", member.about());
    }

    /// Looks whether the policies have changed, and applies them.
    pub fn update_policies(&self) {
        if self.policies.update() {
            self.audit.write("policies changed", json!({}));
            self.apply_policies();
        }
    }

    /// Asks the policies again what each may do, after something has changed. Returns whether that
    /// changed what anyone sees, and then everyone knows.
    pub fn apply_policies(&self) -> bool {
        let mut list = self.list();
        let mut has_changed = false;
        let mut sent_away = Vec::new();
        for viewer in &mut list.viewers {
            let member = &mut viewer.member;
            let subject = Subject::new(&member.who, member.origin);
            let may = |action| self.policies.decide(&subject, action, 0).is_allowed;
            if !may(Action::Join) {
                sent_away.push((viewer.id, NO_LONGER));
                continue;
            }
            let may_capture = may(Action::CaptureScreen);
            if !may_capture && !member.blocks_capture {
                sent_away.push((viewer.id, CAPTURED));
                continue;
            }
            let could_capture = std::mem::replace(&mut member.may_capture, may_capture);
            let may_control = may(Action::Control);
            member.may_draw = may(Action::Draw);
            member.denied.clear();
            has_changed |= std::mem::replace(&mut member.may_control, may_control) != may_control;
            if could_capture != may_capture {
                viewer.tell(&ToClient::BlockCapture(!may_capture));
            }
        }
        for (id, reason) in sent_away {
            let Some(place) = list.viewers.iter().position(|viewer| viewer.id == id) else {
                continue;
            };
            let viewer = list.viewers.remove(place);
            has_changed = true;
            let about = with(viewer.member.about(), json!({ "by": "policies" }));
            self.audit.write("removed", about);
            viewer.tell(&ToClient::Ended(reason));
        }
        if has_changed {
            list.announce();
        }
        has_changed
    }

    pub fn is_owner(&self, id: u64) -> bool {
        let list = self.list();
        let viewer = list.find(id);
        viewer.is_some_and(|viewer| viewer.member.who.access == Access::Owner)
    }

    pub fn may_control(&self, id: u64) -> bool {
        let list = self.list();
        list.find(id).is_some_and(|viewer| {
            viewer.member.may_control && viewer.member.who.access >= Access::Control
        })
    }

    pub fn has_owner(&self) -> bool {
        self.list().has_owner()
    }

    /// Changes what someone may do. Nobody becomes an owner like this, or stops being one.
    /// Returns their token, if this did something and they have one.
    pub fn set_access(&self, id: u64, access: Access) -> Option<Secret> {
        let mut list = self.list();
        let found = &list.find(id)?.member;
        let had = found.who.access;
        let token = found.token;
        if access == had && found.asks {
            // That is a no.
            list.stop_asking(id, token);
            list.announce();
        }
        if access == had || access == Access::Owner || had == Access::Owner {
            return None;
        }
        list.stop_asking(id, token);
        for viewer in list.viewers.iter_mut().filter(|v| v.is_same(id, token)) {
            viewer.member.who.access = access;
            self.audit.write("access changed", viewer.member.about());
        }
        drop(list);
        self.apply_policies();
        self.list().announce();
        token
    }

    /// Shows the owner that someone who may only watch asks for control.
    pub fn ask_for_control(&self, id: u64) {
        let mut list = self.list();
        let Some(viewer) = list.find_mut(id) else {
            return;
        };
        let member = &mut viewer.member;
        if member.who.access != Access::Watching || member.asks {
            return;
        }
        // Whether it would help.
        let who = Grant {
            access: Access::Control,
            ..member.who.clone()
        };
        let verdict = self
            .policies
            .decide(&Subject::new(&who, member.origin), Action::Control, 0);
        if !verdict.is_allowed {
            self.note_denied(viewer, Action::Control, &verdict.because);
            let reason = "You don't have permission to control this desktop";
            viewer.tell(&ToClient::Blocked(reason));
            return;
        }
        member.asks = true;
        self.audit.write("asked for control", member.about());
        list.announce();
    }

    /// Ends someone's connections, and tells them why. Returns their token, if they have one.
    pub fn remove(&self, id: u64) -> Option<Secret> {
        let mut list = self.list();
        let token = list.find(id)?.member.token;
        let removed = list
            .viewers
            .extract_if(.., |viewer| viewer.is_same(id, token));
        for viewer in removed {
            let about = with(viewer.member.about(), json!({ "by": "owner" }));
            self.audit.write("removed", about);
            let reason = "The owner disconnected you from this desktop";
            viewer.tell(&ToClient::Ended(reason));
        }
        list.announce();
        token
    }

    /// Notes who typed last, and returns whether that is someone else than before.
    pub fn types(&self, id: u64) -> bool {
        std::mem::replace(&mut self.list().typist, id) != id
    }

    /// Whether nobody else has typed since this person did, if anyone ever has.
    pub fn is_typist(&self, id: u64) -> bool {
        [0, id].contains(&self.list().typist)
    }

    /// Writes down that someone without control tried to use the desktop, and why they may not.
    pub fn deny_control(&self, id: u64) {
        if let Some(viewer) = self.list().find_mut(id) {
            self.deny_action(viewer, Action::Control);
        }
    }

    /// The same for any action. Returns whether it is the first time.
    pub(super) fn deny_action(&self, viewer: &mut Viewer, action: Action) -> bool {
        let is_first = !viewer.member.denied.contains(&action);
        if is_first {
            let subject = Subject::new(&viewer.member.who, viewer.member.origin);
            let verdict = self.policies.decide(&subject, action, 0);
            self.note_denied(viewer, action, &verdict.because);
        }
        is_first
    }

    /// Writes down that someone tried what they may not do, and why.
    pub fn deny(&self, id: u64, action: Action, why: &[String]) {
        if let Some(viewer) = self.list().find_mut(id) {
            self.note_denied(viewer, action, why);
        }
    }

    fn note_denied(&self, viewer: &mut Viewer, action: Action, why: &[String]) {
        if viewer.member.denied.insert(action) {
            self.audit
                .write("denied", with(viewer.member.about(), denied(action, why)));
        }
    }

    /// Whether the policies let someone copy or paste this much. If not, that is written down.
    fn may_use_clipboard(&self, viewer: &mut Viewer, action: Action, bytes: usize) -> bool {
        let member = &viewer.member;
        let subject = Subject::new(&member.who, member.origin);
        let verdict = self.policies.decide(&subject, action, bytes);
        if !verdict.is_allowed {
            self.note_denied(viewer, action, &verdict.because);
        }
        verdict.is_allowed
    }

    /// Gives text that was copied in the desktop to those who may have it. None if it is too
    /// large. Someone who may not have it hears that only if it can have been them who copied
    /// it.
    pub fn copy_out(&self, text: Option<&str>) {
        let mut list = self.list();
        let typist = list.typist;
        let message = match text {
            Some(text) => ToClient::Clipboard(text),
            None => ToClient::Blocked(TOO_LARGE),
        };
        let message: Arc<[u8]> = message.to_bytes().into();
        let bytes = text.map_or(LARGEST_TEXT + 1, str::len);
        for viewer in &mut list.viewers {
            // Others haven't tried anything.
            let is_typist = viewer.id == typist;
            let member = &viewer.member;
            let subject = Subject::new(&member.who, member.origin);
            let verdict = self.policies.decide(&subject, Action::CopyOut, bytes);
            if verdict.is_allowed {
                if text.is_some() {
                    self.note_copied(viewer, Action::CopyOut, bytes);
                }
                let _ = viewer.messages.try_send(Arc::clone(&message));
            } else if is_typist {
                self.note_denied(viewer, Action::CopyOut, &verdict.because);
                let reason = "You don't have permission to copy from this desktop";
                viewer.tell(&ToClient::Blocked(reason));
            }
        }
    }

    fn note_copied(&self, viewer: &Viewer, action: Action, bytes: usize) {
        let what = json!({ "action": action.name(), "type": "text", "bytes": bytes });
        self.audit
            .write("copied", with(viewer.member.about(), what));
    }

    /// Whether this person may bring text along. If not, this tells them.
    pub fn may_paste(&self, id: u64, bytes: usize) -> bool {
        let mut list = self.list();
        let Some(viewer) = list.find_mut(id) else {
            return false;
        };
        let reason = if !self.may_use_clipboard(viewer, Action::PasteIn, bytes) {
            "You don't have permission to paste into this desktop"
        } else if bytes > LARGEST_TEXT {
            TOO_LARGE
        } else {
            if bytes > 0 {
                self.note_copied(viewer, Action::PasteIn, bytes);
            }
            return true;
        };
        viewer.tell(&ToClient::Blocked(reason));
        false
    }

    /// Asks someone for the text that they have copied. Fails if they aren't there, or aren't
    /// allowed any more.
    pub fn want_clipboard(&self, id: u64) -> bool {
        let mut list = self.list();
        let viewer = list.find_mut(id);
        viewer.is_some_and(|viewer| {
            self.may_use_clipboard(viewer, Action::PasteIn, 0) && {
                let message = ToClient::WantClipboard.to_bytes();
                viewer.messages.try_send(message.into()).is_ok()
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::nobody_with;
    use super::*;
    use crate::desktop::policies::Policies;
    use tokio::sync::mpsc;

    #[test]
    fn an_owner_decides_about_others_but_not_about_owners() {
        let viewers = nobody_with(Policies::standard());
        let guest = Grant::guest("Zo\u{eb}", Access::Watching).unwrap();
        let token = Some([1; 16]);
        let (owner, _to_owner) = viewers.join(Grant::owner(), None, Some([2; 16]), false);
        let (one, _to_one) = viewers.join(guest.clone(), None, token, false);
        let (same, _to_same) = viewers.join(guest.clone(), None, token, false);
        let (other, _to_other) = viewers.join(guest, None, None, false);
        let access = || {
            let list = viewers.list();
            [&owner, &one, &same, &other].map(|who| Some(list.find(who.id)?.member.access()))
        };
        let [all, control, watching] = [Access::Owner, Access::Control, Access::Watching].map(Some);
        assert_eq!(access(), [all, watching, watching, watching]);
        assert_eq!(viewers.set_access(one.id, Access::Control), token);
        assert_eq!(access(), [all, control, control, watching]);
        assert_eq!(viewers.set_access(one.id, Access::Owner), None);
        assert_eq!(viewers.set_access(owner.id, Access::Watching), None);
        assert_eq!(access(), [all, control, control, watching]);
        // Asking changes nothing until the owner answers.
        let asks = || viewers.list().find(other.id).unwrap().member.asks;
        for answer in [Access::Watching, Access::Control] {
            viewers.ask_for_control(other.id);
            assert!(asks() && !viewers.may_control(other.id));
            viewers.set_access(other.id, answer);
            assert!(!asks());
            assert_eq!(viewers.may_control(other.id), answer == Access::Control);
        }
        viewers.set_access(other.id, Access::Watching);
        assert_eq!(viewers.remove(same.id), token);
        assert_eq!(access(), [all, None, None, watching]);
        assert!(viewers.has_owner());
        drop(owner);
        assert!(!viewers.has_owner());
    }

    #[test]
    fn nobody_watches_without_the_others_knowing() {
        let viewers = nobody_with(Policies::standard());
        let (owner, mut to_owner) = viewers.join(Grant::owner(), None, None, false);
        while to_owner.try_recv().is_ok() {}
        let guest = Grant::guest("Ana", Access::Watching).unwrap();
        let (_ana, _to_ana) = viewers.join(guest, None, None, false);
        assert_eq!(*to_owner.try_recv().unwrap(), *{
            let list = viewers.list();
            ToClient::People(list.people(Some(owner.id))).to_bytes()
        });
    }

    #[tokio::test]
    async fn only_clients_that_block_capturing_stay_if_a_policy_wants_that() {
        let name = format!("fae-capture-{}.cedar", std::process::id());
        let file = std::env::temp_dir().join(name);
        let everything = "permit (principal, action, resource);";
        std::fs::write(&file, everything).unwrap();
        let viewers = nobody_with(Policies::from_file(file.clone()).unwrap());
        let owner = Grant::owner();
        let (can, mut to_can) = viewers.join(owner.clone(), None, None, true);
        let (cannot, mut to_cannot) = viewers.join(owner.clone(), None, None, false);
        assert_eq!(told(&mut to_can).await, ["blocks: false"]);

        let less = format!(
            r#"{everything} forbid (principal, action == Fae::Action::"captureScreen", resource);"#
        );
        std::fs::write(&file, less).unwrap();
        viewers.update_policies();
        assert_eq!(told(&mut to_can).await, ["blocks: true"]);
        assert_eq!(
            told(&mut to_cannot).await,
            ["blocks: false".into(), format!("ended: {CAPTURED}")]
        );
        assert!(viewers.list().find(can.id).is_some() && viewers.list().find(cannot.id).is_none());
        assert_eq!(viewers.may_join(&owner, None, false), Err(CAPTURED.into()));
        assert_eq!(viewers.may_join(&owner, None, true), Ok(()));
        // It is the first thing that a new one hears.
        let (_new, mut to_new) = viewers.join(owner, None, None, true);
        assert_eq!(
            *to_new.try_recv().unwrap(),
            *ToClient::BlockCapture(true).to_bytes()
        );

        std::fs::write(&file, everything).unwrap();
        viewers.update_policies();
        assert_eq!(told(&mut to_can).await, ["blocks: false"]);
        std::fs::remove_file(file).unwrap();
    }

    async fn told(messages: &mut mpsc::Receiver<Arc<[u8]>>) -> Vec<String> {
        let mut all = Vec::new();
        while let Ok(bytes) = messages.try_recv() {
            let message = fae_protocol::receive(&mut &*bytes).await.unwrap().unwrap();
            match message.to_client() {
                Ok(Some(ToClient::BlockCapture(is_on))) => all.push(format!("blocks: {is_on}")),
                Ok(Some(ToClient::Ended(reason))) => all.push(format!("ended: {reason}")),
                _ => {}
            }
        }
        all
    }

    #[test]
    fn new_policies_count_for_those_who_are_connected() {
        let name = format!("fae-people-{}.cedar", std::process::id());
        let file = std::env::temp_dir().join(name);
        let everything = "permit (principal, action, resource);";
        std::fs::write(&file, everything).unwrap();
        let viewers = nobody_with(Policies::from_file(file.clone()).unwrap());
        let guest = |name| Grant::guest(name, Access::Control).unwrap();
        let (owner, _to_owner) = viewers.join(Grant::owner(), None, None, false);
        let (ana, mut to_ana) = viewers.join(guest("Ana"), None, None, false);
        let (bo, _to_bo) = viewers.join(guest("Bo"), None, None, false);
        assert!(viewers.may_control(ana.id) && viewers.may_paste(ana.id, 5));

        let less = r#"permit (principal, action, resource);
            forbid (principal is Fae::Guest, action, resource)
            unless { action in [Fae::Action::"join", Fae::Action::"captureScreen"] };
            forbid (principal == Fae::Guest::"Bo", action, resource);"#;
        std::fs::write(&file, less).unwrap();
        viewers.update_policies();
        assert!(viewers.may_control(owner.id) && viewers.may_paste(owner.id, 5));
        assert!(!viewers.may_control(ana.id) && !viewers.may_paste(ana.id, 5));
        assert!(viewers.list().find(ana.id).is_some() && viewers.list().find(bo.id).is_none());
        assert!(viewers.may_join(&guest("Ana"), None, false).is_ok());
        assert!(viewers.may_join(&guest("Bo"), None, false).is_err());
        while to_ana.try_recv().is_ok() {}

        // It comes back too.
        std::fs::write(&file, everything).unwrap();
        viewers.update_policies();
        assert!(viewers.may_control(ana.id));
        assert!(to_ana.try_recv().is_ok());
        std::fs::remove_file(file).unwrap();
    }
}
