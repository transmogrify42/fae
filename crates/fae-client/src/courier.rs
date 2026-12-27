//! Brings files to the desktop and back, a few at once, without filling the connection. It has
//! its own thread, so that a slow disk holds up nothing else.

use crate::session::Remote;
use crate::tree::{self, Item, UNREADABLE, What};
use fae_protocol::saving::Unfinished;
use fae_protocol::{
    FileInfo, FilePart, FileProgress, FilesTold, FilesWanted, Folder, MayUseFiles, PART, Pace,
    Received, ToClient, ToServer,
};
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// How many files are on their way at once. The others wait.
const AT_ONCE: usize = 4;

/// How often the window hears how far a file is.
const NEWS: Duration = Duration::from_millis(100);

/// What the window asks for, and what happens on the connection.
pub enum Wish {
    /// To this folder in the desktop, or to the one for downloads if that is empty.
    Upload {
        /// Folders go with everything in them.
        files: Vec<PathBuf>,
        folder: String,
        /// The courier ends when nobody can wish for anything, so it has no way to itself.
        back: Sender<Wish>,
    },
    /// The folder with this key is this. Reading it can take a while.
    Read {
        key: u64,
        what: What,
    },
    /// From there to this place on this computer.
    Download {
        path: String,
        size: u64,
        to: PathBuf,
    },
    Stop(u64),
    /// The desktop has forgotten what was on its way before this connection.
    Connected,
    /// Something about files.
    Heard(Received),
}

/// What the window hears.
#[derive(Debug, Clone)]
pub enum News {
    MayUse(MayUseFiles),
    Folder(Folder<'static>),
    Transfer(Transfer),
    /// A document that was printed in the desktop is here.
    Printed(PathBuf),
}

/// A file on its way, or a folder with everything in it.
#[derive(Debug, Clone)]
pub struct Transfer {
    pub key: u64,
    pub name: String,
    pub is_upload: bool,
    /// Something that was printed in the desktop.
    pub is_print: bool,
    pub size: u64,
    pub bytes: u64,
    pub state: State,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum State {
    Waiting,
    Going,
    /// In this folder, here or in the desktop.
    Done(String),
    /// And why.
    Failed(String),
}

/// It ends when nobody can wish for anything any more.
pub fn start(remote: Remote, wishes: Receiver<Wish>, tell: impl Fn(News) + Send + 'static) {
    let courier = Courier {
        remote,
        tell: Box::new(tell),
        can_make_folders: false,
        jobs: Vec::new(),
        folders: Vec::new(),
        keys: 0,
        numbers: 0,
    };
    std::thread::spawn(move || courier.run(&wishes));
}

struct Courier {
    remote: Remote,
    tell: Box<dyn Fn(News) + Send>,
    can_make_folders: bool,
    /// In the order in which people asked. Of a folder, only those that are next.
    jobs: Vec<Job>,
    folders: Vec<Uploading>,
    keys: u64,
    numbers: u64,
}

struct Job {
    about: Transfer,
    /// Where it is on this computer, or will be.
    here: PathBuf,
    /// Where it is in the desktop, or the folder that it goes to.
    path: String,
    /// What to upload into it once the desktop has made it. None for a file.
    inside: Option<Vec<Item>>,
    /// On this connection. Without one it waits.
    going: Option<Going>,
    /// It was already on its way when a connection was lost.
    is_again: bool,
    told: Instant,
}

/// A folder on its way to the desktop. The window only hears of the whole, so everything in it is
/// a job with the same key.
struct Uploading {
    about: Transfer,
    /// What isn't a job yet, and which folder in the desktop it goes to.
    waiting: Vec<(String, Item)>,
    count: usize,
    /// Without the files that are on their way.
    bytes: u64,
    /// How many didn't get there, and what happened to the first.
    lost: usize,
    problem: String,
    /// The folder in the desktop that it is in, once it is there.
    place: Option<String>,
    told: Instant,
    /// Whoever reads what is in it stops without this.
    _wanted: Arc<()>,
}

struct Going {
    number: u64,
    pace: Pace,
    file: Option<File>,
    read: u64,
    unfinished: Option<Unfinished>,
}

/// Whether a file is still on its way.
type Outcome = Result<Option<State>, String>;

impl Courier {
    fn run(mut self, wishes: &Receiver<Wish>) {
        while let Ok(wish) = wishes.recv() {
            match wish {
                Wish::Upload {
                    files,
                    folder,
                    back,
                } => {
                    for file in files {
                        self.add_upload(file, &folder, &back);
                    }
                }
                Wish::Read { key, what } => self.has_read(key, what),
                Wish::Download { path, size, to } => {
                    self.add(false, false, size, to, path);
                }
                Wish::Stop(key) => {
                    let is_it = |job: &mut Job| job.about.key == key;
                    let stopped: Vec<Job> = self.jobs.extract_if(.., is_it).collect();
                    for going in stopped.into_iter().filter_map(|job| job.going) {
                        self.ask(FilesWanted::Stop(going.number));
                    }
                    self.folders.retain(|folder| folder.about.key != key);
                }
                Wish::Connected => {
                    for job in &mut self.jobs {
                        job.is_again |= job.going.take().is_some();
                        job.about.bytes = 0;
                    }
                }
                Wish::Heard(message) => {
                    if let Ok(Some(ToClient::Files(told))) = message.to_client() {
                        self.hear(told);
                    }
                }
            }
            self.begin();
        }
    }

    fn ask(&self, what: FilesWanted) {
        self.remote.send(ToServer::Files(what));
    }

    fn add_upload(&mut self, file: PathBuf, folder: &str, back: &Sender<Wish>) {
        let Item { here, what } = Item::new(file);
        let to = folder.to_owned();
        let problem = match what {
            What::File(size) => return self.add(true, false, size, here, to),
            What::Folder(_) if self.can_make_folders => return self.add_folder(here, to, back),
            What::Folder(_) => TOO_OLD,
            What::LeftOut(reason) => reason,
        };
        let mut about = self.describe(&here, true, false, 0);
        about.state = State::Failed(problem.into());
        (self.tell)(News::Transfer(about));
    }

    fn add_folder(&mut self, here: PathBuf, to: String, back: &Sender<Wish>) {
        let about = self.describe(&here, true, false, 0);
        (self.tell)(News::Transfer(about.clone()));
        let wanted = Arc::new(());
        let (key, back, is_wanted) = (about.key, back.clone(), Arc::downgrade(&wanted));
        let folder = here.clone();
        std::thread::spawn(move || {
            let what = tree::read(&folder, &|| is_wanted.strong_count() > 0);
            // This only fails after the session has ended.
            let _ = back.send(Wish::Read { key, what });
        });
        let what = What::Folder(Vec::new());
        self.folders.push(Uploading {
            about,
            waiting: vec![(to, Item { here, what })],
            count: 0,
            bytes: 0,
            lost: 0,
            problem: String::new(),
            place: None,
            told: Instant::now(),
            _wanted: wanted,
        });
    }

    fn has_read(&mut self, key: u64, what: What) {
        // Someone may have stopped it.
        if let Some(folder) = find(&mut self.folders, key)
            && let Some((_, top)) = folder.waiting.first_mut()
        {
            if let What::Folder(items) = &what {
                (folder.count, folder.about.size) = tree::sum(items);
            }
            top.what = what;
            folder.about.state = State::Going;
            (self.tell)(News::Transfer(folder.about.clone()));
        }
    }

    fn add_print(&mut self, file: &FileInfo) {
        match place_for(&file.name) {
            Ok(here) => self.add(false, true, file.size, here, file.path.to_string()),
            Err(reason) => eprintln!("Can't keep what was printed: {reason}"),
        }
    }

    fn add(&mut self, is_upload: bool, is_print: bool, size: u64, here: PathBuf, path: String) {
        let about = self.describe(&here, is_upload, is_print, size);
        (self.tell)(News::Transfer(about.clone()));
        self.jobs.push(Job::new(about, here, path, None));
    }

    fn describe(&mut self, here: &Path, is_upload: bool, is_print: bool, size: u64) -> Transfer {
        self.keys += 1;
        Transfer {
            key: self.keys,
            name: here
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned(),
            is_upload,
            is_print,
            size,
            bytes: 0,
            state: State::Waiting,
        }
    }

    /// Makes the next part of a folder a job. Returns whether there was one.
    fn take_part(&mut self) -> bool {
        // Before that, nobody has read what is in it.
        let is_going = |folder: &&mut Uploading| folder.about.state == State::Going;
        let mut folders = self.folders.iter_mut().filter(is_going);
        let next = folders.find_map(|folder| Some((folder.about.key, folder.waiting.pop()?)));
        let Some((key, (path, Item { here, what }))) = next else {
            return false;
        };
        let (size, inside, problem) = match what {
            What::File(size) => (size, None, None),
            What::Folder(items) => (0, Some(items), None),
            What::LeftOut(reason) => (0, None, Some(reason)),
        };
        let about = Transfer {
            key,
            ..self.describe(&here, true, false, size)
        };
        self.jobs.push(Job::new(about, here, path, inside));
        if let Some(reason) = problem {
            self.finish(self.jobs.len() - 1, State::Failed(reason.into()));
        }
        true
    }

    fn begin(&mut self) {
        loop {
            let going = self.jobs.iter().filter(|job| job.going.is_some()).count();
            if going >= AT_ONCE {
                return;
            }
            let Some(place) = self.jobs.iter().position(|job| job.going.is_none()) else {
                if self.take_part() {
                    continue;
                }
                return;
            };
            self.numbers += 1;
            let number = self.numbers;
            let job = &mut self.jobs[place];
            let is_file = job.about.is_upload && job.inside.is_none();
            let file = is_file.then(|| File::open(&job.here)).transpose();
            let Ok(file) = file else {
                self.finish(place, State::Failed(UNREADABLE.into()));
                continue;
            };
            let mut folder = find(&mut self.folders, job.about.key);
            // It may have changed while it waited.
            if let Some(about) = file.as_ref().and_then(|file| file.metadata().ok()) {
                let had = std::mem::replace(&mut job.about.size, about.len());
                if let Some(folder) = &mut folder {
                    folder.about.size = folder.about.size + about.len() - had;
                }
            }
            job.going = Some(Going {
                number,
                pace: Pace::default(),
                file,
                read: 0,
                unfinished: None,
            });
            job.about.state = State::Going;
            if folder.is_none() {
                (self.tell)(News::Transfer(job.about.clone()));
            }
            let file = FileInfo {
                number,
                path: job.path.clone().into(),
                name: job.about.name.clone().into(),
                size: job.about.size,
                is_again: job.is_again,
            };
            let wanted = if job.inside.is_some() {
                FilesWanted::MakeFolder(file)
            } else if job.about.is_upload {
                FilesWanted::Send(file)
            } else if job.about.is_print {
                FilesWanted::GetPrinted(file)
            } else {
                FilesWanted::Get(file)
            };
            self.ask(wanted);
            self.go_on(number, |job, remote| job.push(remote));
        }
    }

    fn hear(&mut self, told: FilesTold) {
        match told {
            FilesTold::MayUse(may) => {
                self.can_make_folders = may.make_folders;
                (self.tell)(News::MayUse(may));
            }
            FilesTold::Printed(file) => self.add_print(&file),
            FilesTold::Folder(folder) => (self.tell)(News::Folder(folder.into_owned())),
            FilesTold::Opened(file) => self.go_on(file.number, |job, _| job.open(&file)),
            FilesTold::Part(part) => self.go_on(part.number, |job, remote| job.keep(part, remote)),
            FilesTold::Received(progress) => self.go_on(progress.number, |job, remote| {
                job.about.bytes = progress.bytes;
                if let Some(going) = &mut job.going {
                    going.pace.arrived(progress.bytes, Instant::now());
                }
                job.push(remote)
            }),
            FilesTold::Done(file) => self.go_on(file.number, |job, _| {
                job.about.name = file.name.into_owned();
                job.about.bytes = job.about.size;
                Ok(Some(State::Done(file.path.into_owned())))
            }),
            FilesTold::Stopped { number, reason } => {
                self.go_on(number, |_, _| Ok(Some(State::Failed(reason.to_owned()))));
            }
        }
    }

    /// Does this with the file that has this number, and tells the window about it.
    fn go_on(&mut self, number: u64, what: impl FnOnce(&mut Job, &Remote) -> Outcome) {
        let is_it = |job: &Job| (job.going.as_ref()).is_some_and(|going| going.number == number);
        let Some(place) = self.jobs.iter().position(is_it) else {
            return;
        };
        let job = &mut self.jobs[place];
        match what(job, &self.remote) {
            Ok(None) => {
                let key = job.about.key;
                if find(&mut self.folders, key).is_some() {
                    self.tell_of_folder(key);
                } else if job.told.elapsed() > NEWS {
                    job.told = Instant::now();
                    (self.tell)(News::Transfer(job.about.clone()));
                }
            }
            Ok(Some(state)) => self.finish(place, state),
            Err(reason) => {
                self.ask(FilesWanted::Stop(number));
                self.finish(place, State::Failed(reason));
            }
        }
    }

    fn finish(&mut self, place: usize, state: State) {
        let job = self.jobs.remove(place);
        if find(&mut self.folders, job.about.key).is_some() {
            return self.finish_part(job, state);
        }
        let Job {
            mut about, here, ..
        } = job;
        if about.is_print && matches!(state, State::Done(_)) {
            (self.tell)(News::Printed(here));
        }
        about.state = state;
        (self.tell)(News::Transfer(about));
    }

    fn finish_part(&mut self, job: Job, state: State) {
        let Some(folder) = find(&mut self.folders, job.about.key) else {
            return;
        };
        let name = job.about.name;
        match (state, job.inside) {
            (State::Done(_), None) => folder.bytes += job.about.size,
            (State::Done(place), Some(items)) => {
                let path = format!("{}/{name}", place.trim_end_matches('/'));
                let items = items.into_iter().map(|item| (path.clone(), item));
                folder.waiting.extend(items);
                if folder.place.is_none() {
                    // The one that someone has chosen.
                    folder.place = Some(place);
                    folder.about.name = name;
                }
            }
            (State::Failed(reason), inside) => {
                if folder.lost == 0 {
                    folder.problem = if folder.place.is_some() {
                        format!("{name}: {reason}")
                    } else {
                        reason
                    };
                }
                let inside = inside.unwrap_or_default();
                folder.lost += 1 + tree::sum(&inside).0;
            }
            (State::Waiting | State::Going, _) => {}
        }
        let key = job.about.key;
        let is_whole = folder.waiting.is_empty();
        if is_whole && !self.jobs.iter().any(|job| job.about.key == key) {
            self.end_folder(key);
        } else {
            self.tell_of_folder(key);
        }
    }

    fn end_folder(&mut self, key: u64) {
        let is_it = |folder: &Uploading| folder.about.key == key;
        let Some(place) = self.folders.iter().position(is_it) else {
            return;
        };
        let folder = self.folders.remove(place);
        let mut about = folder.about;
        about.state = match folder.place {
            None => State::Failed(folder.problem),
            Some(place) if folder.lost == 0 => State::Done(place),
            Some(_) => State::Failed(format!(
                "{} of {} items couldn't be uploaded. {}",
                folder.lost, folder.count, folder.problem
            )),
        };
        (self.tell)(News::Transfer(about));
    }

    fn tell_of_folder(&mut self, key: u64) {
        if let Some(folder) = find(&mut self.folders, key)
            && folder.told.elapsed() > NEWS
        {
            folder.told = Instant::now();
            let jobs = self.jobs.iter().filter(|job| job.about.key == key);
            let going: u64 = jobs.map(|job| job.about.bytes).sum();
            folder.about.bytes = folder.bytes + going;
            (self.tell)(News::Transfer(folder.about.clone()));
        }
    }
}

const TOO_OLD: &str = "Folders can only be uploaded after this virtual desktop is restarted";

fn find(folders: &mut [Uploading], key: u64) -> Option<&mut Uploading> {
    folders.iter_mut().find(|folder| folder.about.key == key)
}

impl Job {
    fn new(about: Transfer, here: PathBuf, path: String, inside: Option<Vec<Item>>) -> Self {
        Self {
            about,
            here,
            path,
            inside,
            going: None,
            is_again: false,
            told: Instant::now(),
        }
    }

    /// Sends as much of it as may go now.
    fn push(&mut self, remote: &Remote) -> Outcome {
        let Some(going) = &mut self.going else {
            return Ok(None);
        };
        let Some(file) = &mut going.file else {
            return Ok(None);
        };
        let mut part = vec![0; PART];
        while going.read < self.about.size && going.pace.has_room() {
            let most = (self.about.size - going.read).min(PART as u64) as usize;
            let count = file.read(&mut part[..most]).unwrap_or(0);
            if count == 0 {
                return Err(UNREADABLE.into());
            }
            going.read += count as u64;
            going.pace.sent(count, Instant::now());
            remote.send(ToServer::Files(FilesWanted::Part(FilePart {
                number: going.number,
                data: &part[..count],
            })));
        }
        Ok(None)
    }

    fn open(&mut self, file: &FileInfo) -> Outcome {
        self.about.size = file.size;
        let folder = self.here.parent().unwrap_or(Path::new("."));
        let problem = |reason| format!("Can't write to {}: {reason}", folder.display());
        let hidden = format!(".fae-{}-{}.part", std::process::id(), file.number);
        let unfinished = Unfinished::new(folder, &hidden).map_err(problem)?;
        if let Some(going) = &mut self.going {
            going.unfinished = Some(unfinished);
        }
        self.end()
    }

    fn keep(&mut self, part: FilePart, remote: &Remote) -> Outcome {
        let unfinished = self.going.as_mut().and_then(|job| job.unfinished.as_mut());
        let unfinished = unfinished.ok_or("The desktop sent something unexpected")?;
        let problem = |reason| format!("Can't save this file: {reason}");
        unfinished.file.write_all(part.data).map_err(problem)?;
        self.about.bytes += part.data.len() as u64;
        remote.send(ToServer::Files(FilesWanted::Received(FileProgress {
            number: part.number,
            bytes: self.about.bytes,
        })));
        self.end()
    }

    /// Gives it its name if it is whole.
    fn end(&mut self) -> Outcome {
        if self.about.bytes < self.about.size {
            return Ok(None);
        }
        let unfinished = self.going.as_mut().and_then(|job| job.unfinished.take());
        let unfinished = unfinished.ok_or("This file didn't arrive")?;
        let folder = unfinished.folder.to_string_lossy().into_owned();
        let name = self.here.file_name().unwrap_or_default();
        let problem = |reason| format!("Can't save this file: {reason}");
        unfinished.replace(name).map_err(problem)?;
        Ok(Some(State::Done(folder)))
    }
}

/// Where to keep something that was printed. Only this person can open the folder.
fn place_for(name: &str) -> std::io::Result<PathBuf> {
    let since = SystemTime::now().duration_since(UNIX_EPOCH);
    let folder = format!("fae-print-{}", since.unwrap_or_default().as_nanos());
    let folder = std::env::temp_dir().join(folder);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut fs::DirBuilder::new(), 0o700).create(&folder)?;
    // The temporary folder is the person's own there.
    #[cfg(not(unix))]
    fs::create_dir(&folder)?;
    Ok(folder.join(safe_name(name, cfg!(windows))))
}

/// The desktop suggests the name, but not where the file goes.
pub fn safe_name(name: &str, is_windows: bool) -> String {
    let is_bad = |letter: char| {
        letter.is_control() || letter == '/' || is_windows && r#"\:*?"<>|"#.contains(letter)
    };
    let name = name.replace(is_bad, "_");
    let name = if is_windows {
        name.trim_end_matches(['.', ' '])
    } else {
        &name
    };
    match name {
        "" | "." | ".." => "Download".into(),
        name => name.into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::{HashMap, HashSet};
    use tokio::sync::mpsc::UnboundedReceiver;

    #[test]
    fn the_desktop_doesnt_choose_where_files_go() {
        assert_eq!(safe_name("../../.bashrc", false), ".._.._.bashrc");
        assert_eq!(safe_name("..", false), "Download");
        assert_eq!(safe_name("a:b\\c. ", false), "a:b\\c. ");
        assert_eq!(safe_name("a:b\\c. ", true), "a_b_c");
    }

    /// A desktop that remembers what it is asked, and a window.
    struct Test {
        here: PathBuf,
        sent: UnboundedReceiver<Vec<u8>>,
        wish: Sender<Wish>,
        news: Receiver<News>,
        /// Files on their way, by number.
        going: HashMap<u64, FileInfo<'static>>,
        /// Paths of what has arrived. Folders end with a slash.
        there: Vec<String>,
    }

    impl Test {
        fn new(name: &str, make_folders: bool) -> Self {
            let here = format!("fae-courier-{name}-{}", std::process::id());
            let here = std::env::temp_dir().join(here);
            fs::create_dir_all(&here).unwrap();
            let (remote, sent) = Remote::new();
            let (wish, wishes) = std::sync::mpsc::channel();
            let (tell, news) = std::sync::mpsc::channel();
            start(remote, wishes, move |news| drop(tell.send(news)));
            let test = Self {
                here,
                sent,
                wish,
                news,
                going: HashMap::new(),
                there: Vec::new(),
            };
            test.say(FilesTold::MayUse(MayUseFiles {
                send: true,
                get: true,
                make_folders,
            }));
            test
        }

        /// The path of a file or, with a slash at the end, of a folder that is there now.
        fn make(&self, path: &str) -> PathBuf {
            let place = self.here.join(path);
            if path.ends_with('/') {
                fs::create_dir_all(&place).unwrap();
            } else {
                fs::create_dir_all(place.parent().unwrap()).unwrap();
                fs::write(&place, path).unwrap();
            }
            place
        }

        fn upload(&self, files: Vec<PathBuf>) {
            let (folder, back) = ("/home/ann".to_owned(), self.wish.clone());
            let wish = Wish::Upload {
                files,
                folder,
                back,
            };
            self.wish.send(wish).unwrap();
        }

        fn say(&self, told: FilesTold) {
            let message = ToClient::Files(told).to_bytes();
            let message = pollster::block_on(fae_protocol::receive(&mut &message[..]));
            let message = message.unwrap().unwrap();
            self.wish.send(Wish::Heard(message)).unwrap();
        }

        fn next(&mut self) -> Received {
            let message = self.sent.blocking_recv().unwrap();
            let message = pollster::block_on(fae_protocol::receive(&mut &message[..]));
            message.unwrap().unwrap()
        }

        /// Hears one thing and answers it, as a desktop does that refuses what is called "bad".
        fn answer(&mut self) {
            let message = self.next();
            let ToServer::Files(wanted) = message.to_server().unwrap().unwrap() else {
                panic!("This isn't about files");
            };
            match wanted {
                FilesWanted::MakeFolder(folder) => self.end(&folder, "/"),
                FilesWanted::Send(file) if file.size == 0 => self.end(&file, ""),
                FilesWanted::Send(file) => {
                    self.going.insert(file.number, file.into_owned());
                }
                FilesWanted::Part(part) => {
                    let file = self.going.remove(&part.number).unwrap();
                    assert_eq!(part.data.len() as u64, file.size);
                    self.end(&file, "");
                }
                other => panic!("{other:?}"),
            }
        }

        fn end(&mut self, file: &FileInfo, slash: &str) {
            let number = file.number;
            if file.name == "bad" {
                let reason = "No";
                return self.say(FilesTold::Stopped { number, reason });
            }
            self.there
                .push(format!("{}/{}{slash}", file.path, file.name));
            self.say(FilesTold::Done(file.clone()));
        }

        /// The last word about something.
        fn end_of(&self, name: &str) -> State {
            let news = std::iter::from_fn(|| self.news.recv_timeout(NEWS * 50).ok());
            let mut news = news.filter_map(|news| match news {
                News::Transfer(transfer) if transfer.name == name => Some(transfer),
                News::Transfer(transfer) => panic!("{transfer:?}"),
                _ => None,
            });
            let last = news.find(|one| !matches!(one.state, State::Waiting | State::Going));
            last.unwrap().state
        }

        fn there(mut self) -> Vec<String> {
            self.there.sort();
            std::mem::take(&mut self.there)
        }
    }

    impl Drop for Test {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.here);
        }
    }

    #[test]
    fn a_folder_goes_with_everything_in_it() {
        let mut test = Test::new("whole", true);
        for path in ["data/a", "data/.b", "data/in/c", "data/in/deep/d"] {
            test.make(path);
        }
        test.make("data/empty/");
        fs::write(test.here.join("data/nothing"), "").unwrap();
        test.upload(vec![test.here.join("data")]);
        while test.there.len() < 9 {
            test.answer();
        }
        assert_eq!(test.end_of("data"), State::Done("/home/ann".into()));
        let expected = [
            "/",
            "/.b",
            "/a",
            "/empty/",
            "/in/",
            "/in/c",
            "/in/deep/",
            "/in/deep/d",
            "/nothing",
        ];
        let expected = expected.map(|path| format!("/home/ann/data{path}"));
        assert_eq!(test.there(), expected);
    }

    #[test]
    fn the_rest_of_a_folder_goes_if_something_in_it_cant() {
        let mut test = Test::new("rest", true);
        for path in ["data/a", "data/in/bad", "data/in/c"] {
            test.make(path);
        }
        test.upload(vec![test.here.join("data")]);
        // Folders take one answer, and files two.
        for _ in 0..8 {
            test.answer();
        }
        assert_eq!(test.there.len(), 4);
        let failed = "1 of 4 items couldn't be uploaded. bad: No";
        assert_eq!(test.end_of("data"), State::Failed(failed.into()));

        // What is in a folder that can't be made counts too.
        test.make("more/bad/b");
        test.upload(vec![test.here.join("more")]);
        test.answer();
        test.answer();
        let failed = "2 of 2 items couldn't be uploaded. bad: No";
        assert_eq!(test.end_of("more"), State::Failed(failed.into()));
        test.make("bad/b");
        test.upload(vec![test.here.join("bad")]);
        test.answer();
        assert_eq!(test.end_of("bad"), State::Failed("No".into()));
    }

    #[cfg(unix)]
    #[test]
    fn pipes_are_never_opened_and_links_never_go_in_circles() {
        use std::os::unix::fs::symlink;
        let mut test = Test::new("odd", true);
        test.make("data/a");
        let data = test.here.join("data");
        symlink(data.join("a"), data.join("link")).unwrap();
        symlink(&data, data.join("circle")).unwrap();
        symlink("/nowhere", data.join("lost")).unwrap();
        let pipe = data.join("pipe");
        let made = std::process::Command::new("mkfifo").arg(&pipe).status();
        assert!(made.unwrap().success());
        test.upload(vec![data]);
        while test.there.len() < 3 {
            test.answer();
        }
        let State::Failed(reason) = test.end_of("data") else {
            panic!("It got there");
        };
        assert!(reason.starts_with("3 of 5 items"), "{reason}");
        test.upload(vec![pipe]);
        assert_eq!(test.end_of("pipe"), State::Failed(tree::SPECIAL.into()));
    }

    #[test]
    fn a_folder_goes_on_after_a_new_connection() {
        let mut test = Test::new("again", true);
        for number in 0..20 {
            test.make(&format!("data/{number}"));
        }
        test.upload(vec![test.here.join("data")]);
        while test.there.len() < 8 {
            test.answer();
        }
        test.wish.send(Wish::Connected).unwrap();
        // Until something starts over, what comes was for the old connection.
        test.going.clear();
        let old = 8 + AT_ONCE as u64;
        while test.there.len() < 21 {
            let message = test.next();
            match message.to_server().unwrap().unwrap() {
                ToServer::Files(FilesWanted::Send(file)) if file.number > old => {
                    test.end(&file, "");
                }
                ToServer::Files(FilesWanted::Send(_) | FilesWanted::Part(_)) => {}
                other => panic!("{other:?}"),
            }
        }
        assert_eq!(test.end_of("data"), State::Done("/home/ann".into()));
        let mut there = test.there();
        there.dedup();
        assert_eq!(there.len(), 21);
    }

    #[test]
    fn cancel_stops_all_of_a_folder() {
        let mut test = Test::new("cancel", true);
        for number in 0..20 {
            test.make(&format!("data/{number}"));
        }
        test.upload(vec![test.here.join("data")]);
        test.answer();
        let mut going = HashSet::new();
        while going.len() < AT_ONCE {
            let message = test.next();
            if let ToServer::Files(FilesWanted::Send(file)) = message.to_server().unwrap().unwrap()
            {
                going.insert(file.number);
            }
        }
        let key = test.news.iter().find_map(|news| match news {
            News::Transfer(transfer) => Some(transfer.key),
            _ => None,
        });
        test.wish.send(Wish::Stop(key.unwrap())).unwrap();
        // This one shows that nothing else came before it.
        test.upload(vec![test.make("other")]);
        loop {
            let message = test.next();
            match message.to_server().unwrap().unwrap() {
                ToServer::Files(FilesWanted::Stop(number)) => assert!(going.remove(&number)),
                ToServer::Files(FilesWanted::Send(file)) => {
                    assert_eq!(file.name, "other");
                    break;
                }
                ToServer::Files(FilesWanted::Part(_)) => {}
                other => panic!("{other:?}"),
            }
        }
        assert!(going.is_empty());
    }

    #[test]
    fn older_desktops_only_take_files() {
        let mut test = Test::new("old", false);
        test.upload(vec![test.make("data/")]);
        assert_eq!(test.end_of("data"), State::Failed(TOO_OLD.into()));
        test.upload(vec![test.make("a")]);
        test.answer();
        test.answer();
        assert_eq!(test.there(), ["/home/ann/a"]);
    }

    #[test]
    fn a_file_starts_over_on_a_new_connection() {
        let mut test = Test::new("over", true);
        let file = test.here.join("a");
        fs::write(&file, vec![7; PART + 1]).unwrap();
        test.upload(vec![file]);
        let mut numbers = Vec::new();
        for _ in 0..2 {
            let mut bytes = 0;
            while bytes < PART + 1 {
                let message = test.next();
                match message.to_server().unwrap().unwrap() {
                    ToServer::Files(FilesWanted::Send(file)) => {
                        assert_eq!((&*file.path, file.size), ("/home/ann", PART as u64 + 1));
                        assert_eq!(file.is_again, !numbers.is_empty());
                        numbers.push(file.number);
                    }
                    ToServer::Files(FilesWanted::Part(part)) => bytes += part.data.len(),
                    other => panic!("{other:?}"),
                }
            }
            test.wish.send(Wish::Connected).unwrap();
        }
        assert_eq!(numbers, [1, 2]);
    }
}
