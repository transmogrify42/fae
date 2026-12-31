//! Keeps recordings of desktops on the disk, encrypted. `docs/PLAN.md` has the design.

mod notes;
mod sealing;

use super::account::{account, own_name};
use super::system;
use fae_protocol::Received;
use notes::{Busy, Note};
pub use notes::{Front, Line, Screen, simple};
use sealing::{Keys, MOST_PIECES, Seal};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};
use std::ffi::OsStr;
use std::fs::{self, File};
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, RecvTimeoutError, SyncSender, TrySendError, sync_channel};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// How many messages may wait for the disk.
const WAITING: usize = 512;

/// How often what has come goes to the disk.
const PAUSE: Duration = Duration::from_secs(1);

/// As soon as there is this much, it goes there earlier.
const PART: usize = 1 << 20;

/// This much space stays free for everything else.
const SPACE: u64 = 1 << 30;

pub const DAY: Duration = HOUR.saturating_mul(24);

/// What an administrator can decide.
#[derive(Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields, rename_all = "kebab-case")]
pub(crate) struct Settings {
    /// Where the recordings are. Each account has its own folder there.
    folder: Option<PathBuf>,
    /// How long to keep them.
    days: Option<u32>,
    /// How far desktops may remember at most.
    remember_hours: Option<u32>,
    /// Whether to read the text on the screen, for searching. Without this, it is read.
    read_text: Option<bool>,
}

/// Whether there is enough space there for something that isn't necessary.
pub fn has_space(folder: &Path) -> bool {
    system::free_space(folder).is_none_or(|free| free >= SPACE)
}

/// What a recording is about.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct About {
    /// The desktop's name and number.
    pub title: String,
    /// Several people can use the same account.
    pub owner: String,
    /// Who started it.
    pub by: String,
    /// Different each time that a desktop starts.
    pub session: String,
    pub started: SystemTime,
    /// None while it goes on, or if the desktop couldn't finish it.
    pub length: Option<Duration>,
    /// It forgets what is older than this.
    pub remembers: Option<Duration>,
}

/// All recordings of this account.
#[derive(Clone)]
pub struct Store {
    folder: PathBuf,
    keys: PathBuf,
    keeps: Option<Duration>,
    /// How far a desktop may remember.
    pub remembers_at_most: Duration,
    /// Whether searching should find the text on the screen.
    pub reads_text: bool,
}

/// The most that clients can ask for, which is thousands of years. It means that nothing expires.
pub const FOREVER: Duration = Duration::from_secs(60 * u32::MAX as u64);

const HOUR: Duration = Duration::from_secs(60 * 60);

/// The file with how much of their past desktops keep.
const WISHES: &str = "time-travel.toml";

impl Store {
    pub fn open() -> Result<Self, String> {
        let state = system::state_folder();
        let state = state.ok_or("You have no home folder, so Fae can't keep recordings")?;
        let file = Path::new(system::RECORDINGS);
        let settings: Settings = match fs::read_to_string(file) {
            Ok(text) => toml::from_str(&text).map_err(|reason| reason.to_string()),
            Err(reason) if reason.kind() == ErrorKind::NotFound => Ok(Settings::default()),
            Err(reason) => Err(reason.to_string()),
        }
        .map_err(|reason| format!("Can't use {}: {reason}", file.display()))?;
        let folder = settings.folder.map(|folder| folder.join(own_name()));
        let keeps = settings.days.map(|days| DAY * days);
        // How much to keep is up to each person, unless the administrator has a limit.
        let remembers = settings
            .remember_hours
            .map_or(FOREVER, |hours| HOUR * hours);
        Ok(Self {
            folder: folder.unwrap_or_else(|| state.join("recordings")),
            keys: state.join("recording-keys"),
            keeps,
            remembers_at_most: keeps.map_or(remembers, |keeps| remembers.min(keeps)),
            reads_text: settings.read_text.unwrap_or(true),
        })
    }

    /// How much of their past this account's desktops keep, by owner and in minutes.
    fn wishes(&self) -> BTreeMap<String, u32> {
        let text = fs::read_to_string(self.keys.with_file_name(WISHES));
        let wishes = text.ok().and_then(|text| toml::from_str(&text).ok());
        wishes.unwrap_or_default()
    }

    /// How much this account's owner wants desktops to keep of their past.
    pub fn wish(&self) -> Duration {
        let minutes = self.wishes().get(&account().name).copied();
        Duration::from_secs(60) * minutes.unwrap_or(0)
    }

    /// Remembers that for the next desktops.
    pub fn set_wish(&self, minutes: u32) -> Result<(), String> {
        let file = self.keys.with_file_name(WISHES);
        let problem = |reason: String| format!("Can't write {}: {reason}", file.display());
        let mut wishes = self.wishes();
        wishes.insert(account().name.clone(), minutes);
        let text = toml::to_string(&wishes).map_err(|reason| problem(reason.to_string()))?;
        system::make_private_folder(&self.keys)
            .and_then(|()| fs::write(&file, text))
            .map_err(|reason| problem(reason.to_string()))
    }

    /// Starts one.
    pub fn record(&self, about: About) -> Result<Recorder, String> {
        let problem = |reason| format!("Can't write in {}: {reason}", self.folder.display());
        let since = about.started.duration_since(UNIX_EPOCH).unwrap_or_default();
        let mut chance = [0; 4];
        aws_lc_rs::rand::fill(&mut chance).map_err(|_| "Can't make a key")?;
        let id = format!("{}-{:08x}", since.as_secs(), u32::from_le_bytes(chance));
        let folder = self.folder.join(&id);
        let remembers = Arc::new(Mutex::new(about.remembers));
        system::make_private_folder(&self.keys).map_err(problem)?;
        system::make_private_folder(&folder).map_err(problem)?;
        let writing = Writing {
            id: id.clone(),
            store: self.clone(),
            keys: Keys::new()?,
            remembers: Arc::clone(&remembers),
            started: Instant::now(),
            about,
            piece: None,
            notes: None,
            screen: Screen::default(),
            with_icons: HashSet::new(),
            next: 0,
        };
        writing.save_keys().map_err(problem)?;
        writing.save_about()?;
        writing.make_space()?;
        let (to, from) = sync_channel(WAITING);
        let thread = std::thread::Builder::new()
            .name("recording".into())
            .spawn(move || writing.run(&from))
            .map_err(problem)?;
        Ok(Recorder {
            id,
            remembers,
            to: Some(to),
            thread: Some(thread),
        })
    }

    /// Those that are there and haven't expired, oldest first. Deletes the others.
    pub fn list(&self) -> Vec<Recording> {
        let Ok(folders) = fs::read_dir(&self.folder) else {
            return Vec::new();
        };
        let ids = folders.flatten().map(|folder| folder.file_name());
        let ids = ids.filter_map(|id| id.into_string().ok());
        let mut all: Vec<_> = ids.filter_map(|id| self.find(&id).ok()).collect();
        all.sort_by_key(|recording| recording.about.started);
        all
    }

    pub fn find(&self, id: &str) -> Result<Recording, String> {
        const GONE: &str = "This recording is gone";
        // It is part of a path.
        let is_fine = |letter: char| letter.is_ascii_hexdigit() || letter == '-';
        if id.is_empty() || !id.chars().all(is_fine) {
            return Err(GONE.into());
        }
        let keys = fs::read(self.keys.join(id)).ok();
        let keys = keys.and_then(|keys| Keys::read(&keys)).ok_or(GONE)?;
        let folder = self.folder.join(id);
        let about = fs::read(folder.join(ABOUT)).ok();
        let about = about.and_then(|sealed| keys.open_about(&sealed));
        let about: About = about
            .and_then(|about| serde_json::from_slice(&about).ok())
            .ok_or("This recording is damaged")?;
        if about.owner != account().name {
            return Err(GONE.into());
        }
        let mut recording = Recording {
            id: id.to_owned(),
            about,
            pieces: Vec::new(),
            bytes: 0,
            end: Duration::ZERO,
            keys,
            folder,
        };
        recording.look();
        // What a desktop remembers counts from the last moment, and other recordings from the first.
        let (since, keeps) = match recording.about.remembers {
            // Whoever wants more now wants that for the days before as well.
            Some(remembers) => (
                recording.end,
                Some(remembers.max(self.wish().min(self.remembers_at_most))),
            ),
            None => (Duration::ZERO, self.keeps),
        };
        let age = recording.about.started.elapsed().unwrap_or_default();
        if keeps.is_some_and(|keeps| age.saturating_sub(since) > keeps) {
            self.delete(id)?;
            return Err(GONE.into());
        }
        Ok(recording)
    }

    /// Deletes the oldest of what desktops have remembered, to free this many bytes. Returns false
    /// and deletes nothing if there isn't that much.
    fn make_space(&self, missing: u64) -> bool {
        let mut freed = 0;
        let mut old = Vec::new();
        for recording in self.list() {
            if freed >= missing {
                break;
            }
            // Those without a length may still go on.
            if recording.about.remembers.is_some() && recording.about.length.is_some() {
                freed += recording.bytes;
                old.push(recording.id);
            }
        }
        freed >= missing && old.iter().all(|id| self.delete(id).is_ok())
    }

    /// The keys go first. Without them, nobody can use what is left.
    pub fn delete(&self, id: &str) -> Result<(), String> {
        let problem = |reason| format!("Can't delete the recording: {reason}");
        let keys = self.keys.join(id);
        let mut file = system::private_file();
        let file = file.write(true).open(&keys);
        if let Ok(mut file) = file {
            let length = file.metadata().map_or(0, |about| about.len());
            let nothing = vec![0; usize::try_from(length).unwrap_or_default()];
            file.write_all(&nothing).map_err(problem)?;
            file.sync_all().map_err(problem)?;
            drop(file);
            fs::remove_file(&keys).map_err(problem)?;
        }
        match fs::remove_dir_all(self.folder.join(id)) {
            Err(reason) if reason.kind() != ErrorKind::NotFound => Err(problem(reason)),
            _ => Ok(()),
        }
    }
}

const ABOUT: &str = "about";

/// A part of a recording that can be played without those before it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Piece {
    pub number: u64,
    /// Since the recording started.
    pub start: Duration,
}

impl Piece {
    fn file(self) -> String {
        format!("{:08}-{}", self.number, self.start.as_millis())
    }

    /// The file with what was on the screen.
    fn notes(self) -> String {
        format!("{}-notes", self.file())
    }

    fn from_file(name: &OsStr) -> Option<Self> {
        let (number, start) = name.to_str()?.split_once('-')?;
        let number = number.parse().ok()?;
        (number < MOST_PIECES).then_some(())?;
        Some(Self {
            number,
            start: Duration::from_millis(start.parse().ok()?),
        })
    }
}

/// One that is on the disk. It may still go on.
pub struct Recording {
    pub id: String,
    pub about: About,
    pub pieces: Vec<Piece>,
    pub bytes: u64,
    /// Since it started.
    pub end: Duration,
    keys: Keys,
    pub folder: PathBuf,
}

impl Recording {
    fn look(&mut self) {
        let Ok(files) = fs::read_dir(&self.folder) else {
            return;
        };
        let mut last = self.about.started;
        for file in files.flatten() {
            let Ok(about) = file.metadata() else { continue };
            self.bytes += about.len();
            if let Some(piece) = Piece::from_file(&file.file_name()) {
                self.pieces.push(piece);
                last = about.modified().map_or(last, |modified| modified.max(last));
            }
        }
        self.pieces.sort_by_key(|piece| piece.number);
        let until_last = last.duration_since(self.about.started).unwrap_or_default();
        self.end = self.about.length.unwrap_or(until_last);
    }

    /// The messages in this piece, one after the other: when each came in milliseconds since the
    /// recording started, and how long it is, both as four bytes with the lowest first. Then the
    /// message.
    pub fn read(&self, number: u64) -> Result<Vec<u8>, String> {
        self.read_file(number, false)
    }

    /// Either the messages in this piece, or the notes about it.
    fn read_file(&self, number: u64, notes: bool) -> Result<Vec<u8>, String> {
        let gone = || "This part of the recording is gone".to_owned();
        let piece = self.pieces.iter().find(|piece| piece.number == number);
        let piece = piece.ok_or_else(gone)?;
        let (seal, file) = if notes {
            (self.keys.notes(number), piece.notes())
        } else {
            (self.keys.piece(number), piece.file())
        };
        let mut seal = seal.ok_or_else(gone)?;
        let sealed = fs::read(self.folder.join(file)).map_err(|_| gone())?;
        let mut rest = &sealed[..];
        let mut messages = Vec::with_capacity(sealed.len());
        // The last part may not be complete yet.
        while let Some((length, after)) = rest.split_first_chunk()
            && let Some((part, after)) =
                after.split_at_checked(u32::from_le_bytes(*length) as usize)
        {
            messages.extend(seal.open(part).ok_or("This recording is damaged")?);
            rest = after;
        }
        Ok(messages)
    }
}

/// What `Recording::read` returns, one after the other. Those that are damaged are left out.
pub fn messages(mut piece: &[u8]) -> impl Iterator<Item = (u32, Received)> {
    std::iter::from_fn(move || {
        let (at, rest) = piece.split_first_chunk()?;
        let (length, rest) = rest.split_first_chunk()?;
        let (message, rest) = rest.split_at_checked(u32::from_le_bytes(*length) as usize)?;
        piece = rest;
        Some((u32::from_le_bytes(*at), Received::read(message)))
    })
    .filter_map(|(at, message)| Some((at, message?)))
}

struct Taken {
    at: Instant,
    what: What,
}

enum What {
    Message {
        /// It is a whole picture, and another piece starts here.
        starts: bool,
        message: Arc<[u8]>,
    },
    Screen(Arc<Screen>),
    /// What people did since then.
    Busy(Instant, u8),
}

/// Where a recording that goes on gets its messages. It ends when this is dropped.
pub struct Recorder {
    pub id: String,
    remembers: Arc<Mutex<Option<Duration>>>,
    /// Both are None only while it ends.
    to: Option<SyncSender<Taken>>,
    thread: Option<JoinHandle<Result<(), String>>>,
}

/// What happened to a message.
#[derive(Debug, PartialEq)]
pub enum Kept {
    Yes,
    /// The disk is too slow. There has to be another whole picture before the next one.
    TooMuch,
    /// It can't go on.
    Ended,
}

impl Recorder {
    pub fn keep(&self, starts: bool, message: &Arc<[u8]>) -> Kept {
        let what = What::Message {
            starts,
            message: Arc::clone(message),
        };
        self.take(Instant::now(), what)
    }

    /// Writes down what is on the screen since then.
    pub fn note(&self, at: Instant, screen: &Arc<Screen>) -> Kept {
        self.take(at, What::Screen(Arc::clone(screen)))
    }

    /// Writes down in how many percent of the seconds until now people did something.
    pub fn note_busy(&self, since: Instant, percent: u8) -> Kept {
        self.take(Instant::now(), What::Busy(since, percent))
    }

    fn take(&self, at: Instant, what: What) -> Kept {
        let to = self.to.as_ref().expect("it has not ended");
        match to.try_send(Taken { at, what }) {
            Ok(()) => Kept::Yes,
            Err(TrySendError::Full(_)) => Kept::TooMuch,
            Err(TrySendError::Disconnected(_)) => Kept::Ended,
        }
    }

    /// Whether it can't go on.
    pub fn has_ended(&self) -> bool {
        self.thread.as_ref().is_none_or(JoinHandle::is_finished)
    }

    /// From the next piece on, it forgets what is older than this.
    pub fn remember(&self, how_long: Duration) {
        *self.remembers.lock().expect("nothing panics with it") = Some(how_long);
    }

    /// Waits until everything is on the disk. Fails if something went wrong.
    pub fn end(mut self) -> Result<(), String> {
        self.finish()
    }

    fn finish(&mut self) -> Result<(), String> {
        drop(self.to.take());
        let Some(thread) = self.thread.take() else {
            return Ok(());
        };
        thread
            .join()
            .unwrap_or_else(|_| Err("The recording ended by accident".into()))
    }
}

impl Drop for Recorder {
    fn drop(&mut self) {
        if let Err(reason) = self.finish() {
            log!("{reason}");
        }
    }
}

struct Writing {
    id: String,
    store: Store,
    keys: Keys,
    started: Instant,
    about: About,
    /// What `about` should say about that.
    remembers: Arc<Mutex<Option<Duration>>>,
    piece: Option<(File, Seal)>,
    /// The same for what is on the screen.
    notes: Option<(File, Seal)>,
    /// The last that is known about it.
    screen: Screen,
    /// The apps that this piece has icons of.
    with_icons: HashSet<String>,
    /// The number of the next piece.
    next: u64,
}

impl Writing {
    fn run(mut self, messages: &Receiver<Taken>) -> Result<(), String> {
        let mut waiting = Vec::new();
        let mut since = Instant::now();
        let written = loop {
            let left = if waiting.is_empty() {
                Duration::MAX
            } else {
                PAUSE.saturating_sub(since.elapsed())
            };
            let taken = match messages.recv_timeout(left) {
                Ok(taken) => Some(taken),
                Err(RecvTimeoutError::Timeout) => None,
                Err(RecvTimeoutError::Disconnected) => break self.write(&mut waiting),
            };
            let taken = match taken.map(|taken| (taken.at, taken.what)) {
                Some((at, What::Message { starts, message })) => Some((at, starts, message)),
                Some((at, what)) => {
                    let at = at.saturating_duration_since(self.started);
                    if let Err(reason) = self.note(at, &what) {
                        break Err(reason);
                    }
                    continue;
                }
                None => None,
            };
            let starts = taken.as_ref().is_some_and(|(_, starts, _)| *starts);
            if (taken.is_none() || starts || waiting.len() >= PART)
                && let Err(reason) = self.write(&mut waiting)
            {
                break Err(reason);
            }
            let Some((at, _, message)) = taken else {
                continue;
            };
            let at = at.saturating_duration_since(self.started);
            if starts && let Err(reason) = self.start_piece(at) {
                break Err(reason);
            }
            // Nothing can be shown before the first whole picture.
            if self.piece.is_some() {
                if waiting.is_empty() {
                    since = Instant::now();
                }
                waiting.extend((at.as_millis() as u32).to_le_bytes());
                waiting.extend((message.len() as u32).to_le_bytes());
                waiting.extend(&message[..]);
            }
        };
        self.about.length = Some(self.started.elapsed());
        // It can be deleted by now.
        if self.store.keys.join(&self.id).exists() {
            self.save_about()?;
        }
        written.map_err(|reason| format!("The recording ended: {reason}"))
    }

    fn write(&mut self, waiting: &mut Vec<u8>) -> Result<(), String> {
        match self.piece.as_mut().filter(|_| !waiting.is_empty()) {
            Some(piece) => write_part(piece, std::mem::take(waiting)),
            None => Ok(()),
        }
    }

    fn note(&mut self, at: Duration, what: &What) -> Result<(), String> {
        match what {
            What::Screen(screen) => self.note_screen(at, screen),
            What::Busy(since, percent) => {
                let since = since.saturating_duration_since(self.started);
                let busy = Busy {
                    since: since.as_millis() as u32,
                    percent: *percent,
                };
                self.write_note(&Note::busy(at, busy))
            }
            What::Message { .. } => Ok(()),
        }
    }

    fn note_screen(&mut self, at: Duration, screen: &Screen) -> Result<(), String> {
        let note = Note::new(at, &self.screen, screen);
        self.screen = screen.clone();
        let Some(mut note) = note.filter(|_| self.notes.is_some()) else {
            return Ok(());
        };
        if let Some(app) = note.app().filter(|_| !screen.icon.is_empty())
            && self.with_icons.insert(app.to_owned())
        {
            note.add_icon(&screen.icon);
        }
        self.write_note(&note)
    }

    fn write_note(&mut self, note: &Note) -> Result<(), String> {
        // Without a piece, the next one begins with what is on the screen.
        let Some(notes) = &mut self.notes else {
            return Ok(());
        };
        let mut line = serde_json::to_vec(note).map_err(|reason| reason.to_string())?;
        line.push(b'\n');
        write_part(notes, line)
    }

    fn start_piece(&mut self, start: Duration) -> Result<(), String> {
        self.piece = None;
        let remembers = *self.remembers.lock().expect("nothing panics with it");
        if remembers != self.about.remembers {
            self.about.remembers = remembers;
            self.save_about()?;
        }
        if let Some(remembers) = remembers {
            self.forget(start.saturating_sub(remembers))?;
        }
        self.make_space()?;
        let number = self.next;
        self.next += 1;
        if self.next >= MOST_PIECES {
            return Err("it is too long".into());
        }
        // The next key comes from the last one, so this never has to go far back.
        let seal = self.keys.piece(number).ok_or("its key is gone")?;
        let notes = self.keys.notes(number).ok_or("its key is gone")?;
        let piece = Piece { number, start };
        let folder = self.folder();
        let create = |name| {
            let mut file = system::private_file();
            let file = file.write(true).create_new(true);
            let file = file.open(folder.join(name));
            file.map_err(|reason| reason.to_string())
        };
        self.piece = Some((create(piece.file())?, seal));
        self.notes = Some((create(piece.notes())?, notes));
        self.with_icons.clear();
        // What is on the screen already belongs to this piece as well.
        let screen = std::mem::take(&mut self.screen);
        self.note_screen(start, &screen)
    }

    /// Deletes all pieces that end before this.
    fn forget(&mut self, before: Duration) -> Result<(), String> {
        let files = fs::read_dir(self.folder()).map_err(|reason| reason.to_string())?;
        let names = files.flatten().map(|file| file.file_name());
        let mut pieces: Vec<_> = names.filter_map(|name| Piece::from_file(&name)).collect();
        pieces.sort_by_key(|piece| piece.number);
        // Each one ends where the next one starts.
        let old = pieces.windows(2).take_while(|two| two[1].start < before);
        let old = old.count();
        if old == 0 {
            return Ok(());
        }
        self.keys.forget_before(pieces[old].number);
        self.save_keys().map_err(|reason| reason.to_string())?;
        for piece in &pieces[..old] {
            for name in [piece.file(), piece.notes()] {
                let gone = fs::remove_file(self.folder().join(name));
                gone.map_err(|reason| reason.to_string())?;
            }
        }
        Ok(())
    }

    fn folder(&self) -> PathBuf {
        self.store.folder.join(&self.id)
    }

    /// In place, so that the old keys aren't left somewhere on the disk.
    fn save_keys(&self) -> std::io::Result<()> {
        let mut file = system::private_file();
        let mut file = file
            .write(true)
            .create(true)
            .truncate(false)
            .open(self.store.keys.join(&self.id))?;
        file.write_all(&self.keys.bytes())?;
        file.sync_all()
    }

    fn save_about(&self) -> Result<(), String> {
        let about = serde_json::to_vec(&self.about).map_err(|reason| reason.to_string())?;
        let sealed = self.keys.seal_about(&about)?;
        let new = self.folder().join("new");
        let mut file = system::private_file();
        let file = file.write(true).create(true).truncate(true).open(&new);
        file.and_then(|mut file| file.write_all(&sealed))
            .and_then(|()| fs::rename(&new, self.folder().join(ABOUT)))
            .map_err(|reason| format!("Can't write {}: {reason}", new.display()))
    }

    fn make_space(&self) -> Result<(), String> {
        let free = system::free_space(&self.folder());
        let missing = free.map_or(0, |free| SPACE.saturating_sub(free));
        if missing > 0 && !self.store.make_space(missing) {
            return Err("The disk is almost full".into());
        }
        Ok(())
    }
}

/// Each part has its length in front.
fn write_part((file, seal): &mut (File, Seal), part: Vec<u8>) -> Result<(), String> {
    let sealed = seal.close(part);
    let part = [&(sealed.len() as u32).to_le_bytes()[..], &sealed].concat();
    file.write_all(&part).map_err(|reason| reason.to_string())
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    pub fn store(name: &str) -> Store {
        let folder =
            std::env::temp_dir().join(format!("fae-recordings-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        Store {
            keys: folder.join("keys"),
            folder: folder.join("recordings"),
            keeps: None,
            remembers_at_most: HOUR,
            reads_text: true,
        }
    }

    pub fn about() -> About {
        About {
            title: ":5".into(),
            owner: account().name.clone(),
            by: "Zoe".into(),
            session: "1".into(),
            started: SystemTime::now(),
            length: None,
            remembers: None,
        }
    }

    /// A recording from this many days ago, with these windows one after the other: the app, the
    /// title and the text.
    pub fn noted(store: &Store, days: u32, windows: &[(&str, &str, &[&str])]) {
        let recorder = store.record(About {
            started: SystemTime::now() - DAY * days,
            ..about()
        });
        let recorder = recorder.unwrap();
        assert_eq!(recorder.keep(true, &message("whole")), Kept::Yes);
        for (index, (app, title, lines)) in windows.iter().enumerate() {
            let line = |text: &&str| Line {
                text: (*text).into(),
                place: [0; 4],
            };
            let screen = Screen {
                front: Front {
                    app: (*app).into(),
                    title: (*title).into(),
                    kind: String::new(),
                },
                icon: Arc::default(),
                lines: lines.iter().map(line).collect(),
            };
            let at = Instant::now() + Duration::from_secs(1 + index as u64);
            assert_eq!(recorder.note(at, &Arc::new(screen)), Kept::Yes);
        }
        recorder.end().unwrap();
    }

    fn message(text: &str) -> Arc<[u8]> {
        text.as_bytes().into()
    }

    fn texts(piece: &[u8]) -> Vec<String> {
        let mut rest = piece;
        let mut texts = Vec::new();
        while let Some((head, after)) = rest.split_first_chunk::<8>() {
            let length = u32::from_le_bytes(head[4..].try_into().unwrap()) as usize;
            texts.push(String::from_utf8(after[..length].to_vec()).unwrap());
            rest = &after[length..];
        }
        texts
    }

    #[test]
    fn recordings_come_back_and_deleted_ones_do_not() {
        let store = store("back");
        let recorder = store.record(about()).unwrap();
        let id = recorder.id.clone();
        assert_eq!(recorder.keep(false, &message("too early")), Kept::Yes);
        for text in ["one", "two", "three"] {
            recorder.keep(text != "two", &message(text));
        }
        recorder.end().unwrap();

        let listed = store.list();
        assert_eq!(listed.len(), 1);
        let recording = &listed[0];
        assert!(recording.about.length.is_some());
        assert_eq!(recording.pieces.len(), 2);
        assert_eq!(texts(&recording.read(0).unwrap()), ["one", "two"]);
        assert_eq!(texts(&recording.read(1).unwrap()), ["three"]);
        assert!(recording.read(2).is_err());

        // Nothing of it is there in the clear.
        let folder = store.folder.join(&id);
        for file in fs::read_dir(&folder).unwrap() {
            let bytes = fs::read(file.unwrap().path()).unwrap();
            assert!(
                !bytes
                    .windows(3)
                    .any(|part| part == b"one" || part == b"Zoe")
            );
        }

        // With a copy of the files from before, there is still no key.
        let copies: Vec<_> = fs::read_dir(&folder).unwrap().flatten().collect();
        let copies: Vec<_> = copies
            .iter()
            .map(|file| (file.path(), fs::read(file.path()).unwrap()))
            .collect();
        store.delete(&id).unwrap();
        assert!(store.list().is_empty());
        fs::create_dir_all(&folder).unwrap();
        for (path, bytes) in copies {
            fs::write(path, bytes).unwrap();
        }
        assert!(store.find(&id).is_err());
        assert!(store.find("../keys").is_err());
    }

    fn screen(app: &str, title: &str, lines: &[&str]) -> Arc<Screen> {
        let front = Front {
            app: app.into(),
            title: title.into(),
            kind: if app == "Editor" { "Documents" } else { "" }.into(),
        };
        let lines = lines.iter().map(|text| Line {
            text: (*text).into(),
            place: [10, 20, 100, 16],
        });
        Arc::new(Screen {
            front,
            icon: app.as_bytes().into(),
            lines: lines.collect(),
        })
    }

    #[test]
    fn moments_are_found_again() {
        let store = store("moments");
        let recorder = store.record(about()).unwrap();
        let id = recorder.id.clone();
        let start = Instant::now();
        let at = |seconds| start + Duration::from_secs(seconds);
        // What is known before the first picture counts too.
        recorder.note(at(0), &screen("Editor", "Notes", &["Dear Zoe"]));
        recorder.keep(true, &message("one"));
        let now = ["Dear Zoe", "the invoice 1O3 is late"];
        recorder.note(at(5), &screen("Editor", "Notes", &now));
        recorder.note(at(7), &screen("Terminal", "Zoe: ~", &now));
        // It is still there in the next piece, which must be complete, but isn't found twice.
        recorder.keep(true, &message("two"));
        recorder.note(at(20), &screen("Terminal", "Zoe: ~", &["$ ls"]));
        recorder.note(at(30), &screen("Terminal", "Zoe: ~", &now));
        recorder.note_busy(start, 40);
        recorder.end().unwrap();

        let recording = store.find(&id).unwrap();
        let found = |words: &str| -> Vec<_> {
            let moments = recording.search(words, "", "");
            let moments = moments.into_iter().map(|moment| {
                let text = moment.line.map_or(moment.front.title, |line| line.text);
                (moment.at.as_secs(), moment.front.app, text)
            });
            moments.collect()
        };
        let one = |seconds, app: &str, text: &str| (seconds, app.to_owned(), text.to_owned());
        assert_eq!(found("Invoice l03"), [one(5, "Editor", now[1])]);
        let zoe = [one(7, "Terminal", "Zoe: ~"), one(0, "Editor", "Dear Zoe")];
        // The second app starts within the same second as the piece.
        assert_eq!(found("zoe"), zoe);
        assert!(found("invoice zoe").is_empty() && found(" . ").is_empty());
        assert_eq!(recording.search("zoe", "Terminal", "").len(), 1);
        assert_eq!(recording.search("zoe", "", "Documents").len(), 1);
        let apps = recording.apps(0);
        assert_eq!(apps.icons["Terminal"], b"Terminal");
        assert_eq!(apps.icons.len(), 2);
        assert_eq!(apps.busy.len(), 1);
        assert_eq!(apps.busy[0].percent, 40);
        let stretches: Vec<_> = (apps.stretches)
            .into_iter()
            .map(|stretch| (stretch.at.as_secs(), stretch.front.app))
            .collect();
        assert_eq!(stretches, [(0, "Editor".into()), (7, "Terminal".into())]);
        assert_eq!(recording.apps(1).stretches.len(), 1);

        // It starts with what was there already.
        let news = recording.period(Duration::from_secs(6), Duration::from_secs(25));
        let news: Vec<_> = news
            .iter()
            .map(|news| {
                let app = news.front.as_ref().map(|front| &front.app[..]);
                (news.at.as_secs(), app, news.lines.join("|"))
            })
            .collect();
        let start = now.join("|");
        let expected = [(6, Some("Terminal"), start), (20, None, "$ ls".to_owned())];
        assert_eq!(news, expected);
        assert_eq!(recording.period(Duration::ZERO, Duration::MAX).len(), 4);

        // Without the notes, it can still be watched.
        for file in fs::read_dir(store.folder.join(&id)).unwrap().flatten() {
            if file.path().to_str().unwrap().ends_with("-notes") {
                let bytes = fs::read(file.path()).unwrap();
                assert!(!bytes.windows(7).any(|part| part == b"invoice"));
                fs::remove_file(file.path()).unwrap();
            }
        }
        assert!(recording.search("zoe", "", "").is_empty());
        assert_eq!(texts(&recording.read(1).unwrap()), ["two"]);
    }

    #[test]
    fn a_desktop_forgets_what_is_too_old() {
        let store = store("forgets");
        let recorder = store
            .record(About {
                remembers: Some(Duration::from_millis(100)),
                ..about()
            })
            .unwrap();
        let id = recorder.id.clone();
        for number in 0..6 {
            recorder.keep(true, &message(&number.to_string()));
            std::thread::sleep(Duration::from_millis(50));
        }
        recorder.end().unwrap();
        let recording = store.find(&id).unwrap();
        let first = recording.pieces[0].number;
        assert!((2..5).contains(&first), "{first}");
        assert!(recording.read(first - 1).is_err());
        let files = fs::read_dir(store.folder.join(&id)).unwrap().count();
        assert_eq!(files, recording.pieces.len() * 2 + 1);
        assert_eq!(texts(&recording.read(5).unwrap()), ["5"]);
    }

    #[test]
    fn the_past_outlives_its_desktop_until_it_is_too_old() {
        let store = store("outlives");
        let hour_ago = |remembers| About {
            started: SystemTime::now() - HOUR,
            remembers: Some(remembers),
            ..about()
        };
        let kept = store.record(hour_ago(HOUR * 2)).unwrap().id.clone();
        let gone = store.record(hour_ago(HOUR / 2)).unwrap().id.clone();
        let left: Vec<_> = store.list().into_iter().map(|one| one.id).collect();
        assert_eq!(left, [kept]);
        assert!(!store.keys.join(gone).exists());

        // With another choice, days from before stay longer, and never shorter.
        let store = Store {
            remembers_at_most: FOREVER,
            ..store
        };
        let old = store.record(hour_ago(HOUR / 2)).unwrap().id.clone();
        store.set_wish(u32::MAX).unwrap();
        assert!(store.find(&old).is_ok());
        store.set_wish(1).unwrap();
        assert_eq!(store.list().len(), 1);
    }

    #[test]
    fn the_oldest_past_makes_space_if_that_helps() {
        let store = store("space");
        let make = |age, remembers| {
            let about = About {
                started: SystemTime::now() - age,
                remembers,
                ..about()
            };
            let recorder = store.record(about).unwrap();
            let id = recorder.id.clone();
            assert_eq!(recorder.keep(true, &message("whole")), Kept::Yes);
            recorder.end().unwrap();
            id
        };
        let kept = make(HOUR * 3, None);
        let old = make(HOUR * 2, Some(DAY));
        let new = make(HOUR, Some(DAY));
        let left = || -> Vec<_> { store.list().into_iter().map(|one| one.id).collect() };
        assert!(!store.make_space(1 << 40));
        assert_eq!(left(), [kept.clone(), old, new.clone()]);
        assert!(store.make_space(1));
        assert_eq!(left(), [kept, new]);
    }

    #[test]
    fn the_next_desktop_knows_how_much_to_keep() {
        let store = store("wish");
        assert!(store.wish().is_zero());
        store.set_wish(60).unwrap();
        assert_eq!(store.wish(), HOUR);
    }

    #[test]
    fn recordings_expire() {
        let mut store = store("expire");
        let old = About {
            started: SystemTime::now() - DAY * 3,
            ..about()
        };
        let id = store.record(old).unwrap().id.clone();
        assert!(store.find(&id).is_ok());
        store.keeps = Some(DAY * 2);
        assert!(store.list().is_empty());
        assert!(!store.folder.join(&id).exists() && !store.keys.join(&id).exists());
    }
}
