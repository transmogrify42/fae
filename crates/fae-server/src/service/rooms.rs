//! Chat rooms for teams. They belong to the service that people sign in to, and not to a desktop, so
//! they stay when a desktop ends. Neither desktops nor the servers behind a gateway see what people
//! write there.

use super::accounts;
use super::front::connect_login;
use crate::chat::{self, Author, Entry, Pace, Written, clean, gone, in_parts};
use crate::desktop::certificates::hash_of;
use crate::desktop::remote::Stranger;
use fae_protocol::{
    Access, InRoom, Person, Received, ToClient, ToServer, receive, receive_from_client, send,
};
use serde::{Deserialize, Serialize};
use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap};
use std::fs::{self, File, OpenOptions};
use std::io::{self, BufRead, BufReader, ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::sync::mpsc;
use tokio::time::interval;

const FILE: &str = "/etc/fae/rooms.toml";

/// Someone who is this many messages behind is stuck.
const BEHIND: usize = 4096;

/// How often to look whether someone may still be in their rooms.
const LOOK: Duration = Duration::from_secs(5 * 60);

/// How often to look who has stopped writing.
const TICK: Duration = Duration::from_secs(1);

/// Someone who has signed in.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Member {
    pub person: String,
    pub groups: Vec<String>,
}

impl Member {
    /// The number stays the same on every connection, so that people keep what they have written.
    fn author(&self) -> Author {
        let hash = hash_of(self.person.as_bytes());
        let number = u64::from_le_bytes(hash[..8].try_into().expect("it is longer"));
        Author::new(number, &self.person)
    }
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Settings {
    #[serde(default)]
    rooms: Vec<Room>,
}

/// Without people and groups, it is for everyone.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Room {
    name: String,
    #[serde(default)]
    people: Vec<String>,
    #[serde(default)]
    groups: Vec<String>,
}

impl Room {
    fn is_for(&self, member: &Member) -> bool {
        (self.people.is_empty() && self.groups.is_empty())
            || self.people.contains(&member.person)
            || self
                .groups
                .iter()
                .any(|group| member.groups.contains(group))
    }
}

/// The names of this person's rooms.
fn rooms_of(member: &Member) -> Result<Vec<String>, String> {
    let check = |settings: &Settings| {
        for (index, room) in settings.rooms.iter().enumerate() {
            let name = &room.name;
            // There is a folder with this name.
            if name.is_empty() || name.len() > 100 || name.starts_with('.') || name.contains('/') {
                return Err(format!("\"{name}\" can't be the name of a room"));
            }
            if settings.rooms[..index].iter().any(|one| one.name == *name) {
                return Err(format!("there are two rooms called {name}"));
            }
        }
        Ok(())
    };
    let settings = accounts::load(Path::new(FILE), check)?.unwrap_or_default();
    let rooms = settings.rooms.into_iter();
    let theirs = rooms.filter(|room| room.is_for(member));
    Ok(theirs.map(|room| room.name).collect())
}

#[derive(Clone)]
pub struct Rooms {
    folder: PathBuf,
    open: Arc<Mutex<HashMap<String, Open>>>,
}

/// A room that someone has been in since the service started.
struct Open {
    written: Written,
    log: Log,
    here: Vec<Here>,
}

/// One connection of someone. They can have several.
struct Here {
    connection: u64,
    author: Author,
    to: mpsc::Sender<Vec<u8>>,
}

impl Rooms {
    pub fn kept_in(folder: PathBuf) -> Self {
        Self {
            folder,
            open: Arc::default(),
        }
    }

    fn open(&self) -> MutexGuard<'_, HashMap<String, Open>> {
        self.open.lock().expect("nothing panics")
    }

    /// Lets someone chat for as long as they are connected. Calls `not_a_guess` if the token is
    /// right.
    pub async fn serve(
        &self,
        from: &mut (impl AsyncRead + Unpin),
        to: &mut (impl AsyncWrite + Unpin),
        stranger: &Stranger,
        token: &[u8],
        not_a_guess: impl FnOnce(),
    ) -> io::Result<()> {
        let member = match ask(stranger, token).await? {
            Ok(member) => member,
            Err(reason) => return send(to, &ToClient::Refused(&reason).to_bytes()).await,
        };
        not_a_guess();
        let rooms = rooms_of(&member).unwrap_or_else(|reason| {
            log!("{reason}");
            Vec::new()
        });
        let names = rooms.iter().map(String::as_str).collect();
        send(to, &ToClient::Rooms(names).to_bytes()).await?;
        if rooms.is_empty() {
            return Ok(());
        }
        let author = member.author();
        let (say, mut said) = mpsc::channel(BEHIND);
        let visit = self.enter(&rooms, &author, &say);
        // Only the rooms have it now. They let go of someone who is stuck.
        drop(say);
        let pass_on = async {
            while let Some(message) = said.recv().await {
                send(to, &message).await?;
            }
            Ok(())
        };
        let listen = async {
            let mut pace = Pace::default();
            while let Some(message) = receive_from_client(from).await? {
                match message.to_server() {
                    Ok(Some(ToServer::AreYouThere)) => visit.tell(&ToClient::Here),
                    Ok(Some(ToServer::InRoom(InRoom { room, message })))
                        if rooms.iter().any(|name| name == room) =>
                    {
                        if let Some(message) = Received::read(message) {
                            visit.hear(room, &message, &mut pace);
                        }
                    }
                    _ => {}
                }
            }
            Ok(())
        };
        let look = async {
            let mut ticks = interval(TICK);
            let mut looked = Instant::now();
            loop {
                ticks.tick().await;
                self.update_typing(&rooms);
                if looked.elapsed() > LOOK {
                    looked = Instant::now();
                    // If something has changed, the client comes back and reads what is new.
                    let now = ask(stranger, token).await?;
                    if now.as_ref() != Ok(&member) || rooms_of(&member).as_ref() != Ok(&rooms) {
                        return Ok(());
                    }
                }
            }
        };
        tokio::select! {
            result = pass_on => result,
            result = listen => result,
            result = look => result,
        }
    }

    fn enter(&self, rooms: &[String], author: &Author, to: &mpsc::Sender<Vec<u8>>) -> Visit<'_> {
        let mut open = self.open();
        let all = open.values().flat_map(|room| &room.here);
        let connection = all.map(|here| here.connection).max().unwrap_or(0) + 1;
        for name in rooms {
            let room = open.entry(name.clone()).or_insert_with(|| {
                let mut written = Written::default();
                let log = Log::open(self.folder.join(name), &mut written);
                Open {
                    written,
                    log,
                    here: Vec::new(),
                }
            });
            room.here.push(Here {
                connection,
                author: author.clone(),
                to: to.clone(),
            });
            let here = room.here.last().expect("they have just come");
            let messages = room.written.messages();
            in_parts(
                messages.map(|entry| entry.for_person(author, true)),
                |part| here.tell(name, &ToClient::Said(part)),
            );
            room.show_people(name);
        }
        Visit {
            rooms: self,
            connection,
            author: author.clone(),
            to: to.downgrade(),
        }
    }

    fn update_typing(&self, rooms: &[String]) {
        let mut open = self.open();
        for name in rooms {
            if let Some(room) = open.get_mut(name) {
                let Open { written, here, .. } = &mut *room;
                if written.update_typing(|person| here.iter().any(|one| one.author.id == person)) {
                    room.show_typing(name);
                }
            }
        }
    }
}

/// Asks the part that knows the tokens. The inner error is for the person.
async fn ask(stranger: &Stranger, token: &[u8]) -> io::Result<Result<Member, String>> {
    let mut login = connect_login(stranger).await?;
    send(&mut login, &ToServer::JoinRooms(token).to_bytes()).await?;
    let answer = receive(&mut login).await?;
    let answer = answer.ok_or(ErrorKind::UnexpectedEof)?;
    match answer.to_client() {
        Ok(Some(ToClient::Report(member))) => Ok(Ok(serde_json::from_str(member)?)),
        Ok(Some(ToClient::Refused(reason))) => Ok(Err(reason.into())),
        _ => Err(ErrorKind::InvalidData.into()),
    }
}

impl Here {
    fn tell(&self, room: &str, message: &ToClient) {
        let message = &message.to_bytes();
        let _ = self
            .to
            .try_send(ToClient::InRoom(InRoom { room, message }).to_bytes());
    }
}

impl Open {
    fn show(&self, room: &str, number: u64, is_new: bool) {
        if let Some(entry) = self.written.get(number) {
            for here in &self.here {
                let said = entry.for_person(&here.author, is_new);
                here.tell(room, &ToClient::Said(vec![said]));
            }
        }
    }

    fn show_typing(&self, room: &str) {
        for here in &self.here {
            here.tell(room, &ToClient::Typing(self.written.typing(here.author.id)));
        }
    }

    /// Each person once, also if they have several desktops open.
    fn show_people(&self, room: &str) {
        for here in &self.here {
            let mut people: Vec<Person> = Vec::new();
            for Here { author, .. } in &self.here {
                if people.iter().all(|one| one.number != author.id) {
                    people.push(Person {
                        number: author.id,
                        name: author.name.as_str().into(),
                        access: Access::Watching,
                        is_you: author.is(&here.author),
                        asks_for_control: false,
                        picture: Cow::default(),
                        is_agent: false,
                    });
                }
            }
            here.tell(room, &ToClient::People(people));
        }
    }
}

/// A connection to the rooms, until this is dropped.
struct Visit<'a> {
    rooms: &'a Rooms,
    connection: u64,
    author: Author,
    to: mpsc::WeakSender<Vec<u8>>,
}

impl Visit<'_> {
    fn tell(&self, message: &ToClient) {
        if let Some(to) = self.to.upgrade() {
            let _ = to.try_send(message.to_bytes());
        }
    }

    fn hear(&self, name: &str, message: &Received, pace: &mut Pace) {
        let author = &self.author;
        let mut open = self.rooms.open();
        let Some(room) = open.get_mut(name) else {
            return;
        };
        let blocked = |reason| {
            let message = &ToClient::Blocked(reason).to_bytes();
            self.tell(&ToClient::InRoom(InRoom {
                room: name,
                message,
            }));
        };
        match message.to_server() {
            Ok(Some(ToServer::Say(message))) => {
                let text = match clean(&message) {
                    Ok(None) => return,
                    Ok(Some(text)) if pace.allows(Instant::now()) => text,
                    Ok(_) => return blocked(chat::TOO_MANY),
                    Err(reason) => return blocked(reason),
                };
                let Some((number, is_new)) = room.written.write(author, text, &message) else {
                    return;
                };
                room.log.add(&room.written, number, is_new);
                let stopped = room.written.stop_typing(author.id);
                room.show(name, number, is_new);
                if stopped {
                    room.show_typing(name);
                }
            }
            Ok(Some(ToServer::React {
                message,
                emoji,
                is_on,
            })) => {
                let entry = room.written.find(message);
                if pace.allows(Instant::now())
                    && entry.is_some_and(|entry| entry.react(author, emoji, is_on))
                {
                    room.log.add(&room.written, message, false);
                    room.show(name, message, false);
                }
            }
            Ok(Some(ToServer::Unsay(number))) if room.written.may_remove(author, number) => {
                room.written.remove(number);
                room.log.remove(number);
                for here in &room.here {
                    here.tell(name, &ToClient::Said(vec![gone(number)]));
                }
            }
            Ok(Some(ToServer::Typing)) if room.written.types(author.id) => room.show_typing(name),
            _ => {}
        }
    }
}

impl Drop for Visit<'_> {
    fn drop(&mut self) {
        for (name, room) in &mut *self.rooms.open() {
            let before = room.here.len();
            room.here.retain(|here| here.connection != self.connection);
            if room.here.len() < before {
                room.show_people(name);
            }
        }
    }
}

/// What a room looks like in its folder. Every change is a new line, so that nothing that was there
/// before can break.
struct Log {
    folder: PathBuf,
    /// Since it was last tidied.
    lines: usize,
}

/// After how many lines to tidy up.
const LINES: usize = 5000;

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Line {
    number: u64,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    is_gone: bool,
    #[serde(default)]
    person: String,
    #[serde(default)]
    text: String,
    #[serde(default)]
    time: u64,
    #[serde(default, skip_serializing_if = "is_zero")]
    reply_to: u64,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    has_changed: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    has_image: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    reactions: Vec<(String, Vec<String>)>,
}

#[expect(clippy::trivially_copy_pass_by_ref, reason = "Serde wants it so")]
fn is_zero(number: &u64) -> bool {
    *number == 0
}

fn author(person: &str) -> Author {
    Member {
        person: person.into(),
        groups: Vec::new(),
    }
    .author()
}

impl Line {
    fn new(entry: &Entry) -> Self {
        let reactions = entry.reactions.iter();
        let names = |people: &[Author]| people.iter().map(|one| one.name.clone()).collect();
        Self {
            number: entry.number,
            is_gone: false,
            person: entry.author.name.clone(),
            text: entry.text.clone(),
            time: entry.time,
            reply_to: entry.reply_to,
            has_changed: entry.has_changed,
            has_image: entry.has_image,
            reactions: reactions
                .map(|(emoji, people)| (emoji.clone(), names(people)))
                .collect(),
        }
    }
}

impl Log {
    /// Reads what is there, and writes it down again without what is too old.
    fn open(folder: PathBuf, written: &mut Written) -> Self {
        let mut log = Self { folder, lines: 0 };
        if let Err(reason) = log.read(written).and_then(|()| log.tidy(written)) {
            log!("Can't use {}: {reason}", log.folder.display());
        }
        log
    }

    fn file(&self) -> PathBuf {
        self.folder.join("messages.jsonl")
    }

    fn image(&self, number: u64) -> PathBuf {
        self.folder.join(format!("{number}.image"))
    }

    fn read(&self, written: &mut Written) -> io::Result<()> {
        fs::create_dir_all(&self.folder)?;
        let file = match File::open(self.file()) {
            Err(reason) if reason.kind() == ErrorKind::NotFound => return Ok(()),
            other => other?,
        };
        let mut lines = BTreeMap::new();
        for line in BufReader::new(file).lines() {
            // The last one is broken if the computer has lost power.
            if let Ok(line) = serde_json::from_str::<Line>(&line?) {
                lines.insert(line.number, line);
            }
        }
        for line in lines.into_values().filter(|line| !line.is_gone) {
            let image = line.has_image.then(|| fs::read(self.image(line.number)));
            let people = |names: Vec<String>| names.iter().map(|name| author(name)).collect();
            let entry = Entry {
                number: line.number,
                text: line.text,
                time: line.time,
                has_changed: line.has_changed,
                has_image: line.has_image,
                image: image.and_then(Result::ok).unwrap_or_default(),
                reactions: line
                    .reactions
                    .into_iter()
                    .map(|(emoji, names)| (emoji, people(names)))
                    .collect(),
                ..Entry::new(author(&line.person), line.reply_to, None)
            };
            written.restore(entry);
        }
        Ok(())
    }

    fn tidy(&mut self, written: &Written) -> io::Result<()> {
        let new = self.folder.join("messages.new");
        let mut file = File::create(&new)?;
        for entry in written.messages() {
            write_line(&mut file, &Line::new(entry))?;
        }
        file.sync_all()?;
        fs::rename(new, self.file())?;
        let kept: Vec<_> = written
            .messages()
            .filter(|entry| !entry.image.is_empty())
            .map(|entry| self.image(entry.number))
            .collect();
        for file in fs::read_dir(&self.folder)?.flatten() {
            let path = file.path();
            if path.extension().is_some_and(|end| end == "image") && !kept.contains(&path) {
                fs::remove_file(path)?;
            }
        }
        self.lines = 0;
        Ok(())
    }

    fn add(&mut self, written: &Written, number: u64, is_new: bool) {
        let Some(entry) = written.get(number) else {
            return;
        };
        let image = if is_new && entry.has_image {
            fs::write(self.image(number), &entry.image)
        } else {
            Ok(())
        };
        let result = image.and_then(|()| self.write(&Line::new(entry)));
        let tidied = if self.lines > LINES {
            self.tidy(written)
        } else {
            Ok(())
        };
        self.report(result.and(tidied));
    }

    fn remove(&mut self, number: u64) {
        let _ = fs::remove_file(self.image(number));
        let result = self.write(&Line {
            number,
            is_gone: true,
            person: String::new(),
            text: String::new(),
            time: 0,
            reply_to: 0,
            has_changed: false,
            has_image: false,
            reactions: Vec::new(),
        });
        self.report(result);
    }

    fn write(&mut self, line: &Line) -> io::Result<()> {
        self.lines += 1;
        let mut options = OpenOptions::new();
        write_line(
            &mut options.append(true).create(true).open(self.file())?,
            line,
        )
    }

    /// People can go on, but the room forgets this when the service restarts.
    fn report(&self, result: io::Result<()>) {
        if let Err(reason) = result {
            log!("Can't write in {}: {reason}", self.folder.display());
        }
    }
}

/// In one piece, so that lines don't mix.
fn write_line(to: &mut File, line: &Line) -> io::Result<()> {
    let mut text = serde_json::to_vec(line)?;
    text.push(b'\n');
    to.write_all(&text)
}

#[cfg(test)]
mod tests;
