//! Lets people's files follow them from server to server, for servers whose homes aren't on shared
//! storage. Before someone's first desktop on a server, their home gets what is new in the
//! shared folder. After their last one there, the folder gets what is new in their home.
//!
//! The shared folder has versions, which never change. Each lists all files, and the files are
//! named after their contents. So whatever breaks off halfway, the last version stays as it was.

mod home;
mod merging;
mod store;

use super::accounts;
use super::person::Person;
use crate::desktop::{linux as system, records};
use home::Home;
use merging::merge;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fmt;
use std::fs::{self, File};
use std::io;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, chown};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use store::Store;
use time::OffsetDateTime;
use time::macros::format_description;

/// The hidden command that does it.
pub const SYNC: &str = "sync";

const FILE: &str = "/etc/fae/profiles.toml";

/// How often to try again if another server writes a version at the same time.
const TRIES: usize = 10;

const BUSY: &str = "Other servers are writing all the time. Try again";

/// What Fae needs to know about the last time, in the home.
const LAST: &str = "profile.json.gz";

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "kebab-case")]
pub(super) struct Settings {
    /// All servers see the same one. Each person has a folder there.
    folder: PathBuf,
    /// What stays on its server, as paths in the home.
    #[serde(default = "usually_left_out")]
    leave_out: Vec<String>,
    /// How many versions to keep.
    #[serde(default = "usually_kept")]
    versions: usize,
}

fn usually_left_out() -> Vec<String> {
    [
        ".cache",
        ".local/share/Trash",
        ".local/share/containers",
        ".Xauthority",
    ]
    .map(String::from)
    .into()
}

fn usually_kept() -> usize {
    30
}

impl Settings {
    fn load() -> Result<Option<Self>, String> {
        accounts::load(Path::new(FILE), |settings: &Self| {
            if settings.versions == 0 {
                return Err("versions: keep at least one".into());
            }
            Ok(())
        })
    }
}

/// Something in a home.
#[derive(Debug, Clone, Serialize, Deserialize)]
enum Entry {
    File {
        hash: String,
        size: u64,
        mode: u32,
        /// In nanoseconds since 1970.
        modified: u64,
    },
    Link(String),
    Folder(u32),
}

impl PartialEq for Entry {
    /// When it was written doesn't matter if the contents are the same.
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (
                Self::File { hash, mode, .. },
                Self::File {
                    hash: other_hash,
                    mode: other_mode,
                    ..
                },
            ) => hash == other_hash && mode == other_mode,
            (Self::Link(one), Self::Link(other)) => one == other,
            (Self::Folder(one), Self::Folder(other)) => one == other,
            _ => false,
        }
    }
}

/// Everything in a home, by its path there.
type Files = BTreeMap<String, Entry>;

/// What was there at one time.
#[derive(Debug, Default, Clone, Serialize, Deserialize)]
pub struct Version {
    number: u64,
    /// In seconds since 1970.
    time: u64,
    /// The server that has written it.
    computer: String,
    files: Files,
}

impl Version {
    fn new(files: Files, computer: &str) -> Self {
        Self {
            number: 0,
            time: super::now(),
            computer: computer.into(),
            files,
        }
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        let files = self.files.values().filter_map(|entry| match entry {
            Entry::File { size, .. } => Some(*size),
            _ => None,
        });
        let (count, size) = files.fold((0, 0), |(count, sum), size| (count + 1, sum + size));
        let format = format_description!("[year]-[month]-[day] [hour]:[minute] UTC");
        let time = OffsetDateTime::from_unix_timestamp(self.time.try_into().unwrap_or(0));
        let time = time.ok().and_then(|time| time.format(format).ok());
        write!(
            f,
            "{:<5} {}  {:<16} {count} files, {} MB",
            self.number,
            time.unwrap_or_default(),
            self.computer,
            size.div_ceil(1_000_000),
        )
    }
}

/// Whether people's files follow them.
pub fn are_used() -> Result<bool, String> {
    Ok(Settings::load()?.is_some())
}

/// Two names can stand for the same user ID, although that is very rare. Then the second person must
/// not get the files of the first.
pub(super) fn check_owner(account: &str, uid: u32) -> Result<(), String> {
    let Some(settings) = Settings::load()? else {
        return Ok(());
    };
    let problem = |reason| format!("Can't read {}: {reason}", settings.folder.display());
    for folder in fs::read_dir(&settings.folder).map_err(problem)?.flatten() {
        let has_it = folder.metadata().is_ok_and(|about| about.uid() == uid);
        if has_it && folder.file_name() != account {
            let other = folder.path();
            return Err(format!(
                "{account} would have the files in {}",
                other.display()
            ));
        }
    }
    Ok(())
}

/// Makes the folder for someone in the shared one. Runs as root.
pub(super) fn make_folder(person: &Person) -> Result<(), String> {
    let Some(settings) = Settings::load()? else {
        return Ok(());
    };
    let folder = settings.folder.join(&person.account.name);
    if folder.is_dir() {
        return Ok(());
    }
    if !settings.folder.is_dir() {
        return Err(format!("{} isn't there", settings.folder.display()));
    }
    let made = fs::DirBuilder::new().mode(0o700).create(&folder);
    made.and_then(|()| chown(&folder, Some(person.uid), Some(person.gid)))
        .map_err(|reason| format!("Can't make {} for its owner: {reason}", folder.display()))
}

/// Makes the home and the shared folder the same, unless a desktop is running here, whose programs
/// would write at the same time. Runs as the home's owner.
pub fn sync() -> Result<(), String> {
    let Some(place) = Place::find()? else {
        return Ok(());
    };
    let _lock = place.lock()?;
    if !records::running()?.is_empty() {
        return Ok(());
    }
    place.sync()
}

/// The versions in the shared folder, the newest first.
pub fn versions() -> Result<Vec<Version>, String> {
    let place = Place::find()?.ok_or("Your files don't follow you between servers here")?;
    let mut versions = Vec::new();
    for number in place
        .store
        .numbers()
        .map_err(|reason| place.problem(&reason))?
    {
        versions.extend(place.store.read(number).ok());
    }
    versions.reverse();
    Ok(versions)
}

/// Makes an old version the newest one again. The versions between them stay.
pub fn restore(number: u64) -> Result<(), String> {
    let place = Place::find()?.ok_or("Your files don't follow you between servers here")?;
    let old = place.store.read(number);
    place.restore(&old.map_err(|_| format!("There is no version {number}"))?)
}

/// A home on one server, and its owner's part of the shared folder.
struct Place {
    home: Home,
    store: Store,
    /// Fae's own folder in the home, which stays there.
    state: PathBuf,
    computer: String,
}

impl Place {
    fn find() -> Result<Option<Self>, String> {
        let Some(settings) = Settings::load()? else {
            return Ok(None);
        };
        let home = std::env::home_dir().ok_or("You have no home folder")?;
        let state = system::state_folder().ok_or("You have no home folder")?;
        let account = crate::desktop::account().name.clone();
        let store = Store::new(settings.folder.join(account), settings.versions);
        let computer = system::computer();
        Ok(Some(Self::new(
            home,
            state,
            settings.leave_out,
            store,
            computer,
        )))
    }

    fn new(
        home: PathBuf,
        state: PathBuf,
        mut leave_out: Vec<String>,
        store: Store,
        computer: String,
    ) -> Self {
        let own = state.strip_prefix(&home).ok();
        leave_out.extend(own.and_then(Path::to_str).map(String::from));
        Self {
            home: Home::new(home, leave_out),
            store,
            state,
            computer,
        }
    }

    fn problem(&self, reason: &io::Error) -> String {
        format!(
            "Can't use the shared folder {}: {reason}",
            self.store.folder.display()
        )
    }

    /// Two desktops that start or end at once wait for each other.
    fn lock(&self) -> Result<File, String> {
        let lock = || {
            system::make_private_folder(&self.state)?;
            let lock = File::create(self.state.join("profile.lock"))?;
            lock.lock()?;
            Ok(lock)
        };
        lock().map_err(|reason: io::Error| {
            format!("Can't write in {}: {reason}", self.state.display())
        })
    }

    fn newest(&self) -> Result<Version, String> {
        let newest = self.store.newest();
        newest.map_err(|reason| self.problem(&reason))
    }

    fn restore(&self, old: &Version) -> Result<(), String> {
        for _ in 0..TRIES {
            let next = Version::new(old.files.clone(), &self.computer);
            match self.store.publish(self.newest()?.number + 1, next) {
                Err(reason) if reason.kind() == io::ErrorKind::AlreadyExists => {}
                other => return other.map_err(|reason| self.problem(&reason)),
            }
        }
        Err(BUSY.into())
    }

    fn sync(&self) -> Result<(), String> {
        let last = self.state.join(LAST);
        // Without it, this is the first time here.
        let before: Files = store::unpack(&last).unwrap_or_default();
        let problem = |reason: io::Error| self.problem(&reason);
        for _ in 0..TRIES {
            let here = self.home.read(&before)?;
            let newest = self.newest()?;
            let merged = merge(&before, &here, &newest, &self.computer);
            // What isn't in the shared folder yet comes from here.
            let new = merged.files.iter().filter(|(path, entry)| {
                newest.files.get(*path) != Some(*entry) && merged.source(path) == Some(*entry)
            });
            let new = new.map(|(path, entry)| (merged.path_here(path), entry));
            let lost = merged.lost.iter().map(|path| (path.as_str(), &here[path]));
            let wanted: Vec<_> = new.chain(lost).collect();
            self.store.add(&self.home, &wanted).map_err(problem)?;
            let mut number = newest.number;
            let mut publish = |files: &Files| {
                number += 1;
                let version = Version::new(files.clone(), &self.computer);
                self.store.publish(number, version)
            };
            let mut published = Ok(());
            if !merged.lost.is_empty() {
                // Someone may want these files back.
                published = publish(&here);
            }
            if published.is_ok() && (!merged.lost.is_empty() || merged.files != newest.files) {
                published = publish(&merged.files);
            }
            match published {
                Err(reason) if reason.kind() == io::ErrorKind::AlreadyExists => continue,
                other => other.map_err(problem)?,
            }
            let incoming = self.state.join("incoming");
            self.home
                .change(&here, &merged.files, &self.store, &incoming)?;
            return store::pack(&last, &merged.files)
                .map_err(|reason| format!("Can't write {}: {reason}", last.display()));
        }
        Err(BUSY.into())
    }
}

fn nanoseconds(time: SystemTime) -> u64 {
    let since = time.duration_since(UNIX_EPOCH).unwrap_or_default();
    since.as_nanos().try_into().unwrap_or(u64::MAX)
}

fn time_of(nanoseconds: u64) -> SystemTime {
    UNIX_EPOCH + Duration::from_nanos(nanoseconds)
}

#[cfg(test)]
mod tests;
