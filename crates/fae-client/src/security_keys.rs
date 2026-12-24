//! Lets apps in the desktop use the security keys of this computer.

use crate::device::{Device, Kind, Using};
use crate::session::Remote;
use async_hid::{AsyncHidRead, AsyncHidWrite, DeviceEvent, DeviceId, HidBackend};
use fae_protocol::ctaphid::{self, Gathering, Message, PACKET, Packet};
use fae_protocol::{KeyAction, KeyAnswer, Received, SecurityKey, ToClient, ToServer};
use futures_util::StreamExt;
use std::collections::{HashMap, VecDeque};
use std::error::Error;
use std::io;
use std::time::Duration;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
use tokio::task::LocalSet;
use tokio::time::timeout;

/// What every security key says about itself.
const USAGE: (u16, u16) = (0xf1d0, 1);

/// How long one can take to say hello.
const PATIENCE: Duration = Duration::from_secs(3);

/// Answers of the newer protocol: the person has said no, and the app doesn't want it any more.
const REFUSED: &[u8] = &[0x27];
const CANCELLED: &[u8] = &[0x2d];
/// The same in the older one, and that the person hasn't touched the key yet.
const REFUSED_BEFORE: &[u8] = &[0x6f, 0];
const NOT_TOUCHED: &[u8] = &[0x69, 0x85];

pub struct SecurityKeys {
    remote: Remote,
    pub device: Device,
    /// To the thread that talks to the keys.
    jobs: Option<UnboundedSender<Job>>,
    /// Those that may use a key, with their apps.
    sessions: HashMap<u32, String>,
    /// Commands that wait for the person's answer. None if the app asks again by itself.
    waiting: HashMap<u32, Option<Received>>,
}

/// What a session wants.
#[derive(Debug)]
struct Job {
    session: u32,
    wish: Wish,
}

#[derive(Debug)]
enum Wish {
    Command { key: u8, code: u8, data: Vec<u8> },
    Cancel,
    End,
}

impl SecurityKeys {
    pub fn new(remote: Remote) -> Self {
        Self {
            remote,
            device: Device::new(Kind::Key, Using::nothing),
            jobs: None,
            sessions: HashMap::new(),
            waiting: HashMap::new(),
        }
    }

    /// Whether this person may offer theirs. This also comes after a new connection, and then the
    /// desktop knows nothing.
    pub fn set_wanted(&mut self, are_wanted: bool) {
        self.sessions.clear();
        self.waiting.clear();
        self.device.forget();
        self.jobs = are_wanted.then(|| {
            let (jobs, arriving) = unbounded_channel();
            let remote = self.remote.clone();
            std::thread::spawn(move || {
                if let Err(reason) = work(&remote, arriving) {
                    eprintln!("Security keys can\u{2019}t be used: {reason}");
                }
            });
            jobs
        });
    }

    pub fn call(&mut self, message: Received) {
        let Ok(Some(ToClient::KeyCall(call))) = message.to_client() else {
            return;
        };
        let session = call.session;
        match call.action {
            KeyAction::Command {
                key,
                app,
                code,
                data,
            } => {
                let command = Wish::Command {
                    key,
                    code,
                    data: data.to_vec(),
                };
                if ctaphid::is_harmless(code, data) {
                    return self.work(session, command);
                }
                match self.device.answer_for(app) {
                    Some(true) => {
                        self.sessions.insert(session, app.to_owned());
                        self.device.set_app(app.to_owned());
                        self.work(session, command);
                    }
                    Some(false) => {
                        let is_old = code == ctaphid::MESSAGE;
                        self.answer(session, code, if is_old { REFUSED_BEFORE } else { REFUSED });
                    }
                    None => {
                        if !self.device.asks() {
                            self.device.set_app(app.to_owned());
                        }
                        // In the older protocol, apps ask again until the person touches the key.
                        let is_old = code == ctaphid::MESSAGE;
                        if is_old {
                            self.answer(session, code, NOT_TOUCHED);
                        }
                        self.waiting.insert(session, (!is_old).then_some(message));
                    }
                }
            }
            KeyAction::Cancel => {
                if self.waiting.remove(&session).is_some() {
                    self.answer(session, ctaphid::CBOR_COMMAND, CANCELLED);
                    self.rest();
                } else {
                    self.work(session, Wish::Cancel);
                }
            }
            KeyAction::End => {
                self.waiting.remove(&session);
                self.sessions.remove(&session);
                self.work(session, Wish::End);
                self.rest();
            }
        }
    }

    /// After the person may have changed what apps may do.
    pub fn update(&mut self) {
        let device = &self.device;
        let refused = self
            .sessions
            .extract_if(|_, app| device.answer_for(app) != Some(true));
        for (session, _) in refused.collect::<Vec<_>>() {
            self.work(session, Wish::Cancel);
        }
        if self.waiting.is_empty() || self.device.asks() {
            return;
        }
        // The next question comes from here, if another app waits.
        for message in std::mem::take(&mut self.waiting).into_values().flatten() {
            self.call(message);
        }
    }

    /// Nothing is left on the screen once no app needs a key.
    fn rest(&mut self) {
        if self.waiting.is_empty() && self.sessions.is_empty() {
            self.device.forget();
        }
    }

    fn work(&self, session: u32, wish: Wish) {
        if let Some(jobs) = &self.jobs {
            // This only fails after the thread has said why.
            let _ = jobs.send(Job { session, wish });
        }
    }

    fn answer(&self, session: u32, code: u8, data: &[u8]) {
        answer(&self.remote, session, code, data);
    }
}

fn answer(remote: &Remote, session: u32, code: u8, data: &[u8]) {
    remote.send(ToServer::KeyAnswer(KeyAnswer {
        session,
        code,
        data,
    }));
}

/// Everything here happens in one thread, until nobody can send jobs any more.
fn work(remote: &Remote, arriving: UnboundedReceiver<Job>) -> Result<(), Box<dyn Error>> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    LocalSet::new().block_on(&runtime, follow(remote, arriving))
}

/// A key that is plugged in.
struct Plugged {
    id: DeviceId,
    abilities: u8,
    jobs: UnboundedSender<Job>,
}

/// Those that there are, and which one each session uses.
struct Ring {
    remote: Remote,
    keys: HashMap<u8, Plugged>,
    sessions: HashMap<u32, u8>,
}

async fn follow(
    remote: &Remote,
    mut arriving: UnboundedReceiver<Job>,
) -> Result<(), Box<dyn Error>> {
    let backend = HidBackend::default();
    // Before the first look, so that nothing is missed between them.
    let mut events = backend.watch()?;
    let mut ring = Ring {
        remote: remote.clone(),
        keys: HashMap::new(),
        sessions: HashMap::new(),
    };
    let mut found = Vec::new();
    // This fails on Linux without any devices of this kind.
    if let Ok(mut devices) = backend.enumerate().await {
        while let Some(device) = devices.next().await {
            found.push(device);
        }
    }
    for device in found {
        ring.add(device).await;
    }
    ring.tell();
    loop {
        tokio::select! {
            job = arriving.recv() => match job {
                Some(job) => ring.pass_on(job),
                None => return Ok(()),
            },
            Some(event) = events.next() => match event {
                DeviceEvent::Connected(id) => {
                    let devices: Vec<_> = match backend.query_devices(&id).await {
                        Ok(devices) => devices.collect(),
                        // It is gone already, or not for this person.
                        Err(_) => continue,
                    };
                    for device in devices {
                        if ring.add(device).await {
                            ring.tell();
                        }
                    }
                }
                DeviceEvent::Disconnected(id) => {
                    let before = ring.keys.len();
                    ring.keys.retain(|_, key| key.id != id);
                    if ring.keys.len() < before {
                        ring.tell();
                    }
                }
            },
        }
    }
}

impl Ring {
    /// Returns whether it is a security key that works.
    async fn add(&mut self, device: async_hid::Device) -> bool {
        let is_known = self.keys.values().any(|key| key.id == device.id);
        if (device.usage_page, device.usage_id) != USAGE || is_known {
            return false;
        }
        let opened = async {
            let (reader, writer) = device.open().await.map_err(io::Error::other)?;
            Talk::new(reader, writer).hello().await
        };
        let abilities = match opened.await {
            Ok((_, abilities)) => abilities,
            Err(reason) => {
                eprintln!("{} can\u{2019}t be used: {reason}", device.name);
                return false;
            }
        };
        let Some(number) = (0..=u8::MAX).find(|number| !self.keys.contains_key(number)) else {
            return false;
        };
        let (jobs, arriving) = unbounded_channel();
        let key = Plugged {
            id: device.id.clone(),
            abilities,
            jobs,
        };
        self.keys.insert(number, key);
        let remote = self.remote.clone();
        tokio::task::spawn_local(async move {
            let open = async || {
                let (reader, writer) = device.open().await.map_err(io::Error::other)?;
                Ok(Talk::new(reader, writer))
            };
            let tell = |session, code, data: &[u8]| answer(&remote, session, code, data);
            Desk::new(arriving, open, tell).serve().await;
        });
        true
    }

    fn tell(&self) {
        let keys = self.keys.iter().map(|(number, key)| SecurityKey {
            number: *number,
            abilities: key.abilities,
        });
        self.remote.send(ToServer::SecurityKeys(keys.collect()));
    }

    fn pass_on(&mut self, job: Job) {
        if let Wish::Command { key, .. } = job.wish {
            self.sessions.insert(job.session, key);
        }
        let session = job.session;
        let is_command = matches!(job.wish, Wish::Command { .. });
        let key = (self.sessions.get(&session)).and_then(|number| self.keys.get(number));
        if let Wish::End = job.wish {
            self.sessions.remove(&session);
        }
        let is_passed_on = key.is_some_and(|key| key.jobs.send(job).is_ok());
        if is_command && !is_passed_on {
            answer(&self.remote, session, ctaphid::ERROR, &[ctaphid::OTHER]);
        }
    }
}

/// Does what apps want with one key, one command after the other.
struct Desk<Open, Tell, R, W> {
    arriving: UnboundedReceiver<Job>,
    open: Open,
    tell: Tell,
    /// None while no app needs the key.
    talk: Option<Talk<R, W>>,
    /// Each session has its own channel, because some commands belong together.
    channels: HashMap<u32, u32>,
    waiting: VecDeque<Job>,
}

impl<Open, Tell, R, W> Desk<Open, Tell, R, W>
where
    Open: AsyncFn() -> io::Result<Talk<R, W>>,
    Tell: Fn(u32, u8, &[u8]),
    R: AsyncHidRead,
    W: AsyncHidWrite,
{
    fn new(arriving: UnboundedReceiver<Job>, open: Open, tell: Tell) -> Self {
        Self {
            arriving,
            open,
            tell,
            talk: None,
            channels: HashMap::new(),
            waiting: VecDeque::new(),
        }
    }

    /// Until the key is gone.
    async fn serve(mut self) {
        loop {
            let job = match self.waiting.pop_front() {
                Some(job) => job,
                None => match self.arriving.recv().await {
                    Some(job) => job,
                    None => return,
                },
            };
            let session = job.session;
            match job.wish {
                Wish::Command { code, data, .. } => {
                    let done = self.command(session, code, &data).await;
                    if done.is_err() {
                        // Whatever is wrong, the next command starts from the beginning.
                        self.talk = None;
                        self.channels.clear();
                    }
                    let answer = done.unwrap_or(Some((ctaphid::ERROR, vec![ctaphid::OTHER])));
                    if let Some((code, data)) = answer {
                        (self.tell)(session, code, &data);
                    }
                }
                Wish::Cancel => {}
                Wish::End => {
                    self.channels.remove(&session);
                    if self.channels.is_empty() {
                        self.talk = None;
                    }
                }
            }
        }
    }

    /// None if nobody waits for the answer any more.
    async fn command(
        &mut self,
        session: u32,
        code: u8,
        data: &[u8],
    ) -> io::Result<Option<(u8, Vec<u8>)>> {
        let talk = match &mut self.talk {
            Some(talk) => talk,
            none => none.insert((self.open)().await?),
        };
        let channel = match self.channels.get(&session) {
            Some(channel) => *channel,
            None => {
                let (channel, _) = talk.hello().await?;
                self.channels.insert(session, channel);
                channel
            }
        };
        talk.write(channel, code, data).await?;
        let mut is_wanted = true;
        loop {
            tokio::select! {
                biased;
                message = talk.read(channel) => {
                    let message = message?;
                    if message.code != ctaphid::WAIT {
                        return Ok(is_wanted.then_some((message.code, message.data)));
                    }
                }
                job = self.arriving.recv() => {
                    let Some(job) = job else {
                        return Err(io::ErrorKind::NotConnected.into());
                    };
                    let is_ours = job.session == session;
                    match job.wish {
                        Wish::Cancel | Wish::End if is_ours => {
                            talk.write(channel, ctaphid::CANCEL, &[]).await?;
                            if let Wish::End = job.wish {
                                is_wanted = false;
                                self.waiting.push_back(job);
                            }
                        }
                        Wish::Cancel => {
                            let before = self.waiting.len();
                            self.waiting.retain(|other| other.session != job.session);
                            if self.waiting.len() < before {
                                (self.tell)(job.session, ctaphid::CBOR_COMMAND, CANCELLED);
                            }
                        }
                        Wish::End => {
                            self.waiting.retain(|other| other.session != job.session);
                            self.waiting.push_back(job);
                        }
                        Wish::Command { .. } => self.waiting.push_back(job),
                    }
                }
            }
        }
    }
}

/// An open key.
struct Talk<R, W> {
    reader: R,
    writer: W,
    gathering: Gathering,
    greetings: u64,
}

impl<R: AsyncHidRead, W: AsyncHidWrite> Talk<R, W> {
    fn new(reader: R, writer: W) -> Self {
        Self {
            reader,
            writer,
            gathering: Gathering::default(),
            greetings: 0,
        }
    }

    /// Returns a new channel, and what the key can do.
    async fn hello(&mut self) -> io::Result<(u32, u8)> {
        // Other programs on this computer may say hello at the same time. The key repeats this, so
        // that everyone knows which answer is theirs.
        self.greetings += 1;
        let mark = std::collections::hash_map::RandomState::new();
        let mark = std::hash::BuildHasher::hash_one(&mark, self.greetings).to_be_bytes();
        self.write(ctaphid::EVERYONE, ctaphid::INIT, &mark).await?;
        let answer = async {
            loop {
                let message = self.read(ctaphid::EVERYONE).await?;
                if message.code == ctaphid::INIT
                    && let Some(rest) = message.data.strip_prefix(&mark)
                    && let [a, b, c, d, _, _, _, _, abilities, ..] = *rest
                {
                    return Ok((u32::from_be_bytes([a, b, c, d]), abilities));
                }
            }
        };
        timeout(PATIENCE, answer).await?
    }

    async fn write(&mut self, channel: u32, code: u8, data: &[u8]) -> io::Result<()> {
        for packet in ctaphid::packets(channel, code, data) {
            // The number of the report comes first, which is always zero.
            let mut report = [0; PACKET + 1];
            report[1..].copy_from_slice(&packet);
            let written = self.writer.write_output_report(&report).await;
            written.map_err(io::Error::other)?;
        }
        Ok(())
    }

    /// The next message on this channel. The others belong to other programs on this computer.
    async fn read(&mut self, channel: u32) -> io::Result<Message> {
        loop {
            let mut report = [0; PACKET + 1];
            let read = self.reader.read_input_report(&mut report).await;
            let length = read.map_err(io::Error::other)?;
            if length == 0 {
                return Err(io::ErrorKind::NotConnected.into());
            }
            // Some systems put the number of the report first here too.
            let packet: Option<&Packet> = report[..length].last_chunk();
            if let Some(packet) = packet
                && packet.starts_with(&channel.to_be_bytes())
                && let Ok(Some(message)) = self.gathering.take(packet)
            {
                return Ok(message);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use async_hid::HidResult;
    use std::cell::{Cell, RefCell};

    /// A key that only answers a command with `9` in it once that is cancelled.
    struct Fake {
        gathering: Gathering,
        channels: u32,
        says: UnboundedSender<Packet>,
    }

    struct Ear(UnboundedReceiver<Packet>);

    impl AsyncHidRead for Ear {
        async fn read_input_report<'a>(&'a mut self, into: &'a mut [u8]) -> HidResult<usize> {
            let packet = self.0.recv().await.unwrap();
            into[..PACKET].copy_from_slice(&packet);
            Ok(PACKET)
        }
    }

    impl AsyncHidWrite for Fake {
        async fn write_output_report<'a>(&'a mut self, report: &'a [u8]) -> HidResult<()> {
            assert_eq!((report.len(), report[0]), (PACKET + 1, 0));
            let packet = report.last_chunk().unwrap();
            let Some(message) = self.gathering.take(packet).unwrap() else {
                return Ok(());
            };
            let say = |code, data: &[u8]| {
                for packet in ctaphid::packets(message.channel, code, data) {
                    self.says.send(packet).unwrap();
                }
            };
            match (message.code, &message.data[..]) {
                (ctaphid::INIT, mark) => {
                    // Another program says hello at the same time.
                    say(ctaphid::INIT, &[1; 17]);
                    self.channels += 1;
                    let channel = self.channels.to_be_bytes();
                    say(
                        ctaphid::INIT,
                        &[mark, &channel, &[2, 0, 0, 0, ctaphid::CBOR]].concat(),
                    );
                }
                (ctaphid::CANCEL, _) => say(ctaphid::CBOR_COMMAND, CANCELLED),
                (_, [9]) => {}
                (code, data) => {
                    say(ctaphid::WAIT, &[ctaphid::NEEDS_PERSON]);
                    say(code, &[data, &message.channel.to_be_bytes()].concat());
                }
            }
            Ok(())
        }
    }

    #[tokio::test]
    async fn commands_wait_for_each_other_and_can_be_cancelled() {
        let (jobs, arriving) = unbounded_channel();
        let command = |session, data: &[u8]| Job {
            session,
            wish: Wish::Command {
                key: 0,
                code: ctaphid::CBOR_COMMAND,
                data: data.to_vec(),
            },
        };
        let job = |session, wish| Job { session, wish };
        for job in [
            command(1, &[7; 100]),
            command(2, &[9]),
            command(3, &[3]),
            command(4, &[4]),
            job(3, Wish::Cancel),
            job(2, Wish::Cancel),
            command(1, &[1]),
            command(2, &[9]),
            // Nobody hears about this one.
            job(2, Wish::End),
            command(1, &[2]),
        ] {
            jobs.send(job).unwrap();
        }
        let opened = Cell::new(0);
        let open = async || {
            opened.set(opened.get() + 1);
            let (says, heard) = unbounded_channel();
            let fake = Fake {
                gathering: Gathering::default(),
                channels: 0,
                says,
            };
            Ok(Talk::new(Ear(heard), fake))
        };
        let told = RefCell::new(Vec::new());
        let jobs = Cell::new(Some(jobs));
        let tell = |session, code, data: &[u8]| {
            assert_eq!(code, ctaphid::CBOR_COMMAND);
            let mut told = told.borrow_mut();
            told.push((session, data.to_vec()));
            if told.len() == 6 {
                // Then the key is gone.
                jobs.take();
            }
        };
        Desk::new(arriving, open, tell).serve().await;
        let cancelled = CANCELLED.to_vec();
        let long = [&[7; 100][..], &[0, 0, 0, 1]].concat();
        let expected = [
            (1, long),
            (3, cancelled.clone()),
            (2, cancelled),
            (4, vec![4, 0, 0, 0, 3]),
            (1, vec![1, 0, 0, 0, 1]),
            (1, vec![2, 0, 0, 0, 1]),
        ];
        assert_eq!(told.into_inner(), expected);
        assert_eq!(opened.get(), 1);
    }
}
