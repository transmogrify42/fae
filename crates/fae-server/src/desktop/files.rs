//! Copies files between the desktop's computer and the person who is connected. Each one has its
//! own thread, so that a slow disk holds up nothing else.

use super::policies::Action;
use super::viewers::Viewers;
use fae_protocol::{
    Entry, FileInfo, FilePart, FileProgress, FilesTold, FilesWanted, Folder, PART, Pace, ToClient,
};
use std::collections::HashMap;
use std::ffi::OsStr;
use std::fs::{self, File, Metadata, OpenOptions};
use std::io::{self, ErrorKind, Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant, UNIX_EPOCH};
use tokio::sync::{Semaphore, mpsc};
use tokio::task::spawn_blocking;

/// How many files one connection can copy at once.
const MOST: usize = 16;

/// How many parts may wait for the disk. Clients that keep to the pace never have that many.
const WAITING: usize = 1024;

/// How many entries of a folder someone sees.
const MOST_ENTRIES: usize = 10_000;

/// How often to ask the policies again while a file is on its way.
const LOOK: Duration = Duration::from_secs(1);

const TOO_MANY: &str = "Too many files at once";
const NOT_TO: &str = "You don't have permission to copy this file to the desktop";
const NOT_FROM: &str = "You don't have permission to copy this from the desktop";

/// The files of one connection.
pub struct Files {
    person: Person,
    room: Arc<Semaphore>,
    /// Those on their way, by number.
    going: HashMap<u64, mpsc::Sender<Arrived>>,
}

/// Whoever is connected, and the way to them.
#[derive(Clone)]
struct Person {
    id: u64,
    viewers: Viewers,
    to: mpsc::Sender<Vec<u8>>,
}

enum Arrived {
    Part(Vec<u8>),
    /// This much of the file has got there.
    Progress(u64),
}

impl Files {
    /// Answers go to `to`.
    pub fn new(id: u64, viewers: Viewers, to: mpsc::Sender<Vec<u8>>) -> Self {
        Self {
            person: Person { id, viewers, to },
            room: Arc::new(Semaphore::new(MOST)),
            going: HashMap::new(),
        }
    }

    pub fn wanted(&mut self, what: FilesWanted) {
        match what {
            FilesWanted::List(folder) => {
                let person = self.person.clone();
                let folder = folder.to_owned();
                self.start(move || {
                    let listed = list(&person, &folder).unwrap_or_else(|reason| Folder {
                        path: folder.into(),
                        problem: reason.into(),
                        entries: Vec::new(),
                    });
                    person.tell(FilesTold::Folder(listed));
                });
            }
            FilesWanted::Send(file) => self.copy(file, to_desktop),
            FilesWanted::Get(file) => self.copy(file, from_desktop),
            FilesWanted::Part(FilePart { number, data }) => {
                self.pass_on(number, Arrived::Part(data.to_owned()));
            }
            FilesWanted::Received(FileProgress { number, bytes }) => {
                self.pass_on(number, Arrived::Progress(bytes));
            }
            FilesWanted::Stop(number) => drop(self.going.remove(&number)),
        }
    }

    fn copy(&mut self, file: FileInfo, how: How) {
        let number = file.number;
        let (person, file) = (self.person.clone(), file.into_owned());
        let (sender, arriving) = mpsc::channel(WAITING);
        self.going.retain(|_, going| !going.is_closed());
        let has_started = self.start(move || {
            if let Err(reason) = how(&person, &file, arriving) {
                person.tell(FilesTold::Stopped {
                    number,
                    reason: &reason,
                });
            }
        });
        if has_started {
            self.going.insert(number, sender);
        } else {
            let reason = TOO_MANY;
            let stopped = ToClient::Files(FilesTold::Stopped { number, reason });
            let _ = self.person.to.try_send(stopped.to_bytes());
        }
    }

    /// Returns whether there is room for it.
    fn start(&self, what: impl FnOnce() + Send + 'static) -> bool {
        let Ok(place) = Arc::clone(&self.room).try_acquire_owned() else {
            return false;
        };
        drop(spawn_blocking(move || {
            what();
            drop(place);
        }));
        true
    }

    /// Whoever sends more than there is room for doesn't keep to the pace, and has to start over.
    fn pass_on(&mut self, number: u64, what: Arrived) {
        let going = self.going.get(&number);
        if going.is_some_and(|going| going.try_send(what).is_err()) {
            self.going.remove(&number);
        }
    }
}

type How = fn(&Person, &FileInfo, mpsc::Receiver<Arrived>) -> Result<(), String>;

impl Person {
    /// Returns whether they are still there.
    fn tell(&self, what: FilesTold) -> bool {
        let message = ToClient::Files(what).to_bytes();
        self.to.blocking_send(message).is_ok()
    }

    fn may(&self, action: Action, path: &Path, bytes: u64) -> bool {
        let path = path.to_string_lossy();
        (self.viewers).may_copy_file(self.id, action, &path, bytes)
    }

    fn note(&self, action: Action, path: &Path, bytes: u64) {
        let path = path.to_string_lossy();
        self.viewers.note_file(self.id, action, &path, bytes);
    }
}

/// Asks the policies about one file, again and again.
struct Permission<'a> {
    person: &'a Person,
    action: Action,
    path: PathBuf,
    bytes: u64,
    asked: Instant,
}

impl<'a> Permission<'a> {
    fn ask(person: &'a Person, action: Action, path: PathBuf, bytes: u64) -> Result<Self, String> {
        let permission = Self {
            person,
            action,
            path,
            bytes,
            asked: Instant::now(),
        };
        permission.check()?;
        Ok(permission)
    }

    fn check(&self) -> Result<(), String> {
        if self.person.may(self.action, &self.path, self.bytes) {
            return Ok(());
        }
        let is_upload = self.action == Action::FileUpload;
        Err(if is_upload { NOT_TO } else { NOT_FROM }.into())
    }

    fn still(&mut self) -> Result<(), String> {
        if self.asked.elapsed() > LOOK {
            self.asked = Instant::now();
            self.check()?;
        }
        Ok(())
    }
}

fn explain(reason: io::Error) -> String {
    match reason.kind() {
        ErrorKind::NotFound => "This isn't there any more".into(),
        ErrorKind::PermissionDenied => "Your account can't open this".into(),
        ErrorKind::StorageFull | ErrorKind::QuotaExceeded => NO_ROOM.into(),
        _ => reason.to_string(),
    }
}

const NO_ROOM: &str = "There isn't enough room on the desktop's computer";

/// The home folder if `path` is empty.
fn find_folder(path: &str) -> Result<PathBuf, String> {
    let path = if path.is_empty() {
        std::env::home_dir().ok_or("You have no home folder")?
    } else {
        path.into()
    };
    if !path.is_absolute() {
        return Err("This isn't a whole path".into());
    }
    // Policies are about where something really is.
    path.canonicalize().map_err(explain)
}

fn list(person: &Person, folder: &str) -> Result<Folder<'static>, String> {
    let folder = find_folder(folder)?;
    // Policies tell a folder from a file by the slash at the end.
    if !person.may(Action::FileDownload, &folder.join(""), 0) {
        return Err("You don't have permission to see this folder".into());
    }
    let entry = |entry: io::Result<fs::DirEntry>| {
        let entry = entry.ok()?;
        // Nobody could ask for another one.
        let name = entry.file_name().into_string().ok()?;
        // Of what a link leads to. Links that lead nowhere are left out.
        let about = fs::metadata(entry.path()).ok()?;
        Some(Entry {
            name: name.into(),
            is_folder: about.is_dir(),
            size: about.len(),
            changed: seconds(&about),
        })
    };
    let entries = fs::read_dir(&folder).map_err(explain)?.filter_map(entry);
    Ok(Folder {
        entries: entries.take(MOST_ENTRIES).collect(),
        path: folder.to_string_lossy().into_owned().into(),
        problem: "".into(),
    })
}

fn seconds(about: &Metadata) -> u64 {
    let changed = about.modified().ok();
    let since = changed.and_then(|changed| changed.duration_since(UNIX_EPOCH).ok());
    since.map_or(0, |since| since.as_secs())
}

/// A file that isn't whole yet. It goes away unless it gets its name.
struct Unfinished {
    path: PathBuf,
    file: File,
}

impl Drop for Unfinished {
    fn drop(&mut self) {
        // It is gone if it got its name.
        let _ = fs::remove_file(&self.path);
    }
}

fn to_desktop(
    person: &Person,
    file: &FileInfo,
    mut arriving: mpsc::Receiver<Arrived>,
) -> Result<(), String> {
    let name = &*file.name;
    if name.contains(['/', '\0']) || matches!(name, "" | "." | "..") {
        return Err("This name can't be used on the desktop".into());
    }
    let folder = if file.path.is_empty() {
        let folder = downloads()?;
        fs::create_dir_all(&folder).map_err(explain)?;
        folder.canonicalize().map_err(explain)?
    } else {
        find_folder(&file.path)?
    };
    let action = Action::FileUpload;
    let mut permission = Permission::ask(person, action, folder.join(name), file.size)?;
    if rustix::fs::statvfs(&folder).is_ok_and(|disk| {
        // Some file systems don't say.
        disk.f_blocks > 0 && disk.f_bavail.saturating_mul(disk.f_frsize) < file.size
    }) {
        return Err(NO_ROOM.into());
    }
    let hidden = format!(
        ".fae-{}-{}-{}.part",
        std::process::id(),
        person.id,
        file.number
    );
    let path = folder.join(hidden);
    let mut new = OpenOptions::new();
    let mut unfinished = Unfinished {
        file: new
            .write(true)
            .create_new(true)
            .open(&path)
            .map_err(explain)?,
        path,
    };
    let mut bytes = 0;
    while bytes < file.size {
        let part = match arriving.blocking_recv() {
            Some(Arrived::Part(part)) => part,
            Some(Arrived::Progress(_)) => continue,
            None => return Err("This was stopped".into()),
        };
        permission.still()?;
        bytes += part.len() as u64;
        if bytes > file.size {
            return Err("This file was larger than it seemed".into());
        }
        unfinished.file.write_all(&part).map_err(explain)?;
        person.tell(FilesTold::Received(FileProgress {
            number: file.number,
            bytes,
        }));
    }
    permission.check()?;
    // Otherwise it could have its name but not its content if the computer loses power now.
    unfinished.file.sync_all().map_err(explain)?;
    let name = give_name(&unfinished.path, &folder, name).map_err(explain)?;
    person.note(action, &folder.join(&name), bytes);
    person.tell(FilesTold::Done(FileInfo {
        number: file.number,
        path: folder.to_string_lossy(),
        name: name.into(),
        size: bytes,
    }));
    Ok(())
}

/// Nothing that is there is ever replaced: a second one gets a number.
fn give_name(from: &Path, folder: &Path, name: &str) -> io::Result<String> {
    let whole = Path::new(name);
    let part = |part: Option<&OsStr>| part.and_then(OsStr::to_str).unwrap_or_default().to_owned();
    let (stem, extension) = (part(whole.file_stem()), part(whole.extension()));
    for number in 1.. {
        let name = match number {
            1 => name.to_owned(),
            _ if extension.is_empty() => format!("{stem} ({number})"),
            _ => format!("{stem} ({number}).{extension}"),
        };
        let path = folder.join(&name);
        // Whoever makes it has the name, also if someone else tries at the same moment.
        match File::create_new(&path) {
            Ok(_) => {
                return fs::rename(from, &path)
                    .map(|()| name)
                    .inspect_err(|_| drop(fs::remove_file(&path)));
            }
            Err(reason) if reason.kind() == ErrorKind::AlreadyExists => {}
            Err(reason) => return Err(reason),
        }
    }
    unreachable!("there are enough numbers")
}

/// Where this person's programs put downloads.
fn downloads() -> Result<PathBuf, String> {
    let home = std::env::home_dir().ok_or("You have no home folder")?;
    let settings = std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from);
    let settings = settings.filter(|folder| folder.is_absolute());
    let settings = settings.unwrap_or_else(|| home.join(".config"));
    let text = fs::read_to_string(settings.join("user-dirs.dirs")).unwrap_or_default();
    Ok(chosen_downloads(&text, &home).unwrap_or_else(|| home.join("Downloads")))
}

/// What `user-dirs.dirs` says, which looks like a shell script but always has one of two forms.
fn chosen_downloads(text: &str, home: &Path) -> Option<PathBuf> {
    let mut lines = text.lines().map(str::trim);
    let folder = lines.find_map(|line| line.strip_prefix("XDG_DOWNLOAD_DIR=\""))?;
    let folder = folder.strip_suffix('"')?;
    match folder.strip_prefix("$HOME/") {
        Some(inside) => Some(home.join(inside)),
        None => Some(PathBuf::from(folder)).filter(|folder| folder.is_absolute()),
    }
}

fn from_desktop(
    person: &Person,
    wanted: &FileInfo,
    mut arriving: mpsc::Receiver<Arrived>,
) -> Result<(), String> {
    if !wanted.path.starts_with('/') {
        return Err("This isn't a whole path".into());
    }
    let mut options = OpenOptions::new();
    // Opening a pipe would wait for someone at its other end.
    let flags = rustix::fs::OFlags::NONBLOCK.bits() as i32;
    let opened = options.read(true).custom_flags(flags).open(&*wanted.path);
    let mut file = opened.map_err(explain)?;
    let about = file.metadata().map_err(explain)?;
    if !about.is_file() {
        return Err("This isn't a file".into());
    }
    // Where it really is, so that a link can't get around the policies.
    let path = fs::read_link(format!("/proc/self/fd/{}", file.as_raw_fd())).map_err(explain)?;
    let (number, size) = (wanted.number, about.len());
    let action = Action::FileDownload;
    let mut permission = Permission::ask(person, action, path.clone(), size)?;
    let name = Path::new(&*wanted.path).file_name().unwrap_or_default();
    person.tell(FilesTold::Opened(FileInfo {
        number,
        path: path.to_string_lossy(),
        name: name.to_string_lossy(),
        size,
    }));
    let mut pace = Pace::default();
    let mut part = vec![0; PART];
    let mut sent = 0;
    while sent < size {
        while !pace.has_room() {
            match arriving.blocking_recv() {
                Some(Arrived::Progress(bytes)) => pace.arrived(bytes, Instant::now()),
                Some(Arrived::Part(_)) => {}
                None => return Err("This was stopped".into()),
            }
        }
        permission.still()?;
        let most = (size - sent).min(PART as u64) as usize;
        let count = file.read(&mut part[..most]).map_err(explain)?;
        if count == 0 {
            return Err(HAS_CHANGED.into());
        }
        sent += count as u64;
        // The last part makes it whole for the other side, so this has to come first.
        if sent == size {
            let now = file.metadata().map_err(explain)?;
            if now.len() != size || now.modified().ok() != about.modified().ok() {
                return Err(HAS_CHANGED.into());
            }
            person.note(action, &path, size);
        }
        pace.sent(count, Instant::now());
        let data = &part[..count];
        if !person.tell(FilesTold::Part(FilePart { number, data })) {
            return Ok(());
        }
    }
    Ok(())
}

const HAS_CHANGED: &str = "This file changed while it was copied. Try again";

#[cfg(test)]
mod tests {
    use super::*;
    use crate::desktop::client::Client;
    use crate::desktop::keys::Grant;
    use crate::desktop::viewers::tests::{nobody, nobody_with, policies};
    use fae_protocol::{Access, Received, receive};

    struct Test {
        folder: PathBuf,
        files: Files,
        told: mpsc::Receiver<Vec<u8>>,
    }

    impl Test {
        fn new(name: &str, viewers: &Viewers, who: Grant) -> Self {
            let folder = std::env::temp_dir().join(format!("fae-{name}-{}", std::process::id()));
            fs::create_dir_all(&folder).unwrap();
            let (joined, _) = viewers.join(who, Client::default(), None);
            let (to, told) = mpsc::channel(4);
            let files = Files::new(joined.id, viewers.clone(), to);
            // The viewer has to stay until the end.
            std::mem::forget(joined);
            Self {
                folder: folder.canonicalize().unwrap(),
                files,
                told,
            }
        }

        async fn next(&mut self) -> Received {
            let message = tokio::time::timeout(Duration::from_secs(5), self.told.recv());
            let message = message.await.unwrap().unwrap();
            receive(&mut &message[..]).await.unwrap().unwrap()
        }

        /// The last word about a file that goes to the desktop.
        async fn send(&mut self, number: u64, name: &str, size: u64, data: &[u8]) -> String {
            let path = self.folder.to_str().unwrap().to_owned();
            self.files.wanted(FilesWanted::Send(FileInfo {
                number,
                path: path.into(),
                name: name.into(),
                size,
            }));
            for data in data.chunks(PART) {
                self.files
                    .wanted(FilesWanted::Part(FilePart { number, data }));
            }
            loop {
                let message = self.next().await;
                match message.to_client().unwrap().unwrap() {
                    ToClient::Files(FilesTold::Received(_)) => {}
                    ToClient::Files(FilesTold::Done(file)) => return file.name.into_owned(),
                    ToClient::Files(FilesTold::Stopped { reason, .. }) => {
                        return format!("stopped: {reason}");
                    }
                    other => panic!("{other:?}"),
                }
            }
        }

        async fn get(&mut self, number: u64, path: &Path) -> Result<Vec<u8>, String> {
            self.files.wanted(FilesWanted::Get(FileInfo {
                number,
                path: path.to_str().unwrap().into(),
                ..FileInfo::default()
            }));
            let (mut all, mut size) = (Vec::new(), u64::MAX);
            while (all.len() as u64) < size {
                let message = self.next().await;
                match message.to_client().unwrap().unwrap() {
                    ToClient::Files(FilesTold::Opened(file)) => size = file.size,
                    ToClient::Files(FilesTold::Part(part)) => {
                        all.extend(part.data);
                        let bytes = all.len() as u64;
                        let progress = FileProgress { number, bytes };
                        self.files.wanted(FilesWanted::Received(progress));
                    }
                    ToClient::Files(FilesTold::Stopped { reason, .. }) => {
                        return Err(reason.to_owned());
                    }
                    other => panic!("{other:?}"),
                }
            }
            Ok(all)
        }

        fn names(&self) -> Vec<String> {
            let names = fs::read_dir(&self.folder).unwrap();
            let mut names: Vec<_> = names
                .map(|entry| entry.unwrap().file_name().into_string().unwrap())
                .collect();
            names.sort();
            names
        }
    }

    impl Drop for Test {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.folder);
        }
    }

    #[tokio::test]
    async fn files_arrive_whole_or_not_at_all() {
        let mut test = Test::new("files", &nobody(), Grant::owner());
        let data: Vec<u8> = (0..1_000_000_u32).map(|n| (n * 7 / 3) as u8).collect();
        let size = data.len() as u64;
        assert_eq!(test.send(1, "a.txt", size, &data).await, "a.txt");
        // What is there stays.
        assert_eq!(test.send(2, "a.txt", 3, b"new").await, "a (2).txt");
        assert_eq!(test.send(3, "empty", 0, b"").await, "empty");
        assert_eq!(fs::read(test.folder.join("a.txt")).unwrap(), data);

        for name in ["", "..", "a/b", "../a"] {
            let answer = test.send(4, name, 1, b"1").await;
            assert!(answer.starts_with("stopped"), "{name}: {answer}");
        }
        assert!(test.send(5, "b", 2, b"123").await.starts_with("stopped"));
        let answer = test.send(6, "b", u64::MAX, b"1").await;
        assert_eq!(answer, format!("stopped: {NO_ROOM}"));

        assert_eq!(test.get(7, &test.folder.join("a.txt")).await, Ok(data));
        assert!(test.get(8, &test.folder.clone()).await.is_err());
        assert!(test.get(9, Path::new("a.txt")).await.is_err());

        // The connection ends in the middle.
        let file = FileInfo {
            number: 10,
            path: test.folder.to_str().unwrap().to_owned().into(),
            name: "half".into(),
            size: 10,
        };
        test.files.wanted(FilesWanted::Send(file));
        let data = &[1; 5];
        let number = 10;
        test.files
            .wanted(FilesWanted::Part(FilePart { number, data }));
        test.next().await;
        assert_eq!(test.names().len(), 4);
        test.files.wanted(FilesWanted::Stop(number));
        test.next().await;
        assert_eq!(test.names(), ["a (2).txt", "a.txt", "empty"]);
    }

    #[tokio::test]
    async fn policies_decide_about_paths_and_links_dont_get_around_them() {
        let text = r#"permit (principal, action, resource);
            forbid (principal, action == Fae::Action::"fileDownload", resource)
            when { context has file && context.file.path like "*/secret/*" };
            forbid (principal, action == Fae::Action::"fileUpload", resource)
            when { context.sizeBytes > 5 || context has file && context.file.type == "exe" };"#;
        let viewers = nobody_with(policies("files", text));
        let mut test = Test::new("files-policy", &viewers, Grant::owner());
        let secret = test.folder.join("secret");
        fs::create_dir(&secret).unwrap();
        fs::write(secret.join("a"), "1").unwrap();
        std::os::unix::fs::symlink(secret.join("a"), test.folder.join("link")).unwrap();
        for path in ["secret/a", "link"] {
            let answer = test.get(1, &test.folder.join(path)).await;
            assert_eq!(answer, Err(NOT_FROM.into()));
        }
        assert!(list(&test.files.person, secret.to_str().unwrap()).is_err());
        assert_eq!(
            list(&test.files.person, test.folder.to_str().unwrap())
                .unwrap()
                .entries
                .len(),
            2
        );
        let refused = format!("stopped: {NOT_TO}");
        assert_eq!(test.send(2, "a", 6, b"123456").await, refused);
        assert_eq!(test.send(3, "a.EXE", 1, b"1").await, refused);
        assert_eq!(test.send(4, "a.txt", 1, b"1").await, "a.txt");

        let guest = Grant::guest("Zo\u{eb}", Access::Control).unwrap();
        let mut test = Test::new("files-guest", &nobody(), guest);
        assert_eq!(test.send(1, "a", 1, b"1").await, refused);
        fs::write(test.folder.join("a"), "1").unwrap();
        let answer = test.get(2, &test.folder.join("a")).await;
        assert_eq!(answer, Err(NOT_FROM.into()));
    }

    #[test]
    fn downloads_go_where_the_person_wants_them() {
        let home = Path::new("/home/a");
        let read = |text| chosen_downloads(text, home);
        let german = "# XDG_DOWNLOAD_DIR=\"$HOME/x\"\nXDG_DOWNLOAD_DIR=\"$HOME/Laden\"\n";
        assert_eq!(read(german), Some("/home/a/Laden".into()));
        assert_eq!(read("XDG_DOWNLOAD_DIR=\"/data\""), Some("/data".into()));
        assert_eq!(read("XDG_DOWNLOAD_DIR=\"data\""), None);
        assert_eq!(read(""), None);
    }
}
