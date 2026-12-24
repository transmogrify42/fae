//! Security keys for the apps in the desktop. Each key of someone who is connected looks like one that
//! is plugged in here: apps load Fae's library, which talks to a socket instead of a device.
//!
//! This speaks the protocol of keys itself, and only passes on whole commands. Apps give up when a
//! key doesn't answer at once, but wait for as long as it says that it needs the person.

use super::sockets::{Served, name_of};
use super::viewers::{Reply, Viewers};
use fae_devices::{FIRST, MOST};
use fae_protocol::ctaphid::{self, Gathering, Message, PACKET, Packet, Wrong};
use fae_protocol::{KeyAction, KeyCall, SecurityKey};
use rustix::net::SocketType;
use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::rc::Rc;
use std::time::Duration;
use tokio::net::{UnixListener, UnixStream};
use tokio::sync::oneshot;
use tokio::time::{Instant, sleep_until};

/// How often to say that a command isn't done yet.
const MOMENT: Duration = Duration::from_millis(100);

/// Offers them until it is dropped.
pub struct SecurityKeys {
    served: Served,
    folder: PathBuf,
}

impl SecurityKeys {
    /// `folder` is one that only this person can open.
    pub fn start(folder: &Path, viewers: Viewers) -> io::Result<Self> {
        let names = folder.join("hidraw");
        // Some could be left from the last desktop with this number.
        let _ = std::fs::remove_dir_all(&names);
        std::fs::create_dir(&names)?;
        let ring = Ring {
            viewers,
            folder: names.clone(),
            keys: RefCell::default(),
            next: Cell::new(1),
        };
        let serve = |listener| async {
            let ring = Rc::new(ring);
            tokio::join!(ring.follow(), Rc::clone(&ring).accept(listener));
        };
        Ok(Self {
            served: Served::start_with(SocketType::SEQPACKET, folder, "keys", serve)?,
            folder: names,
        })
    }

    /// Tells the apps that `command` starts about them.
    pub fn prepare(&self, command: &mut Command) {
        let variable = fae_devices::offered(&self.folder, self.served.path());
        command.env(fae_devices::KEYS, variable);
    }
}

struct Ring {
    viewers: Viewers,
    /// Apps look there. It has a file for each key.
    folder: PathBuf,
    /// By the numbers in their names here, with whose they are.
    keys: RefCell<BTreeMap<u16, (u64, SecurityKey)>>,
    /// The number of the next session.
    next: Cell<u32>,
}

impl Ring {
    /// Apps see keys come and go.
    async fn follow(&self) {
        let mut changed = self.viewers.watch_keys();
        loop {
            let mut all = self.viewers.keys();
            self.keys.borrow_mut().retain(|name, key| {
                let place = all.iter().position(|one| one == key);
                match place {
                    Some(place) => drop(all.swap_remove(place)),
                    // It is gone already if someone else has removed it.
                    None => drop(std::fs::remove_file(self.file(*name))),
                }
                place.is_some()
            });
            for key in all {
                let mut keys = self.keys.borrow_mut();
                let Some(name) = (FIRST..FIRST + MOST).find(|name| !keys.contains_key(name)) else {
                    break;
                };
                keys.insert(name, key);
                if let Err(reason) = std::fs::write(self.file(name), "") {
                    log!("Apps can't find a security key: {reason}");
                }
            }
            if changed.changed().await.is_err() {
                return;
            }
        }
    }

    fn file(&self, name: u16) -> PathBuf {
        self.folder.join(format!("hidraw{name}"))
    }

    async fn accept(self: Rc<Self>, listener: UnixListener) {
        while let Ok((stream, _)) = listener.accept().await {
            let ring = Rc::clone(&self);
            tokio::task::spawn_local(async move {
                // Apps go whenever they want.
                let _ = ring.talk(stream).await;
            });
        }
    }

    async fn talk(&self, stream: UnixStream) -> io::Result<()> {
        let app = name_of(&stream).unwrap_or_else(|| "An app".into());
        let mut which = [0; 4];
        if receive(&stream, &mut which).await? != which.len() {
            return Ok(());
        }
        let name = u32::from_ne_bytes(which);
        let found = (self.keys.borrow().iter())
            .find(|(own, _)| u32::from(**own) == name)
            .map(|(_, key)| *key);
        let Some((person, key)) = found else {
            return Ok(());
        };
        let mut lock = Lock {
            ring: self,
            person,
            key,
            app,
            session: self.number(),
            channels: 0,
            busy: None,
        };
        lock.serve(&stream).await
    }

    fn number(&self) -> u32 {
        self.next.replace(self.next.get().wrapping_add(1))
    }
}

/// One key, as one app has opened it.
struct Lock<'a> {
    ring: &'a Ring,
    person: u64,
    key: SecurityKey,
    app: String,
    session: u32,
    /// How many the app has got. They count from one.
    channels: u32,
    busy: Option<Busy>,
}

/// With a command that isn't done yet.
struct Busy {
    channel: u32,
    /// Only the newer protocol lets a key say that it needs more time.
    can_wait: bool,
    reply: oneshot::Receiver<Reply>,
    tells_next: Instant,
}

impl Lock<'_> {
    async fn serve(&mut self, stream: &UnixStream) -> io::Result<()> {
        let mut gathering = Gathering::default();
        // Programs send the number of the report first, which is always zero.
        let mut bytes = [0; PACKET + 1];
        loop {
            let length = tokio::select! {
                length = receive(stream, &mut bytes) => length?,
                (channel, code, data) = next(&mut self.busy) => {
                    send(stream, channel, code, &data).await?;
                    continue;
                }
            };
            if length == 0 {
                return Ok(());
            }
            let packet: Option<&Packet> = bytes[..length].last_chunk();
            let Some(packet) = packet else { continue };
            match gathering.take(packet) {
                Ok(Some(message)) => {
                    let channel = message.channel;
                    if let Some((code, data)) = self.answer(message) {
                        send(stream, channel, code, &data).await?;
                    }
                }
                Ok(None) => {}
                Err(Wrong { channel, error }) => {
                    send(stream, channel, ctaphid::ERROR, &[error]).await?;
                }
            }
        }
    }

    /// None if there is nothing to say yet.
    fn answer(&mut self, message: Message) -> Option<(u8, Vec<u8>)> {
        let Message {
            channel,
            code,
            data,
        } = message;
        let wrong = |error| Some((ctaphid::ERROR, vec![error]));
        let is_known = (1..=self.channels).contains(&channel);
        if code == ctaphid::INIT {
            if data.len() != 8 {
                return wrong(ctaphid::WRONG_LENGTH);
            }
            let own = if channel == ctaphid::EVERYONE {
                self.channels += 1;
                self.channels
            } else if is_known {
                if self
                    .busy
                    .as_ref()
                    .is_some_and(|busy| busy.channel == channel)
                {
                    self.end();
                }
                channel
            } else {
                return wrong(ctaphid::WRONG_CHANNEL);
            };
            let mut answer = data;
            answer.extend(own.to_be_bytes());
            answer.extend([ctaphid::VERSION, 0, 0, 0, self.key.abilities]);
            return Some((code, answer));
        }
        if !is_known {
            return wrong(ctaphid::WRONG_CHANNEL);
        }
        if let Some(busy) = &self.busy {
            if code != ctaphid::CANCEL {
                return wrong(ctaphid::BUSY);
            }
            if busy.channel == channel {
                self.call(KeyAction::Cancel);
            }
            return None;
        }
        match code {
            ctaphid::CANCEL => None,
            ctaphid::PING => Some((code, data)),
            ctaphid::MESSAGE | ctaphid::CBOR_COMMAND | ctaphid::WINK => {
                let reply = self.call(KeyAction::Command {
                    key: self.key.number,
                    app: &self.app,
                    code,
                    data: &data,
                });
                self.busy = Some(Busy {
                    channel,
                    can_wait: code == ctaphid::CBOR_COMMAND,
                    reply,
                    tells_next: Instant::now() + MOMENT,
                });
                None
            }
            _ => wrong(ctaphid::UNKNOWN_COMMAND),
        }
    }

    fn call(&self, action: KeyAction) -> oneshot::Receiver<Reply> {
        let session = self.session;
        let call = KeyCall { session, action };
        self.ring.viewers.call_key(self.person, &call)
    }

    /// What comes after this is a new session.
    fn end(&mut self) {
        self.busy = None;
        self.call(KeyAction::End);
        self.session = self.ring.number();
    }
}

impl Drop for Lock<'_> {
    fn drop(&mut self) {
        self.end();
    }
}

/// What the app hears next about its command. Never, if it has none.
async fn next(busy: &mut Option<Busy>) -> (u32, u8, Vec<u8>) {
    let Some(now) = busy else {
        return std::future::pending().await;
    };
    let channel = now.channel;
    tokio::select! {
        reply = &mut now.reply => {
            *busy = None;
            match reply {
                Ok(Reply { code, data }) => (channel, code, data),
                // The person has gone.
                Err(_) => (channel, ctaphid::ERROR, vec![ctaphid::OTHER]),
            }
        }
        () = sleep_until(now.tells_next), if now.can_wait => {
            now.tells_next += MOMENT;
            (channel, ctaphid::WAIT, vec![ctaphid::NEEDS_PERSON])
        }
    }
}

/// One packet. Zero bytes if the app has gone.
async fn receive(stream: &UnixStream, into: &mut [u8]) -> io::Result<usize> {
    loop {
        stream.readable().await?;
        match stream.try_read(into) {
            Err(reason) if reason.kind() == io::ErrorKind::WouldBlock => {}
            result => return result,
        }
    }
}

async fn send(stream: &UnixStream, channel: u32, code: u8, data: &[u8]) -> io::Result<()> {
    for packet in ctaphid::packets(channel, code, data) {
        loop {
            stream.writable().await?;
            match stream.try_write(&packet) {
                Err(reason) if reason.kind() == io::ErrorKind::WouldBlock => {}
                result => {
                    result?;
                    break;
                }
            }
        }
    }
    Ok(())
}
