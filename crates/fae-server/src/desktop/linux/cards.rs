//! Smart cards for the apps in the desktop. They look for a socket that belongs to `pcscd`, which
//! needs root. This answers in its place, so that they use the readers of the people who are
//! connected. Everything on the socket has the layout of pcsc-lite.

use super::sockets::{Served, name_of};
use super::viewers::{Answer, Reader, Viewers};
use fae_protocol::{CardAction, CardCall};
use object::{Object, ObjectSection};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::io;
use std::path::Path;
use std::process::Command;
use std::rc::Rc;
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::unix::{OwnedReadHalf, OwnedWriteHalf};
use tokio::net::{UnixListener, UnixStream};
use tokio::sync::mpsc;
use tokio::time::Instant;

/// Programs speak one of these since 2013.
const MAJOR: u32 = 4;
const MINORS: std::ops::RangeInclusive<u32> = 3..=6;
/// From this one on, they ask for the readers when they wait.
const ASKS: u32 = 6;

/// How long the first app waits for people to say which readers they have.
const PATIENCE: Duration = Duration::from_secs(2);

/// How many readers apps have room for. They wait until they have got all of them, and until version
/// 6 there is no message that says how many. Red Hat has changed it for theirs.
const READERS: usize = 16;
const READERS_IN_RED_HAT: usize = 48;
/// What each takes up.
const READER: usize = 184;

/// The largest command or answer that a card can have.
const LARGEST: usize = (1 << 16) + 12;
/// The same for attributes.
const LARGEST_ATTRIBUTE: usize = 264;

const DONE: u32 = 0;
const CANCELLED: u32 = 0x8010_0002;
const INVALID_HANDLE: u32 = 0x8010_0003;
const TOO_LITTLE_ROOM: u32 = 0x8010_0008;
const UNKNOWN_READER: u32 = 0x8010_0009;
const UNAVAILABLE: u32 = 0x8010_0017;
const SERVICE_STOPPED: u32 = 0x8010_001e;

/// What to do with a card that an app has left alone: nothing, or a reset.
const LEAVE: u32 = 0;
const RESET: u32 = 1;

/// Answers until it is dropped.
pub struct Cards {
    served: Served,
}

impl Cards {
    /// `folder` is one that only this person can open.
    pub fn start(folder: &Path, viewers: Viewers) -> io::Result<Self> {
        let serve = |listener| async {
            let office = Office {
                viewers,
                since: Cell::default(),
                next: Cell::new(1),
                moves: Cell::default(),
                apps: RefCell::default(),
                protocols: RefCell::default(),
            };
            Rc::new(office).accept(listener).await;
        };
        Ok(Self {
            served: Served::start(folder, "cards", serve)?,
        })
    }

    /// Tells the apps that `command` starts about it.
    pub fn prepare(&self, command: &mut Command) {
        command.env("PCSCLITE_CSOCK_NAME", self.served.path());
    }
}

struct Office {
    viewers: Viewers,
    /// When the first app looked for cards.
    since: Cell<Option<Instant>>,
    /// The next number for an app or a card.
    next: Cell<u32>,
    /// How often readers have come or gone.
    moves: Cell<u32>,
    apps: RefCell<HashMap<u32, Rc<App>>>,
    /// How to talk to the card in each reader, as the last app that connected to it found out.
    protocols: RefCell<HashMap<String, u32>>,
}

/// A connection of one. Those that use cards in several threads have several.
struct App {
    /// Whether it waits for something to happen with the readers.
    waits: Cell<bool>,
    /// With what it gets for that.
    news: mpsc::UnboundedSender<u32>,
}

impl App {
    /// Returns whether it has waited.
    fn wake(&self, result: u32) -> bool {
        let has_waited = self.waits.replace(false);
        if has_waited {
            // It may be about to go.
            let _ = self.news.send(result);
        }
        has_waited
    }
}

impl Office {
    async fn accept(self: Rc<Self>, listener: UnixListener) {
        while let Ok((stream, _)) = listener.accept().await {
            let office = Rc::clone(&self);
            tokio::task::spawn_local(async move {
                let number = office.number();
                let (news, heard) = mpsc::unbounded_channel();
                let app = Rc::new(App {
                    waits: Cell::new(false),
                    news,
                });
                office.apps.borrow_mut().insert(number, Rc::clone(&app));
                let name = name_of(&stream).unwrap_or_else(|| "An app".into());
                let room = room_of(&stream).unwrap_or(READERS);
                let (from, to) = stream.into_split();
                let mut desk = Desk {
                    office: Rc::clone(&office),
                    number,
                    app,
                    name,
                    minor: *MINORS.end(),
                    room,
                    from: BufReader::new(from),
                    to,
                    cards: HashMap::new(),
                };
                // Apps go whenever they want.
                let _ = desk.serve(heard).await;
                desk.leave_cards();
                office.apps.borrow_mut().remove(&number);
            });
        }
    }

    fn number(&self) -> u32 {
        let number = self.next.get();
        // Apps take a negative one for an error, and zero for none.
        self.next.set(if number == i32::MAX as u32 {
            1
        } else {
            number + 1
        });
        number
    }

    /// An app wants to know about readers. The first time, people have to be asked for theirs.
    async fn open(self: &Rc<Self>) {
        let since = self.since.get().unwrap_or_else(|| {
            self.since.set(Some(Instant::now()));
            tokio::task::spawn_local(Rc::clone(self).watch());
            Instant::now()
        });
        let mut changed = self.viewers.want_cards();
        let known = async { while !self.viewers.readers().1 && changed.changed().await.is_ok() {} };
        let _ = tokio::time::timeout_at(since + PATIENCE, known).await;
    }

    /// Tells apps when something about the readers changes.
    async fn watch(self: Rc<Self>) {
        let mut changed = self.viewers.want_cards();
        let mut known = self.viewers.readers().0;
        while changed.changed().await.is_ok() {
            let readers = self.viewers.readers().0;
            if readers == known {
                continue;
            }
            self.protocols.borrow_mut().retain(|name, _| {
                let about = |all: &[Reader]| {
                    let one = all.iter().find(|reader| reader.name == *name);
                    one.map(|reader| reader.about.clone())
                };
                about(&readers) == about(&known)
            });
            let names = |all: &[Reader]| -> Vec<String> {
                all.iter().map(|reader| reader.name.clone()).collect()
            };
            if names(&readers) != names(&known) {
                self.moves.set(self.moves.get().wrapping_add(1));
            }
            known = readers;
            for app in self.apps.borrow().values() {
                app.wake(DONE);
            }
        }
    }

    fn readers(&self, room: usize) -> Vec<u8> {
        let (readers, _) = self.viewers.readers();
        let protocols = self.protocols.borrow();
        let mut all = vec![0; room * READER];
        for (room, reader) in all.as_chunks_mut::<READER>().0.iter_mut().zip(&readers) {
            let protocol = protocols.get(&reader.name);
            describe(reader, protocol.copied().unwrap_or_default(), room);
        }
        all
    }
}

/// How many readers an app has room for. Its library reserves memory for them.
fn room_of(stream: &UnixStream) -> Option<usize> {
    let process = stream.peer_cred().ok()?.pid()?;
    let parts = std::fs::read_to_string(format!("/proc/{process}/maps")).ok()?;
    let files = parts
        .lines()
        .filter_map(|line| line.find('/').map(|at| &line[at..]));
    let mut libraries: Vec<&str> = files.filter(|file| file.contains("/libpcsclite")).collect();
    libraries.dedup();
    let reserved = libraries.into_iter().filter_map(|library| {
        let file = std::fs::read(library).ok()?;
        let file = object::File::parse(&*file).ok()?;
        Some(file.section_by_name(".bss")?.size() as usize)
    });
    let is_large = reserved.max()? >= READERS_IN_RED_HAT * READER;
    Some(if is_large {
        READERS_IN_RED_HAT
    } else {
        READERS
    })
}

/// Writes down a reader in the way that apps read it.
fn describe(reader: &Reader, protocol: u32, room: &mut [u8]) {
    let is = |state: u32| reader.state & state != 0;
    let state = if !is(0x20) {
        0x02 // There is no card.
    } else if is(0x200) {
        0x04 | 0x08 // The card says nothing.
    } else if is(0x400) {
        0x04 // It has no power.
    } else {
        0x04 | 0x10 | 0x20
    };
    let sharing = match () {
        () if is(0x80) => -1_i32,
        () if is(0x100) => 1,
        () => 0,
    };
    room[..reader.name.len()].copy_from_slice(reader.name.as_bytes());
    room[140..140 + reader.about.len()].copy_from_slice(&reader.about);
    let numbers = [
        (128, reader.state >> 16),
        (132, state),
        (136, sharing.cast_unsigned()),
        (176, reader.about.len() as u32),
        (180, protocol),
    ];
    for (place, number) in numbers {
        room[place..place + 4].copy_from_slice(&number.to_le_bytes());
    }
}

/// A message from an app. The answer is the same one with some numbers changed.
struct Form(Vec<u8>);

impl Form {
    fn get(&self, place: usize) -> u32 {
        let bytes = self.0[place..place + 4].try_into();
        bytes.map(u32::from_le_bytes).unwrap_or_default()
    }

    fn set(&mut self, place: usize, number: u32) {
        self.0[place..place + 4].copy_from_slice(&number.to_le_bytes());
    }
}

/// How large each one is, by its number.
fn size_of(command: u32) -> Option<usize> {
    Some(match command {
        0x01 | 0x06 | 0x08 | 0x11 => 12,
        0x02 | 0x07 | 0x0b | 0x0d => 8,
        0x04 => 152,
        0x05 | 0x0a => 24,
        0x09 => 32,
        0x0f | 0x10 => 16 + LARGEST_ATTRIBUTE,
        0x12..=0x17 => 0,
        _ => return None,
    })
}

/// Serves one app.
struct Desk {
    office: Rc<Office>,
    number: u32,
    app: Rc<App>,
    name: String,
    /// Which of [`MINORS`] it speaks.
    minor: u32,
    /// How many readers it has room for.
    room: usize,
    from: BufReader<OwnedReadHalf>,
    to: OwnedWriteHalf,
    /// Its cards, and whose they are.
    cards: HashMap<u32, Card>,
}

struct Card {
    person: u64,
    reader: String,
    /// Whether nobody else may use it now.
    is_alone: bool,
}

impl Desk {
    /// Only ends with an error, or when the app does.
    async fn serve(&mut self, mut news: mpsc::UnboundedReceiver<u32>) -> io::Result<()> {
        loop {
            tokio::select! {
                Some(result) = news.recv() => {
                    let mut form = Form(vec![0; 8]);
                    form.set(4, result);
                    self.to.write_all(&form.0).await?;
                }
                arrived = self.from.fill_buf() => {
                    if arrived?.is_empty() {
                        return Ok(());
                    }
                    let size = self.from.read_u32_le().await?;
                    let command = self.from.read_u32_le().await?;
                    // Old apps send eight bytes with 0x13 and 0x14 that mean nothing.
                    let is_old = matches!(command, 0x13 | 0x14) && size == 8;
                    let expected = if is_old { Some(8) } else { size_of(command) };
                    if expected != Some(size as usize) {
                        return Err(io::ErrorKind::InvalidData.into());
                    }
                    let form = Form(self.read(size).await?);
                    self.answer(command, form).await?;
                }
            }
        }
    }

    async fn read(&mut self, size: u32) -> io::Result<Vec<u8>> {
        let mut bytes = vec![0; size as usize];
        if bytes.len() > LARGEST {
            return Err(io::ErrorKind::InvalidData.into());
        }
        self.from.read_exact(&mut bytes).await?;
        Ok(bytes)
    }

    async fn answer(&mut self, command: u32, mut form: Form) -> io::Result<()> {
        let card = if form.0.is_empty() { 0 } else { form.get(0) };
        // Comes after the form.
        let mut data = Vec::new();
        match command {
            // Which version do both speak?
            0x11 => {
                let is_known = form.get(0) == MAJOR && MINORS.contains(&form.get(4));
                if is_known {
                    self.minor = form.get(4);
                } else {
                    form.set(0, MAJOR);
                    form.set(4, *MINORS.end());
                }
                form.set(8, if is_known { DONE } else { SERVICE_STOPPED });
            }
            // An app begins, and ends.
            0x01 => {
                self.office.open().await;
                form.set(4, self.number);
                form.set(8, DONE);
            }
            0x02 => {
                self.leave_cards();
                form.set(4, DONE);
            }
            // Which readers are there?
            0x12 | 0x17 => data = self.office.readers(self.room),
            // How often has that changed? The other number is for problems.
            0x15 => {
                data = self.office.moves.get().to_le_bytes().to_vec();
                data.extend(DONE.to_le_bytes());
            }
            // How many is there room for?
            0x16 => data = (self.room as u32).to_le_bytes().to_vec(),
            // News about them, once there are some. Most versions also need what is known now.
            0x13 => {
                self.app.waits.set(true);
                if form.0.is_empty() && self.minor < ASKS {
                    data = self.office.readers(self.room);
                }
                form.0.clear();
            }
            // It waits no longer. If it hasn't since the last news, those are the answer.
            0x14 => {
                if !self.app.waits.replace(false) {
                    return Ok(());
                }
                form.0 = vec![0; 8];
            }
            // Another one shall wait no longer.
            0x0d => {
                let other = self.office.apps.borrow().get(&form.get(0)).cloned();
                if let Some(other) = &other {
                    other.wake(CANCELLED);
                }
                form.set(
                    4,
                    if other.is_some() {
                        DONE
                    } else {
                        INVALID_HANDLE
                    },
                );
            }
            0x04 => self.connect(&mut form).await?,
            0x05 => {
                let action = CardAction::Reconnect {
                    sharing: form.get(4),
                    protocols: form.get(8),
                    start: form.get(12),
                };
                let answer = self.call(card, action).await?;
                self.has_connected(card, &answer);
                form.set(16, answer.protocol);
                form.set(20, answer.result);
            }
            0x06 => {
                let action = CardAction::Disconnect(form.get(4));
                let answer = self.call(card, action).await?;
                self.cards.remove(&card);
                form.set(8, answer.result);
            }
            0x07 => {
                let answer = self.call(card, CardAction::Begin).await?;
                if let Some(card) = self.cards.get_mut(&card) {
                    card.is_alone |= answer.result == DONE;
                }
                form.set(4, answer.result);
            }
            0x08 => {
                let action = CardAction::End(form.get(4));
                let answer = self.call(card, action).await?;
                if let Some(card) = self.cards.get_mut(&card) {
                    card.is_alone &= answer.result != DONE;
                }
                form.set(8, answer.result);
            }
            0x0b => {
                let answer = self.call(card, CardAction::Status).await?;
                form.set(4, answer.result);
            }
            0x09 => {
                let sent = self.read(form.get(12)).await?;
                let action = CardAction::Transmit {
                    protocol: form.get(4),
                    data: &sent,
                };
                let answer = self.call(card, action).await?;
                form.set(16, answer.protocol);
                data = fill(&mut form, answer, 24, 24, 28);
            }
            0x0a => {
                let sent = self.read(form.get(8)).await?;
                let action = CardAction::Control {
                    code: form.get(4),
                    data: &sent,
                };
                let answer = self.call(card, action).await?;
                data = fill(&mut form, answer, 12, 16, 20);
            }
            0x0f => {
                let action = CardAction::Attribute(form.get(4));
                let answer = self.call(card, action).await?;
                let room = form.get(272).min(LARGEST_ATTRIBUTE as u32);
                form.set(272, room);
                let value = fill(&mut form, answer, 272, 272, 276);
                form.0[8..8 + value.len()].copy_from_slice(&value);
            }
            0x10 => {
                let size = (form.get(272) as usize).min(LARGEST_ATTRIBUTE);
                let value = form.0[8..8 + size].to_vec();
                let action = CardAction::SetAttribute {
                    attribute: form.get(4),
                    data: &value,
                };
                let answer = self.call(card, action).await?;
                form.set(276, answer.result);
            }
            _ => return Err(io::ErrorKind::InvalidData.into()),
        }
        form.0.append(&mut data);
        self.to.write_all(&form.0).await
    }

    async fn connect(&mut self, form: &mut Form) -> io::Result<()> {
        let name = &form.0[4..132];
        let name = name.split(|byte| *byte == 0).next().unwrap_or_default();
        let reader = String::from_utf8_lossy(name).into_owned();
        let Some(person) = self.office.viewers.owner_of_reader(&reader) else {
            form.set(148, UNKNOWN_READER);
            return Ok(());
        };
        let number = self.office.number();
        let card = Card {
            person,
            reader: reader.clone(),
            is_alone: false,
        };
        // It is also given back if the app goes before the person has answered.
        self.cards.insert(number, card);
        let app = self.name.clone();
        let action = CardAction::Connect {
            reader: &reader,
            app: &app,
            sharing: form.get(132),
            protocols: form.get(136),
        };
        let answer = self.call(number, action).await?;
        if answer.result == DONE {
            self.has_connected(number, &answer);
        } else {
            self.cards.remove(&number);
        }
        form.set(140, number);
        form.set(144, answer.protocol);
        form.set(148, answer.result);
        Ok(())
    }

    fn has_connected(&self, card: u32, answer: &Answer) {
        if answer.result == DONE
            && let Some(card) = self.cards.get(&card)
        {
            let mut protocols = self.office.protocols.borrow_mut();
            protocols.insert(card.reader.clone(), answer.protocol);
        }
    }

    /// Asks whoever has the card. This only fails if the app goes meanwhile.
    async fn call(&mut self, card: u32, action: CardAction<'_>) -> io::Result<Answer> {
        let failed = |result| Answer {
            result,
            protocol: 0,
            data: Vec::new(),
        };
        let Some(Card { person, .. }) = self.cards.get(&card) else {
            return Ok(failed(INVALID_HANDLE));
        };
        let call = CardCall { card, action };
        let mut answered = self.office.viewers.call_card(*person, &call);
        let answer = tokio::select! {
            answer = &mut answered => answer,
            next = self.from.fill_buf() => {
                if next?.is_empty() {
                    return Err(io::ErrorKind::UnexpectedEof.into());
                }
                // It doesn't wait for one answer before it asks for more.
                answered.await
            }
        };
        Ok(answer.unwrap_or_else(|_| failed(UNAVAILABLE)))
    }

    fn leave_cards(&mut self) {
        for (number, card) in self.cards.drain() {
            let end = if card.is_alone { RESET } else { LEAVE };
            let call = CardCall {
                card: number,
                action: CardAction::Disconnect(end),
            };
            // Nobody waits for the answer.
            drop(self.office.viewers.call_card(card.person, &call));
        }
    }
}

/// Fills in what a card has answered, and returns the data that comes with it. `room`, `size` and
/// `result` are the places of how much the app takes, how much there is, and how it went.
fn fill(form: &mut Form, answer: Answer, room: usize, size: usize, result: usize) -> Vec<u8> {
    let has_room = answer.data.len() <= form.get(room) as usize;
    form.set(size, answer.data.len() as u32);
    let is_fine = answer.result == DONE && has_room;
    form.set(
        result,
        if has_room {
            answer.result
        } else {
            TOO_LITTLE_ROOM
        },
    );
    if is_fine { answer.data } else { Vec::new() }
}

#[cfg(test)]
mod tests {
    use super::super::viewers::tests::{join, nobody};
    use super::*;
    use fae_protocol::CardReader;
    use tokio::task::LocalSet;

    async fn ask(stream: &mut UnixStream, command: u32, body: &[u32], answer: usize) -> Form {
        let numbers = [&[size_of_val(body) as u32, command], body].concat();
        let bytes: Vec<u8> = numbers.iter().flat_map(|n| n.to_le_bytes()).collect();
        stream.write_all(&bytes).await.unwrap();
        hear(stream, answer).await
    }

    async fn hear(stream: &mut UnixStream, size: usize) -> Form {
        let mut form = Form(vec![0; size]);
        stream.read_exact(&mut form.0).await.unwrap();
        form
    }

    #[test]
    fn apps_of_all_versions_hear_about_cards() {
        let folder = std::env::temp_dir().join(format!("fae-cards-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let viewers = nobody();
        let (owner, _to_owner) = join(&viewers);
        let reader = |state| CardReader {
            name: "Desk",
            state,
            about: b";",
        };
        let cards = Cards::start(&folder, viewers.clone()).unwrap();
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let test = async {
            let (empty, full) = (reader(0x10), reader(0x20));
            viewers.want_cards();
            viewers.set_readers(owner.id, &[empty]);
            for minor in MINORS {
                let mut app = UnixStream::connect(cards.served.path()).await.unwrap();
                let newer = ask(&mut app, 0x11, &[4, 9, 0], 12).await;
                assert_eq!((newer.get(4), newer.get(8)), (6, SERVICE_STOPPED));
                let same = ask(&mut app, 0x11, &[4, minor, 0], 12).await;
                assert_eq!((same.get(4), same.get(8)), (minor, DONE));
                let context = ask(&mut app, 0x01, &[2, 0, 0], 12).await.get(4);

                let (body, size): (&[u32], usize) = match minor {
                    3 => (&[0, 0], 0),
                    4 | 5 => (&[], READERS * READER),
                    _ => (&[], 0),
                };
                let readers = ask(&mut app, 0x13, body, size).await;
                assert!(size == 0 || readers.get(132) == 0x02);
                // This has no answer. It is only there when the app waits already.
                let readers = ask(&mut app, 0x12, &[], READERS * READER).await;
                assert!(readers.0.starts_with(b"Desk\0") && readers.get(132) == 0x02);
                viewers.set_readers(owner.id, &[full]);
                assert_eq!(hear(&mut app, 8).await.get(4), DONE);
                let readers = ask(&mut app, 0x12, &[], READERS * READER).await;
                assert_eq!((readers.get(132), readers.get(176)), (0x34, 1));

                // Someone else ends the next wait.
                ask(&mut app, 0x13, body, size).await;
                ask(&mut app, 0x12, &[], READERS * READER).await;
                let mut other = UnixStream::connect(cards.served.path()).await.unwrap();
                let cancelled = ask(&mut other, 0x0d, &[context, 0], 8).await;
                assert_eq!(cancelled.get(4), DONE);
                assert_eq!(hear(&mut app, 8).await.get(4), CANCELLED);
                viewers.set_readers(owner.id, &[empty]);
            }
        };
        runtime.block_on(LocalSet::new().run_until(test));

        drop(cards);
        std::fs::remove_dir_all(folder).unwrap();
    }
}
