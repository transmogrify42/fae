//! Copies files between the desktop's computer and the person who is connected. Each one has its
//! own thread, so that a slow disk holds up nothing else.

use super::exporting::export;
use super::policies::Action;
use super::system;
use super::uploads::{About, Place, Upload, Uploads};
use super::viewers::Viewers;
use fae_protocol::saving::{self, Unfinished, changed, downloads, is_empty_folder};
use fae_protocol::{
    Entry, FileInfo, FilePart, FileProgress, FilesTold, FilesWanted, Folder, PART, Pace, ToClient,
};
use std::collections::HashMap;
use std::fs::{self, File, Metadata};
use std::io::{self, ErrorKind, Read, Seek, SeekFrom};
use std::ops::Range;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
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
const NOT_TO: &str = "You don't have permission to copy this to the desktop";
const NOT_FROM: &str = "You don't have permission to copy this from the desktop";

/// The files of one connection.
pub struct Files {
    person: Person,
    uploads: Arc<Uploads>,
    room: Arc<Semaphore>,
    /// Those on their way, by number.
    going: HashMap<u64, Going>,
}

/// Dropping it ends it. What has arrived in the desktop stays where it is.
struct Going {
    to: mpsc::Sender<Arrived>,
    /// Only for uploads.
    place: Option<Place>,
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
    pub fn new(
        id: u64,
        viewers: Viewers,
        uploads: Arc<Uploads>,
        to: mpsc::Sender<Vec<u8>>,
    ) -> Self {
        Self {
            person: Person { id, viewers, to },
            uploads,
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
            FilesWanted::Send(file) => {
                let place = self.place_of(&file.key);
                self.copy(file, Some(place.clone()), move |person, file, arriving| {
                    to_desktop(person, file, &place, arriving).inspect_err(|_| place.forget())
                });
            }
            FilesWanted::Get(file) => self.copy(file, None, from_desktop),
            FilesWanted::GetPrinted(file) => self.copy(file, None, from_printer),
            FilesWanted::GetVideo { file, since, until } => {
                self.copy(file, None, move |person, file, arriving| {
                    from_recording(person, file, since..until, arriving)
                });
            }
            FilesWanted::MakeFolder(folder) => {
                self.copy(folder, None, |person, folder, _| {
                    make_folder(person, folder)
                });
            }
            FilesWanted::Part(FilePart { number, data }) => {
                self.pass_on(number, Arrived::Part(data.to_owned()));
            }
            FilesWanted::Received(FileProgress { number, bytes }) => {
                self.pass_on(number, Arrived::Progress(bytes));
            }
            FilesWanted::Pause(number) => drop(self.going.remove(&number)),
            FilesWanted::Stop(number) => {
                let going = self.going.remove(&number);
                forget(going.and_then(|going| going.place));
            }
            FilesWanted::Forget(key) => forget(Some(self.place_of(key))),
        }
    }

    fn place_of(&self, key: &[u8]) -> Place {
        let whose = self.person.viewers.whose(self.person.id);
        self.uploads.open(key, whose)
    }

    fn copy(
        &mut self,
        file: FileInfo,
        place: Option<Place>,
        how: impl FnOnce(&Person, &FileInfo, mpsc::Receiver<Arrived>) -> Result<(), String>
        + Send
        + 'static,
    ) {
        let number = file.number;
        let (person, file) = (self.person.clone(), file.into_owned());
        let (to, arriving) = mpsc::channel(WAITING);
        self.going.retain(|_, going| !going.to.is_closed());
        let has_started = self.start(move || {
            if let Err(reason) = how(&person, &file, arriving) {
                person.tell(FilesTold::Stopped {
                    number,
                    reason: &reason,
                });
            }
        });
        if has_started {
            self.going.insert(number, Going { to, place });
        } else {
            forget(place);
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
        if going.is_some_and(|going| going.to.try_send(what).is_err()) {
            self.going.remove(&number);
        }
    }
}

/// Removes what has arrived, which can take a while.
fn forget(place: Option<Place>) {
    if let Some(place) = place {
        drop(spawn_blocking(move || place.forget()));
    }
}

impl Person {
    /// Returns whether they are still there.
    fn tell(&self, what: FilesTold) -> bool {
        let message = ToClient::Files(what).to_bytes();
        self.to.blocking_send(message).is_ok()
    }

    fn may(&self, action: Action, path: &str, bytes: u64) -> bool {
        (self.viewers).may_copy_file(self.id, action, path, bytes)
    }

    fn note(&self, action: Action, path: &str, bytes: u64) {
        self.viewers.note_file(self.id, action, path, bytes);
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
        if self
            .person
            .may(self.action, &system::written(&self.path), self.bytes)
        {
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
        ErrorKind::NotFound => GONE.into(),
        ErrorKind::PermissionDenied => "Your account can't open this".into(),
        ErrorKind::StorageFull | ErrorKind::QuotaExceeded => NO_ROOM.into(),
        _ => reason.to_string(),
    }
}

const GONE: &str = "This isn't there any more";
const NO_ROOM: &str = "There isn't enough room on the desktop's computer";

/// The home folder if `path` is empty.
fn find_folder(path: &str) -> Result<PathBuf, String> {
    let path = if path.is_empty() {
        std::env::home_dir().ok_or("You have no home folder")?
    } else {
        system::path_of(path)
    };
    if !path.is_absolute() {
        return Err("This isn't a whole path".into());
    }
    // Policies are about where something really is.
    path.canonicalize().map_err(explain)
}

/// Where something from the person goes: the folder for downloads if `path` is empty.
fn find_target(path: &str, name: &str) -> Result<PathBuf, String> {
    if !system::is_file_name(name) {
        return Err("This name can't be used on the desktop".into());
    }
    if !path.is_empty() {
        return find_folder(path);
    }
    let folder = downloads().ok_or("You have no home folder")?;
    fs::create_dir_all(&folder).map_err(explain)?;
    folder.canonicalize().map_err(explain)
}

/// Policies tell a folder from a file by the slash at the end.
fn with_slash(path: &str) -> String {
    format!("{}/", path.trim_end_matches('/'))
}

fn list(person: &Person, folder: &str) -> Result<Folder<'static>, String> {
    let may = |path: &str| {
        let may = person.may(Action::FileDownload, &with_slash(path), 0);
        let why = "You don't have permission to see this folder";
        may.then_some(()).ok_or(why)
    };
    if let Some(names) = system::top_folders(folder) {
        may(folder)?;
        let entry = |name: String| Entry {
            name: name.into(),
            is_folder: true,
            size: 0,
            changed: 0,
        };
        return Ok(Folder {
            path: folder.to_owned().into(),
            problem: "".into(),
            entries: names.into_iter().map(entry).collect(),
        });
    }
    let folder = find_folder(folder)?;
    let path = system::written(&folder);
    may(&path)?;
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
        path: path.into(),
        problem: "".into(),
    })
}

fn seconds(about: &Metadata) -> u64 {
    let changed = about.modified().ok();
    let since = changed.and_then(|changed| changed.duration_since(UNIX_EPOCH).ok());
    since.map_or(0, |since| since.as_secs())
}

fn to_desktop(
    person: &Person,
    file: &FileInfo,
    place: &Place,
    mut arriving: mpsc::Receiver<Arrived>,
) -> Result<(), String> {
    let name = &*file.name;
    let folder = find_target(&file.path, name)?;
    let action = Action::FileUpload;
    let mut permission = Permission::ask(person, action, folder.join(name), file.size)?;
    let about = About {
        folder: folder.clone(),
        name: name.to_owned(),
        size: file.size,
        changed: file.changed,
    };
    let had = place.take(&about);
    let mut bytes = had.as_ref().map_or(0, |had| had.bytes);
    if !system::has_room(&folder, file.size - bytes) {
        return Err(NO_ROOM.into());
    }
    let number = file.number;
    let upload = if let Some(had) = had {
        had
    } else {
        let hidden = format!(".fae-{}-{}-{number}.part", std::process::id(), person.id);
        Upload {
            about,
            unfinished: Unfinished::new(&folder, &hidden).map_err(explain)?,
            bytes,
        }
    };
    let Some(turn) = place.fill(upload) else {
        return Ok(());
    };
    // Whoever sends it again waits until they know where to go on.
    if file.is_again && !file.key.is_empty() {
        person.tell(FilesTold::Opened(FileInfo {
            number,
            path: system::written(&folder).into(),
            name: name.into(),
            size: file.size,
            changed: file.changed,
            from: bytes,
            ..FileInfo::default()
        }));
    }
    while bytes < file.size {
        let part = match arriving.blocking_recv() {
            Some(Arrived::Part(part)) => part,
            Some(Arrived::Progress(_)) => continue,
            // Someone has paused or stopped it, or the connection is lost.
            None => return Ok(()),
        };
        permission.still()?;
        if bytes + part.len() as u64 > file.size {
            return Err("This file was larger than it seemed".into());
        }
        let Some(now) = place.add(turn, &part).map_err(explain)? else {
            return Ok(());
        };
        bytes = now;
        person.tell(FilesTold::Received(FileProgress { number, bytes }));
    }
    permission.check()?;
    let Some(Upload { unfinished, .. }) = place.finish(turn) else {
        return Ok(());
    };
    let name = if file.is_again && unfinished.is_there(name).unwrap_or(false) {
        name.to_owned()
    } else {
        unfinished.keep(name).map_err(explain)?
    };
    person.note(action, &system::written(&folder.join(&name)), bytes);
    person.tell(FilesTold::Done(FileInfo {
        number,
        path: system::written(&folder).into(),
        name: name.into(),
        size: bytes,
        ..FileInfo::default()
    }));
    Ok(())
}

fn make_folder(person: &Person, wanted: &FileInfo) -> Result<(), String> {
    let action = Action::FileUpload;
    let folder = find_target(&wanted.path, &wanted.name)?;
    let path = |name: &str| with_slash(&system::written(&folder.join(name)));
    if !person.may(action, &path(&wanted.name), 0) {
        return Err(NOT_TO.into());
    }
    let name = &*wanted.name;
    let name = if wanted.is_again && is_empty_folder(&folder.join(name)).unwrap_or(false) {
        name.to_owned()
    } else {
        saving::make_folder(&folder, name).map_err(explain)?
    };
    person.note(action, &path(&name), 0);
    person.tell(FilesTold::Done(FileInfo {
        number: wanted.number,
        path: system::written(&folder).into(),
        name: name.into(),
        ..FileInfo::default()
    }));
    Ok(())
}

fn from_desktop(
    person: &Person,
    wanted: &FileInfo,
    arriving: mpsc::Receiver<Arrived>,
) -> Result<(), String> {
    if !wanted.path.starts_with('/') {
        return Err("This isn't a whole path".into());
    }
    // Where it really is, so that a link can't get around the policies.
    let from = system::path_of(&wanted.path);
    let (file, path) = system::open_to_read(&from).map_err(explain)?;
    let about = file.metadata().map_err(explain)?;
    if !about.is_file() {
        return Err("This isn't a file".into());
    }
    let action = Action::FileDownload;
    let permission = Permission::ask(person, action, path.clone(), about.len())?;
    let name = from.file_name().unwrap_or_default();
    let name = name.to_string_lossy();
    send(
        wanted,
        &name,
        &Mutex::new(file),
        permission,
        arriving,
        || {
            person.note(action, &system::written(&path), about.len());
        },
    )
}

/// What someone has printed. The path only says which that is.
fn from_printer(
    person: &Person,
    wanted: &FileInfo,
    arriving: mpsc::Receiver<Arrived>,
) -> Result<(), String> {
    let (path, name) = person.viewers.printed(&wanted.path).ok_or(GONE)?;
    let file = File::open(&path).map_err(explain)?;
    let size = file.metadata().map_err(explain)?.len();
    let permission = Permission::ask(person, Action::Print, path, size)?;
    send(
        wanted,
        &name,
        &Mutex::new(file),
        permission,
        arriving,
        || {
            person.viewers.forget_printed(&wanted.path);
        },
    )
}

/// A part of a recording as a video. That can take a while to make.
fn from_recording(
    person: &Person,
    wanted: &FileInfo,
    part: Range<u32>,
    arriving: mpsc::Receiver<Arrived>,
) -> Result<(), String> {
    let viewers = &person.viewers;
    let id = &*wanted.path;
    let recording = viewers.recording(person.id, id)?;
    // The name is the person's own choice, so the policies hear of another one.
    let path = recording.folder.join("recording.mp4");
    let action = Action::FileDownload;
    // Before the work, and then again with the size.
    Permission::ask(person, action, path.clone(), 0)?;
    let ready = viewers.video(id, &part);
    let file = if let Some(ready) = ready {
        ready
    } else {
        let number = wanted.number;
        let go_on =
            |percent| person.tell(FilesTold::Making { number, percent }) && !arriving.is_closed();
        go_on(0);
        let make = || {
            // People still use the desktop meanwhile. This is about one thread, which ends after that.
            system::stand_back();
            export(&recording, part.clone(), go_on)
        };
        let made = std::thread::scope(|scope| scope.spawn(make).join());
        let made = made.map_err(|_| "The video couldn't be made")??;
        let Some(made) = made else { return Ok(()) };
        viewers.keep_video(id, part, made)
    };
    let size = {
        let file = file.lock().map_err(|_| GONE)?;
        file.metadata().map_err(explain)?.len()
    };
    let permission = Permission::ask(person, action, path, size)?;
    send(wanted, &wanted.name, &file, permission, arriving, || {
        viewers.note_recording(person.id, "saved a recording as a video", id);
    })
}

/// Sends a file that is open, or the rest of it. `is_done` comes before the last part. Others may
/// read the same one.
fn send(
    wanted: &FileInfo,
    name: &str,
    file: &Mutex<File>,
    mut permission: Permission,
    mut arriving: mpsc::Receiver<Arrived>,
    is_done: impl FnOnce(),
) -> Result<(), String> {
    let person = permission.person;
    let open = || file.lock().map_err(|_| GONE);
    let about = open()?.metadata().map_err(explain)?;
    let (number, size, changed) = (wanted.number, about.len(), changed(&about));
    // The rest of another version would make a file that never was.
    let is_same = changed != 0 && wanted.changed == changed && wanted.size == size;
    let from = if is_same && wanted.from < size {
        wanted.from
    } else {
        0
    };
    person.tell(FilesTold::Opened(FileInfo {
        number,
        path: system::written(&permission.path).into(),
        name: name.into(),
        size,
        changed,
        from,
        ..FileInfo::default()
    }));
    let mut pace = Pace::default();
    let mut part = vec![0; PART];
    let mut sent = from;
    let mut is_done = Some(is_done);
    while sent < size {
        while !pace.has_room() {
            match arriving.blocking_recv() {
                Some(Arrived::Progress(bytes)) => {
                    pace.arrived(bytes.saturating_sub(from), Instant::now());
                }
                Some(Arrived::Part(_)) => {}
                None => return Ok(()),
            }
        }
        permission.still()?;
        let most = (size - sent).min(PART as u64) as usize;
        let count = {
            let mut file = open()?;
            file.seek(SeekFrom::Start(sent)).map_err(explain)?;
            file.read(&mut part[..most]).map_err(explain)?
        };
        if count == 0 {
            return Err(HAS_CHANGED.into());
        }
        sent += count as u64;
        // The last part makes it whole for the other side, so this has to come first.
        if sent == size {
            let now = open()?.metadata().map_err(explain)?;
            if now.len() != size || now.modified().ok() != about.modified().ok() {
                return Err(HAS_CHANGED.into());
            }
            if let Some(is_done) = is_done.take() {
                is_done();
            }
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
    use crate::desktop::{exporting, recordings};
    use fae_protocol::{Access, Received, receive};
    use std::path::Path;

    fn connect(
        viewers: &Viewers,
        who: Grant,
        uploads: Arc<Uploads>,
    ) -> (Files, mpsc::Receiver<Vec<u8>>) {
        let (joined, _) = viewers.join(who, Client::default(), None);
        let (to, told) = mpsc::channel(4);
        let files = Files::new(joined.id, viewers.clone(), uploads, to);
        // The viewer has to stay until the end.
        std::mem::forget(joined);
        (files, told)
    }

    struct Test {
        folder: PathBuf,
        files: Files,
        told: mpsc::Receiver<Vec<u8>>,
    }

    impl Test {
        fn new(name: &str, viewers: &Viewers, who: Grant) -> Self {
            let folder = std::env::temp_dir().join(format!("fae-{name}-{}", std::process::id()));
            fs::create_dir_all(&folder).unwrap();
            let (files, told) = connect(viewers, who, Arc::default());
            Self {
                folder: folder.canonicalize().unwrap(),
                files,
                told,
            }
        }

        /// The old connection is still there, and doesn't know that it is lost.
        fn connect_again(&mut self, who: Grant) -> Files {
            let (viewers, uploads) = (&self.files.person.viewers, &self.files.uploads);
            let (files, told) = connect(viewers, who, Arc::clone(uploads));
            self.told = told;
            std::mem::replace(&mut self.files, files)
        }

        /// Sends the first part of something, and waits until it is there.
        async fn begin(&mut self, file: &FileInfo<'static>, data: &[u8]) {
            let number = file.number;
            self.files.wanted(FilesWanted::Send(file.clone()));
            self.files
                .wanted(FilesWanted::Part(FilePart { number, data }));
            let message = self.next().await;
            let bytes = data.len() as u64;
            let received = FilesTold::Received(FileProgress { number, bytes });
            assert_eq!(
                message.to_client().unwrap(),
                Some(ToClient::Files(received))
            );
        }

        /// Where a file goes on, or why it doesn't.
        async fn go_on(&mut self, number: u64, file: &FileInfo<'static>) -> Result<u64, String> {
            self.files.wanted(FilesWanted::Send(FileInfo {
                number,
                is_again: true,
                ..file.clone()
            }));
            let message = self.next().await;
            match message.to_client().unwrap().unwrap() {
                ToClient::Files(FilesTold::Opened(opened)) => Ok(opened.from),
                ToClient::Files(FilesTold::Stopped { reason, .. }) => Err(reason.to_owned()),
                other => panic!("{other:?}"),
            }
        }

        /// Removing a file takes a moment.
        async fn waits_for(&self, names: &[&str]) {
            for _ in 0..500 {
                if self.names() == names {
                    return;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            panic!("{:?} are there", self.names());
        }

        async fn next(&mut self) -> Received {
            let message = tokio::time::timeout(Duration::from_secs(5), self.told.recv());
            let message = message.await.unwrap().unwrap();
            receive(&mut &message[..]).await.unwrap().unwrap()
        }

        /// Something with this name in the test's folder.
        fn info(&self, number: u64, name: &str, size: u64) -> FileInfo<'static> {
            FileInfo {
                number,
                path: system::written(&self.folder).into(),
                name: name.to_owned().into(),
                size,
                ..FileInfo::default()
            }
        }

        async fn send(&mut self, number: u64, name: &str, size: u64, data: &[u8]) -> String {
            let file = self.info(number, name, size);
            self.files.wanted(FilesWanted::Send(file));
            for data in data.chunks(PART) {
                self.files
                    .wanted(FilesWanted::Part(FilePart { number, data }));
            }
            self.answer().await
        }

        async fn make_folder(&mut self, number: u64, name: &str) -> String {
            let folder = self.info(number, name, 0);
            self.files.wanted(FilesWanted::MakeFolder(folder));
            self.answer().await
        }

        /// The last word about something that goes to the desktop.
        async fn answer(&mut self) -> String {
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
                path: system::written(path).into(),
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
        let file = test.info(10, "half", 10);
        test.files.wanted(FilesWanted::Send(file));
        let data = &[1; 5];
        let number = 10;
        test.files
            .wanted(FilesWanted::Part(FilePart { number, data }));
        test.next().await;
        assert_eq!(test.names().len(), 4);
        test.files.wanted(FilesWanted::Stop(number));
        test.waits_for(&["a (2).txt", "a.txt", "empty"]).await;
    }

    #[tokio::test]
    async fn an_upload_goes_on_after_a_pause_and_on_a_new_connection() {
        let everyone = policies("pause", "permit (principal, action, resource);");
        let mut test = Test::new("pause", &nobody_with(everyone), Grant::owner());
        let file = FileInfo {
            changed: 5,
            key: vec![1; 16].into(),
            ..test.info(1, "a", 9)
        };
        test.begin(&file, b"123").await;
        test.files.wanted(FilesWanted::Pause(1));
        assert_eq!(test.go_on(2, &file).await, Ok(3));
        let part = |number, data| FilesWanted::Part(FilePart { number, data });
        test.files.wanted(part(2, b"456"));
        test.next().await;
        let mut old = test.connect_again(Grant::owner());
        assert_eq!(test.go_on(3, &file).await, Ok(6));
        // This was still on its way on the old one.
        old.wanted(part(2, b"xxx"));
        test.files.wanted(part(3, b"789"));
        assert_eq!(test.answer().await, "a");
        assert_eq!(fs::read(test.folder.join("a")).unwrap(), b"123456789");
        assert_eq!(test.names(), ["a"]);

        // Another version starts over.
        let file = FileInfo { number: 4, ..file };
        test.begin(&file, b"123").await;
        test.files.wanted(FilesWanted::Pause(4));
        let file = FileInfo { changed: 6, ..file };
        assert_eq!(test.go_on(5, &file).await, Ok(0));
        test.files.wanted(part(5, b"12"));
        test.next().await;
        test.files.wanted(FilesWanted::Pause(5));

        // Someone else doesn't get there, and can't remove it.
        let guest = Grant::guest("Zo\u{eb}", Access::Control).unwrap();
        drop(test.connect_again(guest));
        test.files.wanted(FilesWanted::Forget(&file.key));
        assert_eq!(test.go_on(1, &file).await, Ok(0));
        test.files.wanted(FilesWanted::Stop(1));
        drop(test.connect_again(Grant::owner()));
        assert_eq!(test.go_on(6, &file).await, Ok(2));
        test.files.wanted(FilesWanted::Pause(6));
        test.files.wanted(FilesWanted::Forget(&file.key));
        test.waits_for(&["a"]).await;
    }

    #[tokio::test]
    async fn nobody_goes_on_without_permission() {
        let text = r#"permit (principal, action, resource);
            forbid (principal, action == Fae::Action::"fileUpload", resource)
            when { context.role == "watching" };"#;
        let viewers = nobody_with(policies("gone", text));
        let guest = Grant::guest("Zo\u{eb}", Access::Control).unwrap();
        let mut test = Test::new("gone", &viewers, guest);
        let file = FileInfo {
            changed: 5,
            key: vec![1; 16].into(),
            ..test.info(1, "a", 9)
        };
        test.begin(&file, b"123").await;
        test.files.wanted(FilesWanted::Pause(1));
        viewers.set_access(test.files.person.id, Access::Watching);
        assert_eq!(test.go_on(2, &file).await, Err(NOT_TO.into()));
        test.waits_for(&[]).await;
    }

    #[tokio::test]
    async fn a_download_goes_on_only_if_the_file_is_still_the_same() {
        let mut test = Test::new("rest", &nobody(), Grant::owner());
        let place = test.folder.join("a");
        fs::write(&place, "123456789").unwrap();
        let mut file = FileInfo {
            path: system::written(&place).into(),
            ..FileInfo::default()
        };
        // What is known of it before, and what comes then.
        for (from, text, expected) in [
            (0, "123456789", "123456789"),
            (6, "123456789", "789"),
            // As long as before, but another one.
            (6, "abcdefghi", "abcdefghi"),
            (6, "abc", "abc"),
        ] {
            if fs::read_to_string(&place).unwrap() != text {
                fs::write(&place, text).unwrap();
            }
            file.number += 1;
            file.from = from;
            test.files.wanted(FilesWanted::Get(file.clone()));
            let message = test.next().await;
            let ToClient::Files(FilesTold::Opened(opened)) = message.to_client().unwrap().unwrap()
            else {
                panic!("It isn't open");
            };
            (file.size, file.changed) = (opened.size, opened.changed);
            assert_eq!(opened.from, text.len() as u64 - expected.len() as u64);
            let message = test.next().await;
            let ToClient::Files(FilesTold::Part(part)) = message.to_client().unwrap().unwrap()
            else {
                panic!("Nothing follows");
            };
            assert_eq!(part.data, expected.as_bytes());
        }
    }

    #[tokio::test]
    async fn a_new_folder_never_joins_another_one() {
        let mut test = Test::new("folders", &nobody(), Grant::owner());
        assert_eq!(test.make_folder(1, "data.v1").await, "data.v1");
        fs::write(test.folder.join("data.v1/a"), "1").unwrap();
        assert_eq!(test.make_folder(2, "data.v1").await, "data.v1 (2)");
        assert_eq!(test.make_folder(3, ".hidden").await, ".hidden");
        // A file has the name already.
        fs::write(test.folder.join("notes"), "1").unwrap();
        assert_eq!(test.make_folder(4, "notes").await, "notes (2)");
        for name in ["", ".", "..", "a/b", "../a", "/a"] {
            let answer = test.make_folder(5, name).await;
            assert!(answer.starts_with("stopped"), "{name}: {answer}");
        }
        let folders = [".hidden", "data.v1", "data.v1 (2)", "notes", "notes (2)"];
        assert_eq!(test.names(), folders);
        assert_eq!(fs::read(test.folder.join("data.v1/a")).unwrap(), b"1");

        for (path, reason) in [("nowhere", "This isn't a whole path"), ("/nowhere", GONE)] {
            let folder = FileInfo {
                path: path.into(),
                ..test.info(6, "a", 0)
            };
            test.files.wanted(FilesWanted::MakeFolder(folder));
            assert_eq!(test.answer().await, format!("stopped: {reason}"));
        }
    }

    #[tokio::test]
    async fn what_comes_again_is_there_only_once() {
        let mut test = Test::new("again", &nobody(), Grant::owner());
        let again = |mut file: FileInfo<'static>| {
            file.is_again = true;
            file
        };
        assert_eq!(test.send(1, "a", 3, b"one").await, "a");
        for (number, data, name) in [(2, b"one", "a"), (3, b"two", "a (2)")] {
            let file = again(test.info(number, "a", 3));
            test.files.wanted(FilesWanted::Send(file));
            let part = FilePart { number, data };
            test.files.wanted(FilesWanted::Part(part));
            assert_eq!(test.answer().await, name);
        }
        assert_eq!(test.make_folder(4, "b").await, "b");
        let folder = FilesWanted::MakeFolder(again(test.info(5, "b", 0)));
        test.files.wanted(folder.clone());
        assert_eq!(test.answer().await, "b");
        fs::write(test.folder.join("b/c"), "1").unwrap();
        test.files.wanted(folder);
        assert_eq!(test.answer().await, "b (2)");
        assert_eq!(test.names(), ["a", "a (2)", "b", "b (2)"]);
    }

    #[tokio::test]
    async fn policies_decide_about_paths_and_links_dont_get_around_them() {
        let text = r#"permit (principal, action, resource);
            forbid (principal, action == Fae::Action::"fileDownload", resource)
            when { context has file && context.file.path like "*/secret/*" };
            forbid (principal, action == Fae::Action::"fileUpload", resource)
            when { context has file && context.file.path like "*/sealed/*" };
            forbid (principal, action == Fae::Action::"fileUpload", resource)
            when { context.sizeBytes > 5 || context has file && context.file.type == "exe" };"#;
        let viewers = nobody_with(policies("files", text));
        let mut test = Test::new("files-policy", &viewers, Grant::owner());
        let secret = test.folder.join("secret");
        fs::create_dir(&secret).unwrap();
        fs::write(secret.join("a"), "1").unwrap();
        // Windows only lets administrators make these.
        #[cfg(unix)]
        std::os::unix::fs::symlink(secret.join("a"), test.folder.join("link")).unwrap();
        for path in ["secret/a", "link"]
            .iter()
            .take(1 + usize::from(cfg!(unix)))
        {
            let answer = test.get(1, &test.folder.join(path)).await;
            assert_eq!(answer, Err(NOT_FROM.into()));
        }
        assert!(list(&test.files.person, &system::written(&secret)).is_err());
        assert_eq!(
            list(&test.files.person, &system::written(&test.folder))
                .unwrap()
                .entries
                .len(),
            1 + usize::from(cfg!(unix))
        );
        let refused = format!("stopped: {NOT_TO}");
        assert_eq!(test.send(2, "a", 6, b"123456").await, refused);
        assert_eq!(test.send(3, "a.EXE", 1, b"1").await, refused);
        assert_eq!(test.send(4, "a.txt", 1, b"1").await, "a.txt");
        assert_eq!(test.make_folder(5, "sealed").await, refused);
        assert_eq!(test.make_folder(6, "public").await, "public");
        // Going around it with another way to the same place doesn't help.
        fs::create_dir(test.folder.join("sealed")).unwrap();
        let around = test.folder.join("public/../sealed");
        let folder = FileInfo {
            path: system::written(&around).into(),
            ..test.info(7, "a", 0)
        };
        test.files.wanted(FilesWanted::MakeFolder(folder));
        assert_eq!(test.answer().await, refused);

        let guest = Grant::guest("Zo\u{eb}", Access::Control).unwrap();
        let mut test = Test::new("files-guest", &nobody(), guest);
        assert_eq!(test.send(1, "a", 1, b"1").await, refused);
        assert_eq!(test.make_folder(3, "b").await, refused);
        fs::write(test.folder.join("a"), "1").unwrap();
        let answer = test.get(2, &test.folder.join("a")).await;
        assert_eq!(answer, Err(NOT_FROM.into()));
    }

    #[tokio::test]
    async fn a_video_goes_on_after_a_new_connection_without_being_made_again() {
        let store = recordings::tests::store("videos");
        let id = exporting::tests::record(&store);
        let viewers = nobody();
        viewers.record_into(store, "work");
        let mut test = Test::new("videos", &viewers, Grant::owner());
        let wanted = |number, from, size, changed| FilesWanted::GetVideo {
            file: FileInfo {
                number,
                path: id.clone().into(),
                name: "work.mp4".into(),
                is_again: number > 1,
                from,
                size,
                changed,
                ..FileInfo::default()
            },
            since: 0,
            until: 500,
        };
        test.files.wanted(wanted(1, 0, 0, 0));
        let mut percents = Vec::new();
        let opened = loop {
            match test.next().await.to_client().unwrap().unwrap() {
                ToClient::Files(FilesTold::Making { percent, .. }) => percents.push(percent),
                ToClient::Files(FilesTold::Opened(file)) => break file.into_owned(),
                other => panic!("{other:?}"),
            }
        };
        assert!(percents[0] == 0 && percents.is_sorted());
        assert_eq!(opened.name, "work.mp4");

        test.connect_again(Grant::owner());
        test.files
            .wanted(wanted(2, 100, opened.size, opened.changed));
        let message = test.next().await;
        let Some(ToClient::Files(FilesTold::Opened(again))) = message.to_client().unwrap() else {
            panic!("it was made again");
        };
        assert_eq!((again.from, again.size), (100, opened.size));

        let refuses = r#"permit (principal, action, resource);
            forbid (principal, action == Fae::Action::"fileDownload", resource)
            when { context has file && context.file.path like "*.mp4" };"#;
        let viewers = nobody_with(policies("videos", refuses));
        let store = recordings::tests::store("no-videos");
        let id = exporting::tests::record(&store);
        viewers.record_into(store, "work");
        let mut test = Test::new("no-videos", &viewers, Grant::owner());
        test.files.wanted(FilesWanted::GetVideo {
            file: test.info(1, "work.txt", 0),
            since: 0,
            until: 500,
        });
        assert_eq!(test.answer().await, "stopped: This recording is gone");
        test.files.wanted(FilesWanted::GetVideo {
            file: FileInfo {
                path: id.into(),
                ..test.info(2, "work.txt", 0)
            },
            since: 0,
            until: 500,
        });
        assert_eq!(test.answer().await, format!("stopped: {NOT_FROM}"));
    }
}
