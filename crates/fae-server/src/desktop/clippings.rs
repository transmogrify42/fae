//! The history of the clipboard on the server. Each person has one for all of their desktops here.
//!
//! Only the desktop's owner can have it here, because all of this runs with their account: they
//! could read what a guest keeps. What a guest may copy, they can only keep on their own computer.

use super::account::account;
use super::input::Input;
use super::recordings::Front;
use super::system::{self, Clipboard, Copying, InFront, Inputs};
use super::viewers::Viewers;
use aws_lc_rs::digest::{SHA256, digest};
use fae_clippings::{Collected, Face, Shelf, Things, color_of, parts_of, small_icon};
use fae_protocol::{
    Clipping, Clippings, MOST_IN_FACE, Piece, Settings, Source, Target, ToClient, Told, Wanted,
    written,
};
use std::sync::mpsc::{Receiver, RecvTimeoutError, SyncSender, sync_channel};
use std::time::Duration;
use tokio::runtime::Handle;
use tokio::sync::mpsc;
use tokio::task::spawn_blocking;

/// How many messages of one person may wait. The parts of the largest image are half as many.
const WAITING: usize = 512;

/// This person's other desktops change the same history, and only the files say so.
const BETWEEN_LOOKS: Duration = Duration::from_secs(2);

/// The parts of a body are this large.
const PART: usize = 128 << 10;

/// The largest body: a text with its look, or an image.
const LARGEST: usize = 34 << 20;

/// The kind of app that wants other keys for pasting.
pub const TERMINAL: &str = "Terminal";

/// What this person has chosen. Nothing yet, if nobody can read it.
pub fn settings() -> Settings {
    shelf().map(|shelf| shelf.settings()).unwrap_or_default()
}

/// This person's history. They can share their account with others.
fn shelf() -> Result<Shelf, String> {
    let state = system::state_folder();
    let state = state.ok_or("You have no home folder, so Fae can't keep a history")?;
    let name = digest(&SHA256, account().name.as_bytes());
    let name: String = name.as_ref()[..16]
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    let folder = |what| state.join(what).join(&name);
    Ok(Shelf::new(folder("clipboard"), folder("clipboard-keys")))
}

/// The app that something was copied from.
#[derive(Debug, Clone, Default)]
pub struct CopiedFrom {
    app: String,
    color: String,
    is_terminal: bool,
    icon: Vec<u8>,
}

impl CopiedFrom {
    /// Whoever copies something has the app in front.
    pub fn look(in_front: &mut InFront) -> Self {
        let Front { app, kind, .. } = in_front.now();
        let icon = in_front.icon().filter(|_| !app.is_empty());
        let icon = icon.and_then(|icon| small_icon(&icon)).unwrap_or_default();
        Self {
            color: color_of(&icon),
            is_terminal: kind == TERMINAL,
            app,
            icon,
        }
    }
}

/// Writes down what this desktop's owner copies and pastes. The disk can be slow, so that is in a
/// thread of its own.
pub struct Collector {
    to: SyncSender<Collected>,
    /// What the desktop calls itself.
    pub title: String,
    display: u32,
    name: String,
}

impl Collector {
    pub fn start(
        viewers: Viewers,
        title: String,
        display: u32,
        name: Option<&str>,
    ) -> Result<Self, String> {
        let shelf = shelf()?;
        let (to, from) = sync_channel(4);
        let collect = move |from: Receiver<Collected>| {
            shelf.tidy();
            let mut stamp = shelf.stamp();
            loop {
                let has_new = match from.recv_timeout(BETWEEN_LOOKS) {
                    Ok(what) => shelf.collect(what).unwrap_or_else(|reason| {
                        log!("Can't add to the clipboard history: {reason}");
                        false
                    }),
                    Err(RecvTimeoutError::Timeout) if viewers.show_clippings() => false,
                    Err(RecvTimeoutError::Timeout) => continue,
                    Err(RecvTimeoutError::Disconnected) => break,
                };
                let before = std::mem::replace(&mut stamp, shelf.stamp());
                if has_new || stamp != before {
                    viewers.tell_clipping_rules();
                    viewers.clippings_changed();
                }
            }
        };
        std::thread::Builder::new()
            .name("clippings".into())
            .spawn(move || collect(from))
            .map_err(|reason| reason.to_string())?;
        Ok(Self {
            to,
            title,
            display,
            name: name.unwrap_or_default().to_owned(),
        })
    }

    /// Its number, and its name if it has one.
    pub fn desktop(&self) -> (u32, String) {
        (self.display, self.name.clone())
    }

    pub fn source(&self, from: &CopiedFrom) -> Source {
        Source {
            desktop: self.title.clone(),
            app: from.app.clone(),
            color: from.color.clone(),
            is_terminal: from.is_terminal,
        }
    }

    /// Without an app, someone has brought it from their own computer.
    pub fn collect(&self, things: Things, from: Option<&CopiedFrom>) {
        let what = Collected {
            things,
            source: from.map(|from| self.source(from)).unwrap_or_default(),
            icon: from.map(|from| from.icon.clone()).unwrap_or_default(),
            display: self.display,
            name: self.name.clone(),
        };
        // If there are several, the disk doesn't keep up, and the desktop is more important.
        let _ = self.to.try_send(what);
    }
}

/// A message about the history.
pub fn message(told: &Told, data: &[u8]) -> Vec<u8> {
    let about = written(told);
    ToClient::Clippings(Clippings {
        about: &about,
        data,
    })
    .to_bytes()
}

/// For someone who collects it themselves.
pub fn copied(number: u64, source: Source, from: &CopiedFrom) -> Vec<u8> {
    message(&Told::Copied { number, source }, &from.icon)
}

/// Shows one connection the history, and changes it. That has its own thread.
pub struct Reading {
    id: u64,
    viewers: Viewers,
    clipboard: Clipboard,
    input: Inputs,
    to: mpsc::Sender<Vec<u8>>,
    /// None until they ask for something.
    wishes: Option<mpsc::Sender<(Wanted, Vec<u8>)>>,
}

impl Reading {
    /// Answers go to `to`.
    pub fn new(
        id: u64,
        viewers: Viewers,
        clipboard: Clipboard,
        input: Inputs,
        to: mpsc::Sender<Vec<u8>>,
    ) -> Self {
        Self {
            id,
            viewers,
            clipboard,
            input,
            to,
            wishes: None,
        }
    }

    pub fn wanted(&mut self, wanted: Wanted, data: &[u8]) {
        let wishes = self.wishes.get_or_insert_with(|| {
            let (wishes, waiting) = mpsc::channel(WAITING);
            let work = Work {
                id: self.id,
                viewers: self.viewers.clone(),
                clipboard: self.clipboard.clone(),
                input: self.input.clone(),
                to: self.to.clone(),
                body: None,
                arriving: None,
                has_opened: false,
            };
            drop(spawn_blocking(move || work.run(waiting)));
            wishes
        });
        let _ = wishes.try_send((wanted, data.to_vec()));
    }
}

struct Work {
    id: u64,
    viewers: Viewers,
    clipboard: Clipboard,
    input: Inputs,
    to: mpsc::Sender<Vec<u8>>,
    /// The last one that they asked for, because they ask for it part by part.
    body: Option<(String, Vec<u8>)>,
    /// The one that comes from them. Nothing instead of it if a part is missing.
    arriving: Option<(String, Option<Vec<u8>>)>,
    /// The audit log only has the first time.
    has_opened: bool,
}

impl Work {
    fn run(mut self, mut wishes: mpsc::Receiver<(Wanted, Vec<u8>)>) {
        let mut shelf = shelf();
        while let Some((wanted, data)) = wishes.blocking_recv() {
            let done = match &mut shelf {
                Ok(shelf) => self.answer(shelf, wanted, &data),
                Err(reason) => Err(reason.clone()),
            };
            match done {
                Ok(Some(told)) => self.tell(&told, &[]),
                Ok(None) => {}
                Err(reason) => self.tell(&Told::Problem { reason }, &[]),
            }
        }
    }

    fn tell(&self, told: &Told, data: &[u8]) {
        let _ = self.to.blocking_send(message(told, data));
    }

    /// None if the answer has been sent already, or if there is none.
    fn answer(
        &mut self,
        shelf: &mut Shelf,
        wanted: Wanted,
        data: &[u8],
    ) -> Result<Option<Told>, String> {
        if let Wanted::PasteOffer {
            number,
            kinds,
            is_new,
        } = wanted
        {
            let kinds = self.viewers.may_offer(self.id, kinds);
            if !kinds.is_empty() {
                self.paste(Copying::Offer(number, kinds), is_new);
            }
            return Ok(None);
        }
        // Their client has asked before it knew the rules.
        let rules = (self.viewers.clipping_rules(self.id)).filter(|rules| rules.on_server());
        let Some(rules) = rules else {
            return Err("You don't have permission to keep a clipboard history here".into());
        };
        // A sealed one can also be opened to make it an open one, and the other way around.
        let may_collect = |is_sealed| {
            if is_sealed {
                rules.certificate
            } else {
                rules.sign_in
            }
        };
        const NOT_LIKE_THIS: &str = "Your administrator doesn't allow this kind of history";
        let mut has_changed = true;
        match wanted {
            Wanted::List => {
                // Another desktop can have changed them.
                self.viewers.tell_clipping_rules();
                if !std::mem::replace(&mut self.has_opened, true) {
                    self.viewers.note_clippings(self.id, "opened");
                }
                let mut clippings = shelf.list();
                clippings.retain(|clipping| self.viewers.may_have(self.id, clipping));
                return Ok(Some(Told::List {
                    clippings,
                    groups: shelf.groups(),
                    holders: shelf.holders(),
                }));
            }
            Wanted::Get { piece, ids } => {
                for id in ids {
                    let may = !matches!(piece, Piece::Face | Piece::Body)
                        || self.find(shelf, &id).is_ok();
                    let data = may.then(|| shelf.read(piece, &id)).flatten();
                    let told = Told::Piece { piece, id };
                    self.tell(&told, &data.unwrap_or_default());
                }
                return Ok(None);
            }
            Wanted::GetPart { id, start } => {
                self.find(shelf, &id)?;
                if start == 0 || self.body.as_ref().is_none_or(|(known, _)| *known != id) {
                    let body = shelf.read(Piece::Body, &id).unwrap_or_default();
                    self.body = Some((id.clone(), body));
                }
                let body = self.body.as_ref().map_or(&[][..], |(_, body)| body);
                let rest = usize::try_from(start)
                    .ok()
                    .and_then(|start| body.get(start..));
                let rest = rest.unwrap_or_default();
                let size = body.len() as u64;
                let is_last = rest.len() <= PART;
                self.tell(
                    &Told::Part { id, start, size },
                    &rest[..rest.len().min(PART)],
                );
                if is_last {
                    self.body = None;
                }
                return Ok(None);
            }
            Wanted::Part { id, start, .. } => {
                let before = match self.arriving.take() {
                    Some((known, before)) if known == id => before,
                    _ => Some(Vec::new()),
                };
                let fits = |body: &Vec<u8>| {
                    body.len() as u64 == start && body.len() + data.len() <= LARGEST
                };
                let body = before.filter(fits).map(|mut body| {
                    body.extend(data);
                    body
                });
                self.arriving = Some((id, body));
                return Ok(None);
            }
            Wanted::Save {
                clipping,
                into,
                before,
            } => {
                let body = self.arriving.take().filter(|(id, _)| *id == clipping.id);
                let body = body.map(|(_, body)| body.ok_or("A part of this card is missing"));
                let body = body.transpose()?;
                let is_sealed = into == Target::Sealed;
                if data.len() > MOST_IN_FACE || into != Target::Next && !may_collect(is_sealed) {
                    return Err(NOT_LIKE_THIS.into());
                }
                let before = match into {
                    Target::Next => Some(self.find(shelf, &before)?),
                    _ => shelf.find(&clipping.id),
                };
                let clipping = self.stamped(clipping, before);
                shelf.save(into, &clipping, data, body.as_deref())?;
            }
            Wanted::Put { piece, id, into } => {
                if data.len() > MOST_IN_FACE || !matches!(piece, Piece::Icon | Piece::Group) {
                    return Err("This is too large".into());
                }
                shelf.put(into, piece, &id, data)?;
                has_changed = into != Target::Next;
            }
            Wanted::Delete { ids } => shelf.delete(&ids),
            Wanted::DeleteGroup { id } => shelf.delete_group(&id),
            Wanted::Clear => {
                shelf.clear()?;
                self.viewers.note_clippings(self.id, "cleared");
            }
            Wanted::Set { is_on, days } => {
                shelf.set(is_on, days)?;
                let what = if is_on { "turned on" } else { "turned off" };
                self.viewers.note_clippings(self.id, what);
                self.viewers.tell_clipping_rules();
            }
            Wanted::Begin { is_sealed, holders } => {
                if !may_collect(is_sealed) {
                    return Err(NOT_LIKE_THIS.into());
                }
                shelf.begin(is_sealed, holders)?;
                has_changed = false;
            }
            Wanted::Turn => {
                shelf.turn()?;
                let what = if shelf.settings().is_sealed {
                    "locked with a certificate"
                } else {
                    "unlocked with the sign-in"
                };
                self.viewers.note_clippings(self.id, what);
                self.viewers.tell_clipping_rules();
            }
            Wanted::Ask { mut holder } => {
                holder.wrapped.clear();
                shelf.hold(holder, true)?;
            }
            Wanted::Hold { holder } => {
                shelf.hold(holder, false)?;
                self.viewers.note_clippings(self.id, "devices changed");
            }
            Wanted::Paste { id } => {
                let things = self.things(shelf, &id)?;
                let sizes = things.iter();
                let mut sizes = sizes.map(|(kind, data)| (*kind, data.len() as u64));
                if sizes.all(|(kind, bytes)| self.viewers.may_paste(self.id, kind, bytes)) {
                    for (kind, data) in &things {
                        self.viewers.has_pasted(self.id, *kind, data.len());
                    }
                    self.paste(Copying::Things(things), false);
                }
                has_changed = false;
            }
            Wanted::Start { .. } | Wanted::PasteOffer { .. } | Wanted::Secret { .. } => {
                return Ok(None);
            }
        }
        if has_changed {
            self.viewers.clippings_changed();
        }
        Ok(Some(Told::Done))
    }

    /// Fails if it is gone, or if its desktop doesn't let this person have it.
    fn find(&self, shelf: &Shelf, id: &str) -> Result<Clipping, String> {
        let found = shelf.find(id);
        let found = found.filter(|clipping| self.viewers.may_have(self.id, clipping));
        found.ok_or_else(|| "This card is gone".into())
    }

    fn things(&self, shelf: &Shelf, id: &str) -> Result<Things, String> {
        self.find(shelf, id)?;
        let read = || {
            let face: Face = serde_json::from_slice(&shelf.read(Piece::Face, id)?).ok()?;
            parts_of(&shelf.read(Piece::Body, id)?, &face.parts)
        };
        read().ok_or_else(|| "This card is damaged".into())
    }

    /// Which desktop it comes from isn't up to the client, because the policies ask for that.
    fn stamped(&self, clipping: Clipping, before: Option<Clipping>) -> Clipping {
        let (display, name) = match before {
            Some(before) => (before.display, before.name),
            None => self.viewers.this_desktop(),
        };
        Clipping {
            display,
            name,
            ..clipping
        }
    }

    /// Puts it on the desktop's clipboard, and presses the keys for that.
    fn paste(&self, what: Copying, is_new: bool) {
        let pasting = self.clipboard.paste(self.id, what, is_new);
        let Some(in_terminal) = Handle::current().block_on(pasting) else {
            return;
        };
        if self.viewers.may_control(self.id) {
            let _ = self.input.send(Input::Paste { in_terminal });
        }
    }
}
