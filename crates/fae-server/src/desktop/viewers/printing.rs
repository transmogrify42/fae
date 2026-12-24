//! What apps in the desktop print goes to the person who uses them.

use super::people::with;
use super::{Viewer, Viewers};
use crate::desktop::policies::{Action, Subject};
use fae_protocol::{Access, FileInfo, FilesTold, ToClient};
use serde_json::json;
use std::path::{Path, PathBuf};

/// How many documents wait at most, for people whose connection is slow or gets lost.
const WAITING: usize = 20;

/// Something that was printed. Its file is gone when this is dropped.
pub(super) struct Printed {
    /// To find it again. It can't be guessed.
    key: String,
    file: PathBuf,
    name: String,
}

impl Drop for Printed {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.file);
    }
}

impl Viewers {
    /// Offers a document to whoever typed last, or else to the owner. It is a PDF in this file.
    /// Returns false if nobody may have it.
    pub fn print(&self, title: &str, file: &Path, bytes: u64) -> bool {
        let mut list = self.list();
        let typist = list.typist;
        let is_owner = |viewer: &&mut Viewer| viewer.member.who.access == Access::Owner;
        let place = list.viewers.iter().position(|viewer| viewer.id == typist);
        let person = match place {
            Some(place) => list.viewers.get_mut(place),
            None => list.viewers.iter_mut().find(is_owner),
        };
        let Some(person) = person else {
            return false;
        };
        let subject = Subject::new(&person.member.who, person.member.client);
        let verdict = self.policies.decide(&subject, Action::Print);
        if !verdict.is_allowed {
            self.note_denied(person, Action::Print, &verdict.because);
            let reason = "You don't have permission to print from this desktop";
            person.tell(&ToClient::Blocked(reason));
            return false;
        }
        let mut key = [0; 16];
        if rustix::rand::getrandom(&mut key, rustix::rand::GetRandomFlags::empty()).is_err() {
            return false;
        }
        let key: String = key.iter().map(|byte| format!("{byte:02x}")).collect();
        let name = if title.to_lowercase().ends_with(".pdf") {
            title.to_owned()
        } else {
            format!("{title}.pdf")
        };
        person.tell(&ToClient::Files(FilesTold::Printed(FileInfo {
            number: 0,
            path: (&key).into(),
            name: (&name).into(),
            size: bytes,
        })));
        let what = json!({ "name": name, "bytes": bytes });
        self.audit
            .write("printed", with(person.member.about(), what));
        if list.printed.len() == WAITING {
            list.printed.pop_front();
        }
        list.printed.push_back(Printed {
            key,
            file: file.to_owned(),
            name,
        });
        true
    }

    /// Where something is that was printed, and its name.
    pub fn printed(&self, key: &str) -> Option<(PathBuf, String)> {
        let list = self.list();
        let printed = list.printed.iter().find(|printed| printed.key == key)?;
        Some((printed.file.clone(), printed.name.clone()))
    }

    /// Someone has it now.
    pub fn forget_printed(&self, key: &str) {
        self.list().printed.retain(|printed| printed.key != key);
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::nobody;
    use super::*;
    use crate::desktop::client::Client;
    use crate::desktop::keys::Grant;

    #[test]
    fn only_those_who_may_can_print() {
        let viewers = nobody();
        let folder = std::env::temp_dir().join(format!("fae-printing-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let file = folder.join("print");
        std::fs::write(&file, "%PDF").unwrap();
        assert!(!viewers.print("Plan", &file, 4), "nobody is there");
        let guest = Grant::guest("Bo", Access::Control).unwrap();
        let (guest, _messages) = viewers.join(guest, Client::default(), None);
        let (_owner, mut messages) = viewers.join(Grant::owner(), Client::default(), None);
        while messages.try_recv().is_ok() {}
        viewers.types(guest.id);
        assert!(!viewers.print("Plan", &file, 4), "a guest has printed");
        viewers.types(0);
        assert!(viewers.print("Plan", &file, 4));
        assert!(messages.try_recv().is_ok());
        let key = viewers.list().printed[0].key.clone();
        assert_eq!(viewers.printed("x"), None);
        assert_eq!(
            viewers.printed(&key),
            Some((file.clone(), "Plan.pdf".into()))
        );
        viewers.forget_printed(&key);
        assert!(viewers.printed(&key).is_none() && !file.exists());
        std::fs::remove_dir(folder).unwrap();
    }
}
