//! What people copy in the desktop, and paste into it.
//!
//! What someone copies on their own computer goes on the clipboard here right away, if they may
//! paste.

use super::super::system::clipboard_changes;
use super::super::viewers::Viewers;
use fae_clipboard::Things;
use fae_protocol::{CopiedPart, Gathering, Kind};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::Duration;
use tokio::sync::oneshot;

/// How long someone's next key waits until apps can paste what they have copied.
const MOMENT: Duration = Duration::from_millis(300);

/// How often to look whether something was copied here.
const LOOK: Duration = Duration::from_millis(200);

/// What someone who is connected does.
enum Change {
    /// They have copied something, and can be asked for it.
    Offer {
        by: u64,
        number: u64,
        kinds: Vec<Kind>,
        done: oneshot::Sender<()>,
    },
    Part {
        from: u64,
        number: u64,
        kind: Kind,
        start: u64,
        size: u64,
        data: Vec<u8>,
    },
}

/// Copies lead to the same clipboard.
#[derive(Clone)]
pub struct Clipboard(Sender<Change>);

impl Clipboard {
    pub fn start(viewers: Viewers) -> std::io::Result<Self> {
        let (send, changes) = channel();
        std::thread::Builder::new()
            .name("clipboard".into())
            .spawn(move || match fae_clipboard::Clipboard::open() {
                Some(system) => Shared {
                    system,
                    viewers,
                    seen: clipboard_changes(),
                    coming: None,
                }
                .run(&changes),
                None => log!("There is no clipboard here"),
            })?;
        Ok(Self(send))
    }

    /// Waits until apps would get it, because the next key may paste it.
    pub async fn offer(&self, by: u64, number: u64, kinds: Vec<Kind>) {
        let (done, is_done) = oneshot::channel();
        let offer = Change::Offer {
            by,
            number,
            kinds,
            done,
        };
        if self.0.send(offer).is_ok() {
            let _ = tokio::time::timeout(MOMENT, is_done).await;
        }
    }

    pub fn arrived(&self, from: u64, part: CopiedPart) {
        let _ = self.0.send(Change::Part {
            from,
            number: part.number,
            kind: part.kind,
            start: part.start,
            size: part.size,
            data: part.data.to_owned(),
        });
    }
}

/// What someone has copied, and isn't all here yet.
struct Coming {
    by: u64,
    things: Vec<Gathering>,
    _done: oneshot::Sender<()>,
}

struct Shared {
    system: fae_clipboard::Clipboard,
    viewers: Viewers,
    /// How often it had changed when this last looked.
    seen: u64,
    coming: Option<Coming>,
}

impl Shared {
    fn run(mut self, changes: &Receiver<Change>) {
        // What was copied before anyone came is nobody else's business.
        let _ = self.system.look();
        loop {
            match changes.recv_timeout(LOOK) {
                Ok(change) => self.change(change),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
            }
            let now = clipboard_changes();
            if now != self.seen {
                self.seen = now;
                if let Some(things) = self.system.look() {
                    self.copy_out(things);
                }
            }
        }
    }

    fn copy_out(&self, things: Things) {
        let (things, too_large): (Things, Things) =
            (things.into_iter()).partition(|(kind, data)| data.len() <= kind.most());
        let too_large = too_large.first().map(|(kind, _)| *kind);
        self.viewers.copy_out(things, too_large);
    }

    fn change(&mut self, change: Change) {
        match change {
            Change::Offer {
                by,
                number,
                kinds,
                done,
            } => {
                let kinds = kinds.into_iter();
                let mut things: Vec<_> = kinds.map(|kind| Gathering::new(number, kind)).collect();
                for want in things.iter_mut().filter_map(Gathering::want) {
                    self.viewers.want_copied(by, want);
                }
                self.coming = Some(Coming {
                    by,
                    things,
                    _done: done,
                });
            }
            Change::Part {
                from,
                number,
                kind,
                start,
                size,
                data,
            } => self.gather(
                from,
                &CopiedPart {
                    number,
                    kind,
                    start,
                    size,
                    data: &data,
                },
            ),
        }
    }

    fn gather(&mut self, from: u64, part: &CopiedPart) {
        // Only from the one who was asked.
        let Some(coming) = self.coming.as_mut().filter(|coming| coming.by == from) else {
            return;
        };
        let Some(place) = coming.things.iter().position(|one| one.is_about(part)) else {
            return;
        };
        let is_first = part.start == 0;
        let may = !is_first || part.size == 0 || self.viewers.may_paste(from, part.kind, part.size);
        if !may || !coming.things[place].add(part) {
            coming.things.remove(place);
        } else {
            while let Some(want) = coming.things[place].want() {
                self.viewers.want_copied(from, want);
            }
        }
        if coming.things.iter().all(Gathering::is_whole)
            && let Some(coming) = self.coming.take()
        {
            for thing in &coming.things {
                self.viewers.has_pasted(from, thing.kind, thing.data.len());
            }
            let things = coming.things.into_iter();
            let kept = self
                .system
                .keep(things.map(|thing| (thing.kind, thing.data)).collect());
            if kept {
                self.seen = clipboard_changes();
            }
        }
    }
}
