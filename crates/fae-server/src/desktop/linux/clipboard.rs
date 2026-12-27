//! The desktop's clipboard, between the apps there and the people who are connected.
//!
//! In X11 the clipboard has nothing in it, only an owner, who gives it to whoever asks. So this
//! is an app like all others: it asks for what other apps copy, and answers for what people
//! bring along. What someone has copied at home stays there until something here pastes it.

use super::in_front::InFront;
use super::viewers::Viewers;
use super::x_display::XDisplay;
use crate::desktop::clippings::{CopiedFrom, TERMINAL};
use fae_protocol::{CopiedPart, Gathering, Kind};
use std::error::Error;
use std::time::Duration;
use tokio::io::unix::AsyncFd;
use tokio::sync::{mpsc, oneshot};
use tokio::time::{Instant, sleep_until};
use x11rb::connection::{Connection, RequestConnection};
use x11rb::protocol::Event;
use x11rb::protocol::xfixes::{ConnectionExt as _, SelectionEventMask};
use x11rb::protocol::xproto::{
    Atom, AtomEnum, ConnectionExt, CreateWindowAux, EventMask, PropMode, Property,
    SELECTION_NOTIFY_EVENT, SelectionNotifyEvent, SelectionRequestEvent, Window, WindowClass,
};
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as _;
use x11rb::{COPY_DEPTH_FROM_PARENT, COPY_FROM_PARENT, CURRENT_TIME, NONE};

type Result<T> = std::result::Result<T, Box<dyn Error>>;

/// How long an app here waits for the next part of something from someone's computer.
const PATIENCE: Duration = Duration::from_secs(5);

/// How long someone's next key waits until the desktop knows that they have copied something.
const MOMENT: Duration = Duration::from_millis(300);

/// How much goes to the display in one request.
const AT_ONCE: usize = 1 << 20;

x11rb::atom_manager! {
    Atoms:
    AtomsCookie {
        CLIPBOARD,
        TARGETS,
        UTF8_STRING,
        STRING,
        TEXT,
        PLAIN: b"text/plain;charset=utf-8",
        HTML: b"text/html",
        PNG: b"image/png",
        INCR,
        FAE_COPIED,
        // Password managers have it, whichever desktop they were made for.
        SECRET: b"x-kde-passwordManagerHint",
    }
}

impl Atoms {
    /// What apps can ask for to get something of this kind. The first is the best.
    fn targets(&self, kind: Kind) -> Vec<Atom> {
        match kind {
            Kind::Text => vec![self.UTF8_STRING, self.PLAIN, self.TEXT, self.STRING],
            Kind::RichText => vec![self.HTML],
            Kind::Image => vec![self.PNG],
        }
    }

    fn kind(&self, target: Atom) -> Option<Kind> {
        let kinds = [Kind::Text, Kind::RichText, Kind::Image];
        let mut kinds = kinds.into_iter();
        kinds.find(|kind| self.targets(*kind).contains(&target))
    }
}

/// What someone who is connected does.
enum Change {
    /// They have copied something, and can be asked for it.
    Offer {
        by: u64,
        what: Copying,
        /// It isn't for a history: it is a secret, or comes from there.
        is_noted: bool,
        done: oneshot::Sender<()>,
    },
    /// The same for something that apps paste right away. Then they hear whether a terminal is in
    /// front.
    Paste {
        by: u64,
        what: Copying,
        done: oneshot::Sender<bool>,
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

/// What someone brings along.
pub enum Copying {
    /// They can be asked for it, with this number.
    Offer(u64, Vec<Kind>),
    /// It is here already.
    Things(Vec<(Kind, Vec<u8>)>),
}

/// Copies lead to the same clipboard.
#[derive(Clone)]
pub struct Clipboard(mpsc::UnboundedSender<Change>);

impl Clipboard {
    pub fn start(display: XDisplay, viewers: Viewers) -> std::io::Result<Self> {
        let (send, changes) = mpsc::unbounded_channel();
        std::thread::Builder::new()
            .name("clipboard".into())
            .spawn(move || {
                let runtime = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build();
                let ran = runtime.map_err(Into::into).and_then(|runtime| {
                    runtime.block_on(async { App::connect(&display, viewers)?.run(changes).await })
                });
                // It usually ends like this, when the desktop does.
                if let Err(reason) = ran {
                    log!("The clipboard ended: {reason}");
                }
            })?;
        Ok(Self(send))
    }

    /// Waits until apps would get it, because the next key may paste it.
    pub async fn offer(&self, by: u64, what: Copying, is_secret: bool) {
        let (done, is_done) = oneshot::channel();
        let offer = Change::Offer {
            by,
            what,
            is_noted: is_secret,
            done,
        };
        if self.0.send(offer).is_ok() {
            let _ = tokio::time::timeout(MOMENT, is_done).await;
        }
    }

    /// The same for something from a history that they paste now. Returns whether a terminal is in
    /// front, or none if this didn't work.
    pub async fn paste(&self, by: u64, what: Copying) -> Option<bool> {
        let (done, is_done) = oneshot::channel();
        self.0.send(Change::Paste { by, what, done }).ok()?;
        tokio::time::timeout(PATIENCE, is_done).await.ok()?.ok()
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

/// What someone has on their computer, and this gives to apps here.
struct Offered {
    by: u64,
    number: u64,
    kinds: Vec<Kind>,
    have: Vec<(Kind, Vec<u8>)>,
    coming: Vec<Gathering>,
    /// These apps wait for something that is coming.
    waiting: Vec<(Kind, SelectionRequestEvent)>,
    until: Option<Instant>,
    since: Instant,
    /// Whether an app has pasted it.
    is_pasted: bool,
    /// Whether the history has it, or must not.
    is_noted: bool,
}

impl Offered {
    fn new(by: u64, what: Copying, is_noted: bool) -> Self {
        let (number, kinds, have) = match what {
            Copying::Offer(number, kinds) => (number, kinds, Vec::new()),
            Copying::Things(things) => (0, things.iter().map(|(kind, _)| *kind).collect(), things),
        };
        Self {
            by,
            number,
            kinds,
            have,
            coming: Vec::new(),
            waiting: Vec::new(),
            until: None,
            since: Instant::now(),
            is_pasted: false,
            is_noted,
        }
    }
}

/// What is read from the app here that has the clipboard.
struct Reading {
    /// What that app was asked for.
    target: Atom,
    left: Vec<Kind>,
    /// It can be a secret, and nobody has asked about that yet.
    may_be_secret: bool,
    is_secret: bool,
    from: CopiedFrom,
    have: Vec<(Kind, Vec<u8>)>,
    /// What has arrived so far of something that comes in parts.
    parts: Option<Vec<u8>>,
    too_large: Option<Kind>,
}

struct App {
    connection: RustConnection,
    atoms: Atoms,
    window: Window,
    viewers: Viewers,
    /// None while another app has the clipboard.
    offered: Option<Offered>,
    reading: Option<Reading>,
    in_front: InFront,
}

impl App {
    fn connect(display: &XDisplay, viewers: Viewers) -> Result<Self> {
        let connection = display.connect()?;
        let atoms = Atoms::new(&connection)?.reply()?;
        let window = connection.generate_id()?;
        let root = connection.setup().roots[0].root;
        connection.create_window(
            COPY_DEPTH_FROM_PARENT,
            window,
            root,
            0,
            0,
            1,
            1,
            0,
            WindowClass::INPUT_ONLY,
            COPY_FROM_PARENT,
            &CreateWindowAux::new().event_mask(EventMask::PROPERTY_CHANGE),
        )?;
        connection.xfixes_query_version(5, 0)?.reply()?;
        let changes = SelectionEventMask::SET_SELECTION_OWNER;
        connection.xfixes_select_selection_input(window, atoms.CLIPBOARD, changes)?;
        // Otherwise a large text wouldn't fit in one request.
        connection.prefetch_maximum_request_bytes();
        connection.flush()?;
        Ok(Self {
            connection,
            atoms,
            window,
            viewers,
            offered: None,
            reading: None,
            in_front: InFront::new(display.clone()),
        })
    }

    async fn run(mut self, mut changes: mpsc::UnboundedReceiver<Change>) -> Result<()> {
        // A copy of the descriptor, so that waiting for it doesn't borrow the connection.
        let socket = rustix::io::fcntl_dupfd_cloexec(self.connection.stream(), 0)?;
        // SAFETY: it is open, and nothing else has this copy of it.
        let socket = unsafe { AsyncFd::register(socket) }?;
        loop {
            // Requests can also have brought events along.
            while let Some(event) = self.connection.poll_for_event()? {
                self.handle(event)?;
            }
            self.connection.flush()?;
            let until = self.offered.as_ref().and_then(|offered| offered.until);
            tokio::select! {
                ready = socket.readable() => ready?.clear_ready(),
                change = changes.recv() => match change {
                    Some(change) => self.change(change)?,
                    None => return Ok(()),
                },
                () = sleep_until(until.unwrap_or_else(Instant::now)), if until.is_some() => {
                    self.give_up(None)?;
                }
            }
        }
    }

    fn change(&mut self, change: Change) -> Result<()> {
        match change {
            Change::Offer {
                by,
                what,
                is_noted,
                done,
            } => {
                self.own(Offered::new(by, what, is_noted))?;
                let _ = done.send(());
                Ok(())
            }
            Change::Paste { by, what, done } => {
                let in_terminal = self.in_front.now().kind == TERMINAL;
                self.own(Offered::new(by, what, true))?;
                if in_terminal {
                    // Some paste what was selected last instead.
                    self.take(AtomEnum::PRIMARY.into())?;
                }
                let _ = done.send(in_terminal);
                Ok(())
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

    fn own(&mut self, offered: Offered) -> Result<()> {
        self.give_up(None)?;
        self.offered = Some(offered);
        self.take(self.atoms.CLIPBOARD)
    }

    fn take(&self, selection: Atom) -> Result<()> {
        let owned = (self.connection).set_selection_owner(self.window, selection, CURRENT_TIME)?;
        Ok(owned.check()?)
    }

    /// Adds a part to what is coming, and gives it to apps once it is whole.
    fn gather(&mut self, from: u64, part: &CopiedPart) -> Result<()> {
        let Some(offered) = &mut self.offered else {
            return Ok(());
        };
        // Only from the one who was asked.
        let place = offered.coming.iter().position(|one| one.is_about(part));
        let Some(place) = place.filter(|_| offered.by == from) else {
            return Ok(());
        };
        let is_first = part.start == 0;
        let may = !is_first || part.size == 0 || self.viewers.may_paste(from, part.kind, part.size);
        if !may || !offered.coming[place].add(part) {
            offered.kinds.retain(|kind| *kind != part.kind);
            self.give_up(Some(part.kind))?;
            return self.note();
        }
        if !offered.coming[place].is_whole() {
            offered.until = Some(Instant::now() + PATIENCE);
            while let Some(want) = offered.coming[place].want() {
                self.viewers.want_copied(from, want);
            }
            return Ok(());
        }
        let data = offered.coming.remove(place).data;
        self.viewers.has_pasted(from, part.kind, data.len());
        let is_it = |waiting: &mut (Kind, _)| waiting.0 == part.kind;
        let waiting: Vec<_> = offered.waiting.extract_if(.., is_it).collect();
        if offered.waiting.is_empty() {
            offered.until = None;
        }
        // Whatever else pastes it gets the same.
        offered.have.push((part.kind, data));
        for (_, request) in waiting {
            self.give(&request, part.kind)?;
        }
        self.note()
    }

    /// Adds what someone has pasted to their history. An app takes only one kind, so this asks for
    /// the others first.
    fn note(&mut self) -> Result<()> {
        let Some(offered) = &mut self.offered else {
            return Ok(());
        };
        if !offered.is_pasted || offered.is_noted {
            return Ok(());
        }
        let is_here = |kind: &Kind| offered.have.iter().any(|(one, _)| one == kind);
        let missing: Vec<_> = (offered.kinds.iter().copied())
            .filter(|kind| !is_here(kind))
            .collect();
        if missing.is_empty() {
            offered.is_noted = true;
            (self.viewers).remember_pasted(offered.by, offered.number, &offered.have);
        }
        for kind in missing {
            self.fetch(kind);
        }
        Ok(())
    }

    /// Asks whoever has it for this kind. Returns whether it comes.
    fn fetch(&mut self, kind: Kind) -> bool {
        let Some(offered) = &mut self.offered else {
            return false;
        };
        if !offered.coming.iter().any(|coming| coming.kind == kind) {
            let mut coming = Gathering::new(offered.number, kind);
            let asked = coming.want();
            if asked.is_none_or(|want| !self.viewers.want_copied(offered.by, want)) {
                // They have left.
                return false;
            }
            offered.coming.push(coming);
        }
        true
    }

    /// Tells apps that still wait that there is nothing of this kind, or nothing at all.
    fn give_up(&mut self, kind: Option<Kind>) -> Result<()> {
        let Some(offered) = &mut self.offered else {
            return Ok(());
        };
        let is_it = |one: Kind| kind.is_none_or(|kind| one == kind);
        offered.coming.retain(|coming| !is_it(coming.kind));
        let waiting: Vec<_> = (offered.waiting)
            .extract_if(.., |(kind, _)| is_it(*kind))
            .collect();
        if offered.waiting.is_empty() {
            offered.until = None;
        }
        for (_, request) in waiting {
            self.answer(&request, NONE)?;
        }
        Ok(())
    }

    fn handle(&mut self, event: Event) -> Result<()> {
        match event {
            Event::XfixesSelectionNotify(event) => {
                if event.owner != self.window && event.owner != NONE {
                    self.reading = Some(Reading {
                        target: self.atoms.TARGETS,
                        left: Vec::new(),
                        may_be_secret: false,
                        is_secret: false,
                        from: CopiedFrom::look(&mut self.in_front),
                        have: Vec::new(),
                        parts: None,
                        too_large: None,
                    });
                    self.ask()?;
                }
            }
            Event::SelectionNotify(event) => {
                let reading = self.reading.as_mut();
                // An app that had the clipboard before can still answer.
                let Some(reading) = reading.filter(|reading| reading.target == event.target) else {
                    return Ok(());
                };
                if event.property != NONE {
                    return self.read(true);
                }
                if event.target == self.atoms.TARGETS {
                    // Some old apps don't say what they have.
                    reading.left.push(Kind::Text);
                }
                self.read_next()?;
            }
            Event::PropertyNotify(event)
                if event.atom == self.atoms.FAE_COPIED
                    && event.state == Property::NEW_VALUE
                    && (self.reading.as_ref()).is_some_and(|reading| reading.parts.is_some()) =>
            {
                self.read(false)?;
            }
            Event::SelectionClear(event) if event.selection == self.atoms.CLIPBOARD => {
                self.give_up(None)?;
                self.offered = None;
            }
            Event::SelectionRequest(request) => self.serve(request)?,
            Event::Error(reason) => {
                // For example because an app has gone that asked for something.
                log!("The clipboard had a problem: {reason:?}");
            }
            _ => {}
        }
        Ok(())
    }

    /// Asks the app that has the clipboard for something.
    fn ask(&self) -> Result<()> {
        if let Some(reading) = &self.reading {
            self.connection.convert_selection(
                self.window,
                self.atoms.CLIPBOARD,
                reading.target,
                self.atoms.FAE_COPIED,
                CURRENT_TIME,
            )?;
        }
        Ok(())
    }

    /// Goes on with the next kind, or passes on what was copied if this was the last one.
    fn read_next(&mut self) -> Result<()> {
        let Some(mut reading) = self.reading.take() else {
            return Ok(());
        };
        if std::mem::take(&mut reading.may_be_secret) {
            reading.target = self.atoms.SECRET;
            // Until it says that it isn't.
            reading.is_secret = true;
            self.reading = Some(reading);
            return self.ask();
        }
        if let Some(kind) = reading.left.pop() {
            reading.target = self.atoms.targets(kind)[0];
            self.reading = Some(reading);
            return self.ask();
        }
        if !reading.have.is_empty() || reading.too_large.is_some() {
            let from = (!reading.is_secret).then_some(&reading.from);
            (self.viewers).copy_out(reading.have, reading.too_large, from);
        }
        Ok(())
    }

    /// Reads what an app has answered, or the next part of it.
    fn read(&mut self, is_first: bool) -> Result<()> {
        let Some(reading) = &mut self.reading else {
            return Ok(());
        };
        let kind = self.atoms.kind(reading.target);
        // The list of what there is comes first, and is short.
        let limit = kind.map_or(AT_ONCE, Kind::most);
        let read = self
            .connection
            .get_property(
                false,
                self.window,
                self.atoms.FAE_COPIED,
                AtomEnum::ANY,
                0,
                // In units of four bytes, and enough to see that something is too large.
                (limit / 4 + 1) as u32,
            )?
            .reply()?;
        // Deleting it tells the app to go on. What is too large isn't read to the end, so
        // reading it doesn't do this.
        self.connection
            .delete_property(self.window, self.atoms.FAE_COPIED)?;
        if is_first && read.type_ == self.atoms.INCR {
            reading.parts = Some(Vec::new());
            return Ok(());
        }
        let is_last = reading.parts.is_none() || read.value.is_empty();
        if reading.target == self.atoms.SECRET {
            reading.is_secret = read.value.starts_with(b"secret");
            return self.read_next();
        }
        let Some(kind) = kind else {
            let targets: Vec<_> = read.value32().into_iter().flatten().collect();
            reading.may_be_secret = targets.contains(&self.atoms.SECRET);
            reading.left = offers(&self.atoms, &targets);
            return self.read_next();
        };
        let mut data = reading.parts.take().unwrap_or_default();
        data.extend(&read.value);
        if data.len() > limit || read.bytes_after > 0 {
            reading.too_large = Some(kind);
            data.clear();
        }
        if !is_last {
            reading.parts = Some(data);
            return Ok(());
        }
        if reading.too_large != Some(kind)
            && let Some(data) = clean(kind, data)
        {
            reading.have.push((kind, data));
        }
        self.read_next()
    }

    /// Gives an app here what it wants, once it is there.
    fn serve(&mut self, request: SelectionRequestEvent) -> Result<()> {
        let Some(offered) = &mut self.offered else {
            return self.answer(&request, NONE);
        };
        if request.target == self.atoms.TARGETS {
            let kinds = offered.kinds.iter();
            let targets: Vec<_> = kinds
                .flat_map(|kind| self.atoms.targets(*kind))
                .chain([self.atoms.TARGETS])
                .collect();
            let property = place(&request);
            self.connection.change_property32(
                PropMode::REPLACE,
                request.requestor,
                property,
                AtomEnum::ATOM,
                &targets,
            )?;
            return self.answer(&request, property);
        }
        let kind = self.atoms.kind(request.target);
        let Some(kind) = kind.filter(|kind| offered.kinds.contains(kind)) else {
            return self.answer(&request, NONE);
        };
        offered.is_pasted |= self
            .viewers
            .has_used_since(offered.by, offered.since.into_std());
        if offered.have.iter().any(|(one, _)| *one == kind) {
            self.give(&request, kind)?;
            return self.note();
        }
        if !self.fetch(kind) {
            return self.answer(&request, NONE);
        }
        if let Some(offered) = &mut self.offered {
            offered.waiting.push((kind, request));
            (offered.until).get_or_insert_with(|| Instant::now() + PATIENCE);
        }
        self.note()
    }

    fn give(&self, request: &SelectionRequestEvent, kind: Kind) -> Result<()> {
        let mut have = self.offered.iter().flat_map(|offered| &offered.have);
        let Some((_, data)) = have.find(|(one, _)| *one == kind) else {
            return self.answer(request, NONE);
        };
        let property = place(request);
        let atoms = &self.atoms;
        // `TEXT` lets this side choose, and `STRING` is Latin-1.
        let latin: Vec<u8>;
        let (kind, data) = if request.target == atoms.STRING {
            let text = String::from_utf8_lossy(data);
            latin = text
                .chars()
                .map(|letter| u8::try_from(u32::from(letter)).unwrap_or(b'?'))
                .collect();
            (atoms.STRING, &latin)
        } else if request.target == atoms.TEXT {
            (atoms.UTF8_STRING, data)
        } else {
            (request.target, data)
        };
        let mut mode = PropMode::REPLACE;
        for part in data.chunks(AT_ONCE) {
            self.connection
                .change_property8(mode, request.requestor, property, kind, part)?;
            mode = PropMode::APPEND;
        }
        self.answer(request, property)
    }

    /// Says where the answer is, or that there is none.
    fn answer(&self, request: &SelectionRequestEvent, property: Atom) -> Result<()> {
        let event = SelectionNotifyEvent {
            response_type: SELECTION_NOTIFY_EVENT,
            sequence: 0,
            time: request.time,
            requestor: request.requestor,
            selection: request.selection,
            target: request.target,
            property,
        };
        self.connection
            .send_event(false, request.requestor, EventMask::NO_EVENT, event)?;
        self.connection.flush()?;
        Ok(())
    }
}

/// What to read from an app that has these, the last one first. Some draw an image of every
/// text, which nobody needs and can take long.
fn offers(atoms: &Atoms, targets: &[Atom]) -> Vec<Kind> {
    let has = |kind| {
        let ways = atoms.targets(kind);
        targets.iter().any(|target| ways.contains(target))
    };
    if has(Kind::Text) {
        let rich = has(Kind::RichText).then_some(Kind::RichText);
        rich.into_iter().chain([Kind::Text]).collect()
    } else {
        has(Kind::Image)
            .then_some(Kind::Image)
            .into_iter()
            .collect()
    }
}

/// None if it isn't what the app says, or there is nothing in it.
fn clean(kind: Kind, data: Vec<u8>) -> Option<Vec<u8>> {
    let data = match kind {
        Kind::Image => data,
        Kind::Text => String::from_utf8(data).ok()?.into_bytes(),
        // Some apps write HTML in UTF-16, or put a zero at the end.
        Kind::RichText => {
            let html = if let Some(wide) = data.strip_prefix(&[0xff, 0xfe]) {
                let (letters, _) = wide.as_chunks();
                let letters: Vec<_> = letters.iter().map(|two| u16::from_le_bytes(*two)).collect();
                String::from_utf16(&letters).ok()?
            } else {
                String::from_utf8(data).ok()?
            };
            html.trim_end_matches('\0').as_bytes().to_owned()
        }
    };
    (!data.is_empty()).then_some(data)
}

/// Where an app wants its answer. Very old ones leave that open.
fn place(request: &SelectionRequestEvent) -> Atom {
    if request.property == NONE {
        request.target
    } else {
        request.property
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn html_can_come_in_different_ways() {
        let clean = |data: &[u8]| clean(Kind::RichText, data.to_vec());
        let wide = b"\xff\xfe<\0b\0>\0\xe4\0";
        assert_eq!(clean(wide).unwrap(), "<b>\u{e4}".as_bytes());
        assert_eq!(clean(b"<b>\0").unwrap(), b"<b>");
        assert_eq!(clean(b"\xff<b>"), None);
        assert_eq!(clean(b"\0"), None);
    }
}
