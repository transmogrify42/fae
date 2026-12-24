//! Brings files to the desktop and back, a few at once, without filling the connection. It has
//! its own thread, so that a slow disk holds up nothing else.

use crate::session::Remote;
use fae_protocol::saving::{self, Unfinished};
use fae_protocol::{
    FileInfo, FilePart, FileProgress, FilesTold, FilesWanted, Folder, MayUseFiles, PART, Pace,
    Received, ToClient, ToServer,
};
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::PathBuf;
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

/// How many files are on their way at once. The others wait.
const AT_ONCE: usize = 4;

/// How often the window hears how far a file is.
const NEWS: Duration = Duration::from_millis(100);

/// What the window asks for, and what happens on the connection.
pub enum Wish {
    /// To this folder in the desktop, or to the one for downloads if that is empty.
    Upload {
        files: Vec<PathBuf>,
        folder: String,
    },
    /// From there to this person's own downloads.
    Download {
        path: String,
        size: u64,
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
}

/// A file on its way.
#[derive(Debug, Clone)]
pub struct Transfer {
    pub key: u64,
    pub name: String,
    pub is_upload: bool,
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
        jobs: Vec::new(),
        keys: 0,
        numbers: 0,
    };
    std::thread::spawn(move || courier.run(&wishes));
}

struct Courier {
    remote: Remote,
    tell: Box<dyn Fn(News) + Send>,
    /// In the order in which people asked.
    jobs: Vec<Job>,
    keys: u64,
    numbers: u64,
}

struct Job {
    about: Transfer,
    /// Where it is on this computer. None for a download.
    source: Option<PathBuf>,
    /// Where it is in the desktop, or the folder that it goes to.
    path: String,
    /// On this connection. Without one it waits.
    going: Option<Going>,
    told: Instant,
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
                Wish::Upload { files, folder } => {
                    for file in files {
                        self.add_upload(file, &folder);
                    }
                }
                Wish::Download { path, size } => {
                    let name = path.rsplit('/').next().unwrap_or_default().to_owned();
                    self.add(name, size, None, path);
                }
                Wish::Stop(key) => {
                    let place = self.jobs.iter().position(|job| job.about.key == key);
                    if let Some(place) = place
                        && let Some(going) = self.jobs.remove(place).going
                    {
                        self.ask(FilesWanted::Stop(going.number));
                    }
                }
                Wish::Connected => {
                    for job in &mut self.jobs {
                        job.going = None;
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

    fn add_upload(&mut self, file: PathBuf, folder: &str) {
        let name = file.file_name().unwrap_or_default();
        let name = name.to_string_lossy().into_owned();
        let about = fs::metadata(&file);
        let problem = match &about {
            Ok(about) if about.is_dir() => {
                Some("Folders can't be uploaded. Compress the folder, then upload that file")
            }
            Ok(_) => None,
            Err(_) => Some(UNREADABLE),
        };
        let size = about.map_or(0, |about| about.len());
        self.add(name, size, Some(file), folder.to_owned());
        if let Some(problem) = problem {
            let place = self.jobs.len() - 1;
            self.finish(place, State::Failed(problem.into()));
        }
    }

    fn add(&mut self, name: String, size: u64, source: Option<PathBuf>, path: String) {
        self.keys += 1;
        let about = Transfer {
            key: self.keys,
            name,
            is_upload: source.is_some(),
            size,
            bytes: 0,
            state: State::Waiting,
        };
        (self.tell)(News::Transfer(about.clone()));
        self.jobs.push(Job {
            about,
            source,
            path,
            going: None,
            told: Instant::now(),
        });
    }

    fn begin(&mut self) {
        loop {
            let going = self.jobs.iter().filter(|job| job.going.is_some()).count();
            let waiting = self.jobs.iter().position(|job| job.going.is_none());
            let Some(place) = waiting.filter(|_| going < AT_ONCE) else {
                return;
            };
            self.numbers += 1;
            let number = self.numbers;
            let job = &mut self.jobs[place];
            let file = job.source.as_ref().map(File::open).transpose();
            let Ok(file) = file else {
                self.finish(place, State::Failed(UNREADABLE.into()));
                continue;
            };
            job.going = Some(Going {
                number,
                pace: Pace::default(),
                file,
                read: 0,
                unfinished: None,
            });
            job.about.state = State::Going;
            (self.tell)(News::Transfer(job.about.clone()));
            let file = FileInfo {
                number,
                path: job.path.clone().into(),
                name: job.about.name.clone().into(),
                size: job.about.size,
            };
            let is_upload = job.about.is_upload;
            self.ask(if is_upload {
                FilesWanted::Send(file)
            } else {
                FilesWanted::Get(file)
            });
            self.go_on(number, |job, remote| job.push(remote));
        }
    }

    fn hear(&mut self, told: FilesTold) {
        match told {
            FilesTold::MayUse(may) => (self.tell)(News::MayUse(may)),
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
                if job.told.elapsed() > NEWS {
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
        let mut about = self.jobs.remove(place).about;
        about.state = state;
        (self.tell)(News::Transfer(about));
    }
}

const UNREADABLE: &str = "This file can't be read. It may have been moved or changed";

impl Job {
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
        self.about.name = safe_name(&file.name, cfg!(windows));
        let folder = saving::downloads().ok_or("You have no folder for downloads")?;
        let problem = |reason| format!("Can't write to {}: {reason}", folder.display());
        fs::create_dir_all(&folder).map_err(problem)?;
        let hidden = format!(".fae-{}-{}.part", std::process::id(), file.number);
        let unfinished = Unfinished::new(&folder, &hidden).map_err(problem)?;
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
        let name = unfinished.keep(&self.about.name);
        self.about.name = name.map_err(|reason| format!("Can't save this file: {reason}"))?;
        Ok(Some(State::Done(folder)))
    }
}

/// The desktop chooses the name, but not where the file goes.
fn safe_name(name: &str, is_windows: bool) -> String {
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

    #[test]
    fn the_desktop_doesnt_choose_where_files_go() {
        assert_eq!(safe_name("../../.bashrc", false), ".._.._.bashrc");
        assert_eq!(safe_name("..", false), "Download");
        assert_eq!(safe_name("a:b\\c. ", false), "a:b\\c. ");
        assert_eq!(safe_name("a:b\\c. ", true), "a_b_c");
    }
    #[test]
    fn a_file_starts_over_on_a_new_connection() {
        let file = std::env::temp_dir().join(format!("fae-courier-{}", std::process::id()));
        fs::write(&file, vec![7; PART + 1]).unwrap();
        let (remote, mut sent) = Remote::for_tests();
        let (wish, wishes) = std::sync::mpsc::channel();
        let (tell, told) = std::sync::mpsc::channel();
        start(remote, wishes, move |news| drop(tell.send(news)));
        let files = vec![file.clone(), std::env::temp_dir()];
        let folder = "/home/ann".to_owned();
        wish.send(Wish::Upload { files, folder }).unwrap();
        let mut numbers = Vec::new();
        for _ in 0..2 {
            let mut bytes = 0;
            while bytes < PART + 1 {
                let message = sent.blocking_recv().unwrap();
                let message = pollster::block_on(fae_protocol::receive(&mut &message[..]));
                match message.unwrap().unwrap().to_server().unwrap().unwrap() {
                    ToServer::Files(FilesWanted::Send(file)) => {
                        assert_eq!((&*file.path, file.size), ("/home/ann", PART as u64 + 1));
                        numbers.push(file.number);
                    }
                    ToServer::Files(FilesWanted::Part(part)) => bytes += part.data.len(),
                    other => panic!("{other:?}"),
                }
            }
            wish.send(Wish::Connected).unwrap();
        }
        assert_eq!(numbers, [1, 2]);
        let failed = told.iter().find_map(|news| match news {
            News::Transfer(transfer) => match transfer.state {
                State::Failed(reason) => Some(reason),
                _ => None,
            },
            _ => None,
        });
        assert!(failed.unwrap().starts_with("Folders"));
        fs::remove_file(file).unwrap();
    }
}
