//! What people copy out of the desktop, and paste into it.

use super::people::with;
use super::{List, Viewer, Viewers};
use crate::desktop::clippings::CopiedFrom;
use crate::desktop::policies::{Action, Subject, What, name};
use fae_protocol::{Clipboard, CopiedPart, Kind, ToClient};
use serde_json::json;
use std::sync::Arc;

/// What was copied in the desktop last. People ask for it part by part.
#[derive(Default)]
pub(super) struct Copied {
    number: u64,
    pub things: Vec<(Kind, Vec<u8>)>,
}

impl Viewers {
    /// Offers what was copied in the desktop to those who may have it. `too_large` is something
    /// that was left out. Someone who gets nothing hears why only if it can have been them who
    /// copied it. It also goes into their history, unless `from` is none because it is a secret.
    pub fn copy_out(
        &self,
        things: Vec<(Kind, Vec<u8>)>,
        too_large: Option<Kind>,
        from: Option<&CopiedFrom>,
    ) {
        let mut list = self.list();
        let typist = list.typist;
        let number = list.copied.number + 1;
        let List {
            viewers, history, ..
        } = &mut *list;
        for viewer in viewers {
            viewer.member.gets.clear();
            // Others haven't tried anything.
            let is_typist = viewer.id == typist;
            let mut forbidden = None;
            for (kind, data) in &things {
                match self.may_use_clipboard(viewer, Action::CopyOut, *kind, data.len()) {
                    Ok(()) => viewer.member.gets.push(*kind),
                    Err(why) => forbidden = Some(why),
                }
            }
            let kinds = viewer.member.gets.clone();
            if !kinds.is_empty() {
                for (kind, data) in things.iter().filter(|(kind, _)| kinds.contains(kind)) {
                    self.note_copied(viewer, Action::CopyOut, *kind, data.len());
                }
                if let Some((from, history)) = from.zip(history.as_ref()).filter(|_| is_typist) {
                    self.remember_copied(viewer, history, number, &things, from);
                }
                viewer.tell(&ToClient::Copied(Clipboard::Offer { number, kinds }));
            } else if let Some(why) = forbidden.filter(|_| is_typist) {
                self.note_denied(viewer, Action::CopyOut, &why);
                let reason = "You don't have permission to copy this from the desktop";
                viewer.tell(&ToClient::Blocked(reason));
            } else if let Some(kind) = too_large.filter(|_| is_typist) {
                viewer.tell(&ToClient::Blocked(explain(kind)));
            }
        }
        list.copied = Copied { number, things };
    }

    /// Whether these are what was copied last. When an app ends, some desktops go on offering one
    /// form of what it had copied. Nobody has copied that, and it can still be a secret.
    pub fn have_copied(&self, things: &[(Kind, Vec<u8>)]) -> bool {
        let list = self.list();
        let mut things = things.iter().peekable();
        things.peek().is_some() && things.all(|thing| list.copied.things.contains(thing))
    }

    /// The answer to someone who wants a part of what was copied.
    pub fn copied_part(&self, id: u64, number: u64, kind: Kind, start: u64) -> Vec<u8> {
        let list = self.list();
        let gets = list
            .find(id)
            .is_some_and(|viewer| viewer.member.gets.contains(&kind));
        let things = list.copied.things.iter();
        let all = things
            .filter(|(one, _)| gets && *one == kind && list.copied.number == number)
            .map(|(_, data)| &data[..])
            .next()
            .unwrap_or_default();
        let part = CopiedPart::of(all, number, kind, start);
        ToClient::Copied(Clipboard::Part(part)).to_bytes()
    }

    /// Which of these someone may bring along. If none, this tells them.
    pub fn may_offer(&self, id: u64, kinds: Vec<Kind>) -> Vec<Kind> {
        let mut list = self.list();
        let Some(viewer) = list.find_mut(id) else {
            return Vec::new();
        };
        let mut forbidden = None;
        let mut may = |kind: &Kind| {
            let verdict = self.may_use_clipboard(viewer, Action::PasteIn, *kind, 0);
            verdict.map_err(|why| forbidden = Some(why)).is_ok()
        };
        let allowed: Vec<_> = kinds.into_iter().filter(|kind| may(kind)).collect();
        if let Some(why) = forbidden.filter(|_| allowed.is_empty()) {
            self.forbid_pasting(viewer, &why);
        }
        allowed
    }

    /// Whether someone may paste something of this size. If not, this tells them.
    pub fn may_paste(&self, id: u64, kind: Kind, bytes: u64) -> bool {
        let mut list = self.list();
        let Some(viewer) = list.find_mut(id) else {
            return false;
        };
        let bytes = usize::try_from(bytes).unwrap_or(usize::MAX);
        if let Err(why) = self.may_use_clipboard(viewer, Action::PasteIn, kind, bytes) {
            self.forbid_pasting(viewer, &why);
            return false;
        }
        let fits = bytes <= kind.most();
        if !fits {
            viewer.tell(&ToClient::Blocked(explain(kind)));
        }
        fits
    }

    fn forbid_pasting(&self, viewer: &mut Viewer, why: &[String]) {
        self.note_denied(viewer, Action::PasteIn, why);
        let reason = "You don't have permission to paste this into the desktop";
        viewer.tell(&ToClient::Blocked(reason));
    }

    pub fn has_pasted(&self, id: u64, kind: Kind, bytes: usize) {
        if let Some(viewer) = self.list().find(id) {
            self.note_copied(viewer, Action::PasteIn, kind, bytes);
        }
    }

    /// Asks someone for what they have copied. Fails if they aren't there.
    pub fn want_copied(&self, id: u64, what: Clipboard) -> bool {
        let message: Arc<[u8]> = ToClient::Copied(what).to_bytes().into();
        let list = self.list();
        let viewer = list.find(id);
        viewer.is_some_and(|viewer| viewer.messages.try_send(message).is_ok())
    }

    /// Whether the policies let someone copy or paste this. If not, these are the reasons.
    pub(super) fn may_use_clipboard(
        &self,
        viewer: &Viewer,
        action: Action,
        kind: Kind,
        bytes: usize,
    ) -> Result<(), Vec<String>> {
        let member = &viewer.member;
        let subject = Subject::new(&member.who, member.client);
        let what = What::Copied(kind);
        let verdict = (self.policies).decide_about(&subject, action, bytes as u64, what);
        if verdict.is_allowed {
            Ok(())
        } else {
            Err(verdict.because)
        }
    }

    fn note_copied(&self, viewer: &Viewer, action: Action, kind: Kind, bytes: usize) {
        let what = json!({ "action": action.name(), "type": name(kind), "bytes": bytes });
        self.audit
            .write("copied", with(viewer.member.about(), what));
    }
}

fn explain(kind: Kind) -> &'static str {
    match kind {
        Kind::Text | Kind::RichText => "This text is too large to copy. The limit is 1 MiB",
        Kind::Image => "This image is too large to copy. The limit is 32 MiB",
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{nobody_with, policies};
    use super::*;
    use crate::desktop::client::Client;
    use crate::desktop::keys::Grant;
    use fae_protocol::receive;

    #[tokio::test]
    async fn everyone_gets_only_the_kinds_that_they_may_have() {
        let text = r#"permit (principal, action, resource);
            forbid (principal, action == Fae::Action::"clipboardCopyOut", resource)
            when { context.contentType != "text" };
            forbid (principal, action == Fae::Action::"clipboardPasteIn", resource)
            when { context.contentType == "image" && context.sizeBytes > 5 };"#;
        let viewers = nobody_with(policies("copying", text));
        let (one, mut messages) = viewers.join(Grant::owner(), Client::default(), None);
        while messages.try_recv().is_ok() {}
        let things = vec![
            (Kind::Text, b"hello".to_vec()),
            (Kind::RichText, b"<b>hello</b>".to_vec()),
        ];
        viewers.copy_out(things, None, None);
        let offer = ToClient::Copied(Clipboard::Offer {
            number: 1,
            kinds: vec![Kind::Text],
        });
        assert_eq!(*messages.try_recv().unwrap(), *offer.to_bytes());
        for (number, kind, size) in [
            (1, Kind::Text, 5),
            (1, Kind::RichText, 0),
            (2, Kind::Text, 0),
        ] {
            let part = viewers.copied_part(one.id, number, kind, 0);
            let part = receive(&mut &part[..]).await.unwrap().unwrap();
            match part.to_client().unwrap().unwrap() {
                ToClient::Copied(Clipboard::Part(part)) => assert_eq!(part.size, size),
                other => panic!("{other:?}"),
            }
        }

        viewers.types(one.id);
        viewers.copy_out(vec![(Kind::Image, vec![1])], None, None);
        let blocked = messages.try_recv().unwrap();
        let blocked = receive(&mut &blocked[..]).await.unwrap().unwrap();
        assert!(matches!(
            blocked.to_client().unwrap().unwrap(),
            ToClient::Blocked(_)
        ));

        let kinds = vec![Kind::Text, Kind::Image];
        assert_eq!(viewers.may_offer(one.id, kinds.clone()), kinds);
        assert!(viewers.may_paste(one.id, Kind::Image, 5));
        assert!(!viewers.may_paste(one.id, Kind::Image, 6));
        assert!(!viewers.may_paste(one.id, Kind::Text, 1 << 30));
    }
}
