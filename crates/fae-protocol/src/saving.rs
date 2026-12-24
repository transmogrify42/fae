//! Keeps files that arrive in parts, so that nobody ever sees half of one.

use std::ffi::OsStr;
use std::fs::{self, File, OpenOptions};
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};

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

    /// Also if something with this name is there, because someone wants that.
    pub fn replace(self, name: &OsStr) -> io::Result<()> {
        self.file.sync_all()?;
        fs::rename(&self.path, self.folder.join(name))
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
    for number in 1.. {
        let name = match number {
            1 => name.to_owned(),
            _ if extension.is_empty() => format!("{stem} ({number})"),
            _ => format!("{stem} ({number}).{extension}"),
        };
        let path = folder.join(&name);
        // Whoever makes it has the name, also if someone else tries at the same moment.
        match File::create_new(&path).map(drop) {
            Ok(()) => {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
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
