//! Keeps files that arrive in parts, so that nobody ever sees half of one.

use std::ffi::OsStr;
use std::fs::{self, File, Metadata, OpenOptions};
use std::io::{self, BufRead, BufReader, ErrorKind};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

/// A file that isn't whole yet. It goes away unless it gets its name.
pub struct Unfinished {
    pub folder: PathBuf,
    path: PathBuf,
    pub file: File,
}

impl Unfinished {
    /// `hidden` is what it is called until then, which nothing else in this folder is.
    pub fn new(folder: &Path, hidden: &str) -> io::Result<Self> {
        let path = folder.join(hidden);
        let file = (OpenOptions::new().write(true).create_new(true)).open(&path)?;
        Ok(Self {
            folder: folder.to_owned(),
            path,
            file,
        })
    }

    /// Whether it still has so many bytes, and nobody has moved or changed it.
    pub fn has(&self, bytes: u64) -> bool {
        fs::symlink_metadata(&self.path).is_ok_and(|about| about.is_file() && about.len() == bytes)
    }

    /// Also if something with this name is there, because someone wants that.
    pub fn replace(self, name: &OsStr) -> io::Result<()> {
        self.file.sync_all()?;
        fs::rename(&self.path, self.folder.join(name))
    }

    /// Whether the file with this name is the same.
    pub fn is_there(&self, name: &str) -> io::Result<bool> {
        let there = self.folder.join(name);
        // Also so that this never opens a pipe.
        let about = fs::symlink_metadata(&there)?;
        if !about.is_file() || about.len() != self.file.metadata()?.len() {
            return Ok(false);
        }
        let (one, other) = (File::open(there)?, File::open(&self.path)?);
        let (mut one, mut other) = (BufReader::new(one), BufReader::new(other));
        loop {
            let (part, same) = (one.fill_buf()?, other.fill_buf()?);
            let count = part.len().min(same.len());
            if part[..count] != same[..count] {
                return Ok(false);
            }
            if count == 0 {
                return Ok(part.is_empty() && same.is_empty());
            }
            one.consume(count);
            other.consume(count);
        }
    }

    /// Returns the name that it has now. Nothing that is there is ever replaced: a second one
    /// gets a number.
    pub fn keep(self, name: &str) -> io::Result<String> {
        // Otherwise it could have its name but not its content if the computer loses power now.
        self.file.sync_all()?;
        give_name(&self.path, &self.folder, name)
    }
}

impl Drop for Unfinished {
    fn drop(&mut self) {
        // It is gone if it got its name.
        let _ = fs::remove_file(&self.path);
    }
}

fn give_name(from: &Path, folder: &Path, name: &str) -> io::Result<String> {
    let whole = Path::new(name);
    let part = |part: Option<&OsStr>| part.and_then(OsStr::to_str).unwrap_or_default().to_owned();
    let (stem, extension) = (part(whole.file_stem()), part(whole.extension()));
    let name = |number| match number {
        1 => name.to_owned(),
        _ if extension.is_empty() => format!("{stem} ({number})"),
        _ => format!("{stem} ({number}).{extension}"),
    };
    let name = take_name(folder, name, |path| File::create_new(path).map(drop))?;
    let path = folder.join(&name);
    fs::rename(from, &path)
        .map(|()| name)
        .inspect_err(|_| drop(fs::remove_file(&path)))
}

/// Another number whenever a file has changed, or zero if the system doesn't know.
pub fn changed(about: &Metadata) -> u64 {
    let changed = about.modified().ok();
    let since = changed.and_then(|changed| changed.duration_since(UNIX_EPOCH).ok());
    since.map_or(0, |since| since.as_nanos() as u64)
}

/// Whether there is an empty folder.
pub fn is_empty_folder(path: &Path) -> io::Result<bool> {
    Ok(fs::symlink_metadata(path)?.is_dir() && fs::read_dir(path)?.next().is_none())
}

/// Makes a folder in another one, and returns the name that it has. A second one gets a number.
pub fn make_folder(folder: &Path, name: &str) -> io::Result<String> {
    let name = |number| match number {
        1 => name.to_owned(),
        // Folders have no extension, also if there is a dot.
        _ => format!("{name} ({number})"),
    };
    take_name(folder, name, |path| fs::create_dir(path))
}

/// Tries names until one is free. Whoever makes something has its name, also if someone else
/// tries at the same moment.
fn take_name(
    folder: &Path,
    name: impl Fn(u32) -> String,
    make: impl Fn(&Path) -> io::Result<()>,
) -> io::Result<String> {
    for number in 1.. {
        let name = name(number);
        match make(&folder.join(&name)) {
            Ok(()) => return Ok(name),
            Err(reason) if reason.kind() == ErrorKind::AlreadyExists => {}
            Err(reason) => return Err(reason),
        }
    }
    unreachable!("there are enough numbers")
}

/// Where this person's programs put downloads. None without a home folder.
pub fn downloads() -> Option<PathBuf> {
    let home = std::env::home_dir()?;
    let settings = std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from);
    let settings = settings.filter(|folder| folder.is_absolute());
    let settings = settings.unwrap_or_else(|| home.join(".config"));
    // Only some systems have this file.
    let text = fs::read_to_string(settings.join("user-dirs.dirs")).unwrap_or_default();
    Some(chosen_downloads(&text, &home).unwrap_or_else(|| home.join("Downloads")))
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

#[cfg(all(test, unix))]
mod tests {
    use super::*;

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
