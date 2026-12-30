//! What people copy on this computer, and in a desktop.
//!
//! It has its own thread, because the app that has the clipboard can take a while to answer.

use crate::history;
use crate::session::Remote;
use fae_clipboard::Things;
use fae_protocol::{
    Clipboard as Said, CopiedPart, Gathering, Received, Source, ToClient, ToServer, Wanted,
};
use std::sync::mpsc::{Receiver, Sender, channel};

pub enum Change {
    /// The connection is new, so the desktop doesn't know what it was offered before.
    Connected,
    /// The person may have copied something since the window last had their attention.
    Returned,
    /// Something about the clipboard, from the desktop.
    Heard(Received),
    /// The next thing from the desktop is something that this person has copied there, for a history
    /// that this client collects. The icon of the app comes along.
    Copied(u64, Source, Vec<u8>),
    /// An app in the desktop has pasted what it was offered with this number.
    Pasted(u64),
    /// Someone opens their history, which shows what is on the clipboard now.
    Shown,
    /// They paste that.
    PasteOwn,
    /// Someone pastes this from their history.
    Paste(Things),
}

/// Starts to do what the changes say. It ends when nobody can send any more. What belongs in a
/// history goes to `history`.
pub fn start(remote: Remote, history: Sender<history::Change>) -> Sender<Change> {
    let (send, changes) = channel();
    // Without this thread, only the clipboard doesn't work.
    let _ = std::thread::Builder::new()
        .name("clipboard".into())
        .spawn(move || {
            Clipboard {
                system: fae_clipboard::Clipboard::open(),
                remote,
                history,
                number: 0,
                offered: Vec::new(),
                stays_out: false,
                coming: Vec::new(),
                copied: None,
            }
            .run(&changes);
        });
    send
}

struct Clipboard {
    /// Without one, someone can still paste from their history.
    system: Option<fae_clipboard::Clipboard>,
    remote: Remote,
    history: Sender<history::Change>,
    number: u64,
    /// Only this. The desktop has no business with what someone copies in their other programs
    /// meanwhile.
    offered: Things,
    /// It is a password or the like, or it comes from the history already.
    stays_out: bool,
    /// What was copied in the desktop, and isn't all here yet.
    coming: Vec<Gathering>,
    /// Which of the desktop's offers belongs in the history, and where it was copied.
    copied: Option<(u64, Source, Vec<u8>)>,
}

impl Clipboard {
    fn run(mut self, changes: &Receiver<Change>) {
        for change in changes {
            match change {
                Change::Connected => {
                    self.coming.clear();
                    self.offer();
                }
                Change::Returned => self.look(),
                Change::Shown => {
                    self.look();
                    let is_open = !self.stays_out && !self.offered.is_empty();
                    let now = is_open.then(|| self.offered.clone());
                    // This only fails after the window has closed.
                    let _ = self.history.send(history::Change::Now(now));
                }
                Change::Heard(message) => {
                    if let Ok(Some(ToClient::Copied(what))) = message.to_client() {
                        self.hear(what);
                    }
                }
                Change::Copied(number, source, icon) => {
                    self.copied = Some((number, source, icon));
                }
                Change::Pasted(number) => {
                    if number == self.number && !self.stays_out {
                        self.collect(self.offered.clone(), Source::default(), Vec::new());
                    }
                }
                Change::Paste(things) => {
                    (self.offered, self.stays_out) = (things, true);
                    self.paste();
                }
                Change::PasteOwn => self.paste(),
            }
        }
    }

    fn look(&mut self) {
        if let Some(system) = &mut self.system
            && let Some(things) = system.look()
        {
            self.stays_out = system.has_secret();
            self.offered = things;
            self.offer();
        }
    }

    fn paste(&mut self) {
        self.number += 1;
        let wanted = Wanted::PasteOffer {
            number: self.number,
            kinds: self.offered.iter().map(|(kind, _)| *kind).collect(),
            is_new: !self.stays_out,
        };
        history::say(&self.remote, &wanted, &[]);
    }

    fn say(&self, what: Said) {
        self.remote.send(ToServer::Copied(what));
    }

    fn collect(&self, things: Things, source: Source, icon: Vec<u8>) {
        // This only fails after the window has closed.
        let _ = (self.history).send(history::Change::Collect(things, source, icon));
    }

    fn offer(&mut self) {
        if !self.offered.is_empty() {
            self.number += 1;
            if self.stays_out {
                let number = self.number;
                history::say(&self.remote, &Wanted::Secret { number }, &[]);
            }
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
            let things: Things = things.map(|thing| (thing.kind, thing.data)).collect();
            let copied = self.copied.take_if(|(number, ..)| *number == part.number);
            if let Some((_, source, icon)) = copied {
                self.collect(things.clone(), source, icon);
            }
            if (self.system.as_mut()).is_some_and(|system| system.keep(things)) {
                self.offered.clear();
            }
        }
    }
}
