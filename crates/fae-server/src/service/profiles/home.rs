//! Reads and changes someone's home.

use super::store::{Store, at_once, hash_of_file};
use super::{Entry, Files, nanoseconds, time_of};
use rustix::fs::{Mode, chmod};
use std::fs::{self, File, Metadata};
use std::io;
use std::os::unix::fs::{MetadataExt, symlink};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// What its owner needs to change what is in a folder.
const OPEN: u32 = 0o700;

pub struct Home {
    folder: PathBuf,
    leave_out: Vec<String>,
}

impl Home {
    pub fn new(folder: PathBuf, leave_out: Vec<String>) -> Self {
        Self { folder, leave_out }
    }

    pub fn path(&self, path: &str) -> PathBuf {
        self.folder.join(path)
    }

    /// Lists what is there. Files that haven't changed since `before` aren't read.
    pub fn read(&self, before: &Files) -> Result<Files, String> {
        let problem = |reason| format!("Can't read {}: {reason}", self.folder.display());
        let device = fs::metadata(&self.folder).map_err(problem)?.dev();
        let mut found = Files::new();
        let mut unknown = Vec::new();
        let mut folders = vec![String::new()];
        while let Some(folder) = folders.pop() {
            let entries = match fs::read_dir(self.path(&folder)) {
                Ok(entries) => entries,
                // People can have folders that they may not read themselves.
                Err(reason) if !folder.is_empty() => {
                    log!("{folder} stays here: {reason}");
                    continue;
                }
                Err(reason) => return Err(problem(reason)),
            };
            for entry in entries.flatten() {
                let name = entry.file_name();
                let Some(name) = name.to_str() else {
                    log!("{} stays here, because of its name", entry.path().display());
                    continue;
                };
                let path = match &*folder {
                    "" => name.to_owned(),
                    folder => format!("{folder}/{name}"),
                };
                let Ok(about) = entry.metadata() else {
                    continue;
                };
                // Something else is there on the other servers.
                if self.leave_out.contains(&path) || about.dev() != device {
                    continue;
                }
                let mode = about.mode() & 0o7777;
                if about.is_dir() {
                    found.insert(path.clone(), Entry::Folder(mode));
                    folders.push(path);
                } else if about.is_symlink() {
                    let target = fs::read_link(entry.path());
                    if let Some(target) =
                        target.ok().and_then(|target| Some(target.to_str()?.into()))
                    {
                        found.insert(path, Entry::Link(target));
                    }
                } else if about.is_file() {
                    match known(before.get(&path), &about) {
                        Some(entry) => drop(found.insert(path, entry)),
                        None => unknown.push((path, about)),
                    }
                }
            }
        }
        let read = Mutex::new(found);
        let hashed = at_once(unknown, |(path, about)| {
            match hash_of_file(&self.path(&path)) {
                Ok(hash) => {
                    let entry = Entry::File {
                        hash,
                        size: about.len(),
                        mode: about.mode() & 0o7777,
                        modified: nanoseconds(about.modified()?),
                    };
                    read.lock().expect("nothing panics").insert(path, entry);
                }
                Err(reason) => log!("{path} stays here: {reason}"),
            }
            Ok(())
        });
        hashed.map_err(problem)?;
        Ok(read.into_inner().expect("nothing panics"))
    }

    /// Gives the home what `after` has instead of `before`. Everything comes to `incoming` first,
    /// so that nothing changes if the disk is full.
    pub fn change(
        &self,
        before: &Files,
        after: &Files,
        store: &Store,
        incoming: &Path,
    ) -> Result<(), String> {
        let problem = |reason: io::Error| format!("Can't get your files: {reason}");
        let _ = fs::remove_dir_all(incoming);
        fs::create_dir_all(incoming).map_err(problem)?;
        let new = after
            .iter()
            .filter(|(path, entry)| before.get(*path) != Some(*entry));
        let new: Vec<_> = new.collect();
        let mut files = Vec::new();
        for (number, (_, entry)) in new.iter().enumerate() {
            if let Entry::File {
                hash,
                mode,
                modified,
                ..
            } = entry
            {
                files.push((number, hash, *mode, *modified));
            }
        }
        let got = at_once(files, |(number, hash, mode, modified)| {
            let file = incoming.join(number.to_string());
            store.get(hash, &file, mode)?;
            // The mode for new files depends on the person's settings.
            chmod(&file, Mode::from_raw_mode(mode))?;
            File::open(&file)?.set_modified(time_of(modified))
        });
        let changed = got
            .and_then(|()| self.open_folders(before, after))
            .and_then(|()| self.remove(before, after))
            .and_then(|()| self.place(&new, incoming))
            .and_then(|()| self.close_folders(before, after));
        let _ = fs::remove_dir_all(incoming);
        changed.map_err(problem)
    }

    /// Lets files in and out of folders that people may not write in themselves.
    fn open_folders(&self, before: &Files, after: &Files) -> io::Result<()> {
        let paths = before.keys().chain(after.keys());
        let changed = paths.filter(|path| before.get(*path) != after.get(*path));
        for folder in changed.filter_map(|path| Some(path.rsplit_once('/')?.0)) {
            if let Some(Entry::Folder(mode)) = before.get(folder)
                && mode & OPEN != OPEN
            {
                chmod(self.path(folder), Mode::from_raw_mode(mode | OPEN))?;
            }
        }
        Ok(())
    }

    fn close_folders(&self, before: &Files, after: &Files) -> io::Result<()> {
        // What is in a folder comes before it this way.
        for (path, entry) in after.iter().rev() {
            if let Entry::Folder(mode) = entry
                && (mode & OPEN != OPEN || before.get(path) != Some(entry))
            {
                chmod(self.path(path), Mode::from_raw_mode(*mode))?;
            }
        }
        Ok(())
    }

    fn remove(&self, before: &Files, after: &Files) -> io::Result<()> {
        // What is in a folder comes before it this way.
        for (path, old) in before.iter().rev() {
            let is_folder = |entry: Option<&Entry>| matches!(entry, Some(Entry::Folder(_)));
            let new = after.get(path);
            let path = self.path(path);
            let removed = match old {
                Entry::Folder(_) if !is_folder(new) => match fs::remove_dir(path) {
                    // Something in it stays here.
                    Err(reason) if reason.kind() == io::ErrorKind::DirectoryNotEmpty => Ok(()),
                    other => other,
                },
                Entry::File { .. } | Entry::Link(_) if new.is_none() || is_folder(new) => {
                    fs::remove_file(path)
                }
                _ => Ok(()),
            };
            match removed {
                Err(reason) if reason.kind() != io::ErrorKind::NotFound => return Err(reason),
                _ => {}
            }
        }
        Ok(())
    }

    fn place(&self, new: &[(&String, &Entry)], incoming: &Path) -> io::Result<()> {
        for (number, (path, entry)) in new.iter().enumerate() {
            let path = self.path(path);
            match entry {
                Entry::Folder(mode) => {
                    if !path.is_dir() {
                        fs::create_dir(&path)?;
                    }
                    chmod(&path, Mode::from_raw_mode(mode | OPEN))?;
                }
                Entry::Link(target) => {
                    let link = incoming.join(number.to_string());
                    symlink(target, &link)?;
                    fs::rename(link, path)?;
                }
                Entry::File { .. } => fs::rename(incoming.join(number.to_string()), path)?,
            }
        }
        Ok(())
    }
}

/// What Fae knows about a file, if it is still the same.
fn known(before: Option<&Entry>, about: &Metadata) -> Option<Entry> {
    let mut entry = before?.clone();
    let Entry::File {
        size,
        mode,
        modified,
        ..
    } = &mut entry
    else {
        return None;
    };
    let is_same = *size == about.len() && *modified == nanoseconds(about.modified().ok()?);
    *mode = about.mode() & 0o7777;
    is_same.then_some(entry)
}
