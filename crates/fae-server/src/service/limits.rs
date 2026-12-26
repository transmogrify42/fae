//! Knows how many desktops the managed service has started. Each has a file that its process
//! keeps locked, so nothing has to be cleaned up after a crash, and the service can restart. Another
//! one beside it says what administrators can know about the desktop.

use super::load::Use;
use crate::desktop::policies::Counts;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::fs::{self, File, OpenOptions, TryLockError};
use std::io::{Read, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

/// A desktop's place. It is free again when this is dropped, or its process ends.
pub struct Taken {
    file: PathBuf,
    _lock: File,
}

impl Drop for Taken {
    fn drop(&mut self) {
        let _ = fs::remove_file(self.file.with_extension("json"));
        let _ = fs::remove_file(&self.file);
    }
}

/// What administrators can know about a desktop.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Known {
    pub display: u32,
    /// Empty if it has none.
    pub name: String,
    /// The person's own name.
    pub owner: String,
    /// The account that it runs in, which people can share.
    pub account: String,
    pub program: String,
    /// The kind of desktop. Empty if there are no kinds.
    pub pool: String,
    /// When it started, in seconds.
    pub since: u64,
    /// Who is connected, and how well that works. The desktop says this, so its owner could change
    /// it.
    pub people: Value,
    /// Whom its owner lets in, as in their settings.
    #[serde(default)]
    pub open: Value,
    /// What the account's programs use.
    #[serde(rename = "use")]
    pub used: Option<Use>,
}

impl Taken {
    /// Changes what administrators can know about it.
    pub fn describe(&self, known: &Known) {
        let file = self.file.with_extension("json");
        let new = self.file.with_extension("new");
        let text = serde_json::to_vec(known).expect("it has only text and numbers");
        // Nobody should read half of it.
        let written = fs::write(&new, text).and_then(|()| fs::rename(&new, &file));
        if let Err(reason) = written {
            log!("Can't write {}: {reason}", file.display());
        }
    }
}

/// Everything that is known about the desktops that run now.
pub fn all(folder: &Path) -> Vec<Known> {
    let folder = folder.join("desktops");
    let files = fs::read_dir(folder).into_iter().flatten().flatten();
    let known = files.filter_map(|file| {
        let path = file.path();
        let is_there = path.extension()? == "json" && is_running(&path.with_extension("desktop"));
        is_there.then(|| serde_json::from_slice(&fs::read(path).ok()?).ok())?
    });
    let mut known: Vec<Known> = known.collect();
    known.sort_unstable_by_key(|desktop| desktop.display);
    known
}

fn is_running(file: &Path) -> bool {
    File::open(file)
        .is_ok_and(|file| matches!(file.try_lock_shared(), Err(TryLockError::WouldBlock)))
}

/// How many desktops there are.
pub fn count(folder: &Path, account: &str) -> Result<Counts, String> {
    let folder = folder.join("desktops");
    fs::create_dir_all(&folder).map_err(problem)?;
    count_in(&folder, account)
}

fn problem(reason: std::io::Error) -> String {
    format!("Can't count the desktops: {reason}")
}

/// Takes a place for a desktop of this account, if `is_allowed` says so. Only one can ask at a
/// time, so that two can't both take the last place.
pub fn take(
    folder: &Path,
    account: &str,
    is_allowed: impl FnOnce(Counts) -> Result<(), String>,
) -> Result<Taken, String> {
    let folder = folder.join("desktops");
    fs::create_dir_all(&folder).map_err(problem)?;
    let turn = open(&folder.join("turn")).map_err(problem)?;
    turn.lock().map_err(problem)?;
    is_allowed(count_in(&folder, account)?)?;

    let mut number = [0; 8];
    rustix::rand::getrandom(&mut number, rustix::rand::GetRandomFlags::empty())
        .map_err(|reason| problem(reason.into()))?;
    let file = folder.join(format!("{:016x}.desktop", u64::from_ne_bytes(number)));
    let mut lock = open(&file).map_err(problem)?;
    lock.lock().map_err(problem)?;
    lock.write_all(account.as_bytes()).map_err(problem)?;
    Ok(Taken { file, _lock: lock })
}

fn count_in(folder: &Path, account: &str) -> Result<Counts, String> {
    let mut counts = Counts {
        on_computer: 0,
        own: 0,
    };
    for file in fs::read_dir(folder).map_err(problem)?.flatten() {
        let path = file.path();
        if path.extension().is_none_or(|kind| kind != "desktop") {
            continue;
        }
        let Ok(mut file) = File::open(&path) else {
            continue;
        };
        if matches!(file.try_lock_shared(), Err(TryLockError::WouldBlock)) {
            let mut owner = String::new();
            file.read_to_string(&mut owner).map_err(problem)?;
            counts.on_computer += 1;
            counts.own += usize::from(owner == account);
        } else {
            let _ = fs::remove_file(path.with_extension("json"));
            let _ = fs::remove_file(path);
        }
    }
    Ok(counts)
}

fn open(file: &Path) -> std::io::Result<File> {
    let mut options = OpenOptions::new();
    options.write(true).create(true).mode(0o600).open(file)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_running_desktops_count() {
        let folder = std::env::temp_dir().join(format!("fae-limits-{}", std::process::id()));
        let count = |account: &str| {
            let mut found = None;
            let taken = take(&folder, account, |counts| {
                found = Some((counts.on_computer, counts.own));
                Ok(())
            });
            (taken.unwrap(), found.unwrap())
        };
        let (first, counts) = count("jdf");
        assert_eq!(counts, (0, 0));
        let known = Known {
            display: 3,
            name: String::new(),
            owner: "jdf".into(),
            account: "jdf".into(),
            program: "Xfce Session".into(),
            pool: String::new(),
            since: 5,
            open: Value::Null,
            people: Value::Null,
            used: None,
        };
        first.describe(&known);
        assert_eq!(all(&folder), [known]);
        let (_second, counts) = count("zo\u{eb}");
        assert_eq!(counts, (1, 0));
        let (_third, counts) = count("jdf");
        assert_eq!(counts, (2, 1));
        // What a crash leaves behind.
        fs::write(folder.join("desktops/0.desktop"), "jdf").unwrap();
        drop(first);
        assert_eq!(all(&folder), []);
        assert!(take(&folder, "jdf", |_| Err("no".into())).is_err());
        assert_eq!(count("jdf").1, (2, 1));

        // Two at once can't both have the last place.
        let folder = folder.join("last");
        let took = |_| {
            let last = |counts: Counts| {
                if counts.on_computer < 1 {
                    Ok(())
                } else {
                    Err("full".into())
                }
            };
            take(&folder, "jdf", last)
        };
        let results: Vec<_> = std::thread::scope(|scope| {
            let threads: Vec<_> = (0..8).map(|i| scope.spawn(move || took(i))).collect();
            threads.into_iter().map(|t| t.join().unwrap()).collect()
        });
        assert_eq!(results.iter().filter(|result| result.is_ok()).count(), 1);
        drop(results);
        fs::remove_dir_all(folder.parent().unwrap()).unwrap();
    }
}
