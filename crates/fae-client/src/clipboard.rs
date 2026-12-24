//! What people copy on this computer, and in a desktop.
//!
//! It has its own thread, because the app that has the clipboard can take a while to answer.

use crate::session::Remote;
use fae_clipboard::Things;
use fae_protocol::{Clipboard as Said, CopiedPart, Gathering, Received, ToClient, ToServer};
use std::sync::mpsc::{Receiver, Sender, channel};

pub enum Change {
    /// The connection is new, so the desktop doesn't know what it was offered before.
    Connected,
    /// The person may have copied something since the window last had their attention.
    Returned,
    /// Something about the clipboard, from the desktop.
    Heard(Received),
}

/// Starts to do what the changes say. It ends when nobody can send any more.
pub fn start(remote: Remote) -> Sender<Change> {
    let (send, changes) = channel();
    // Without this thread, only the clipboard doesn't work.
    let _ = std::thread::Builder::new()
        .name("clipboard".into())
        .spawn(move || {
            if let Some(system) = fae_clipboard::Clipboard::open() {
                Clipboard {
                    system,
                    remote,
                    number: 0,
                    offered: Vec::new(),
                    coming: Vec::new(),
                }
                .run(&changes);
            }
        });
    send
}

struct Clipboard {
    system: fae_clipboard::Clipboard,
    remote: Remote,
    number: u64,
    /// Only this. The desktop has no business with what someone copies in their other programs
    /// meanwhile.
    offered: Things,
    /// What was copied in the desktop, and isn't all here yet.
    coming: Vec<Gathering>,
}

impl Clipboard {
    fn run(mut self, changes: &Receiver<Change>) {
        for change in changes {
            match change {
                Change::Connected => {
                    self.coming.clear();
                    self.offer();
                }
                Change::Returned => {
                    if let Some(things) = self.system.look() {
                        self.offered = things;
                        self.offer();
                    }
                }
                Change::Heard(message) => {
                    if let Ok(Some(ToClient::Copied(what))) = message.to_client() {
                        self.hear(what);
                    }
                }
            }
        }
    }

    fn say(&self, what: Said) {
        self.remote.send(ToServer::Copied(what));
    }

    fn offer(&mut self) {
        if !self.offered.is_empty() {
            self.number += 1;
            let kinds = self.offered.iter().map(|(kind, _)| *kind).collect();
            self.say(Said::Offer {
                number: self.number,
                kinds,
            });
        }
    }

    fn hear(&mut self, what: Said) {
        match what {
            Said::Offer { number, kinds } => {
                let kinds = kinds.into_iter();
                self.coming = kinds.map(|kind| Gathering::new(number, kind)).collect();
                for coming in &mut self.coming {
                    if let Some(want) = coming.want() {
                        self.remote.send(ToServer::Copied(want));
                    }
                }
            }
            Said::Want {
                number,
                kind,
                start,
            } => {
                let mut things = self.offered.iter();
                let thing = things.find(|(one, _)| *one == kind && number == self.number);
                let all = thing.map_or(&[][..], |(_, data)| data);
                self.say(Said::Part(CopiedPart::of(all, number, kind, start)));
            }
            Said::Part(part) => self.gather(&part),
        }
    }

    fn gather(&mut self, part: &CopiedPart) {
        let Some(place) = self.coming.iter().position(|one| one.is_about(part)) else {
            return;
        };
        if !self.coming[place].add(part) {
            // The desktop has something newer, and says so.
            self.coming.clear();
            return;
        }
        while let Some(want) = self.coming[place].want() {
            self.say(want);
        }
        if self.coming.iter().all(Gathering::is_whole) {
            let things = std::mem::take(&mut self.coming).into_iter();
            let things = things.map(|thing| (thing.kind, thing.data)).collect();
            if self.system.keep(things) {
                self.offered.clear();
            }
        }
    }
}
