//! What each desktop writes down about itself, so other `fae` commands can find it.
//!
//! Each desktop has a folder in the person's home, because `/tmp` and `/run` can be
//! cleaned up while it runs. A desktop locks a file there for as long as it runs. The
//! system lets go of the lock when the process ends, however it ends.

use super::{Desktop, system};
use std::fmt::Display;
use std::fs::{self, File, OpenOptions, TryLockError};
use std::path::PathBuf;

/// A folder for one desktop, or for a name in use.
#[derive(Clone)]
pub struct Record {
    pub folder: PathBuf,
}

/// Holds a display number or a name for as long as it exists.
pub struct Claim(#[expect(dead_code, reason = "dropping it unlocks it")] File);

impl Record {
    pub fn new(display_or_name: impl Display) -> Result<Self, String> {
        let folder = folder()?.join(display_or_name.to_string());
        Ok(Self { folder })
    }

    /// Takes this number or name, unless another of this person's desktops has it.
    pub fn claim(&self) -> Result<Option<Claim>, String> {
        let problem = |reason| format!("Can't write in {}: {reason}", self.folder.display());
        system::make_private_folder(&self.folder).map_err(problem)?;
        let lock = writable().open(self.folder.join("lock")).map_err(problem)?;
        match lock.try_lock() {
            Ok(()) => {
                // What is left from the last one would mislead whoever looks.
                let _ = fs::remove_file(self.folder.join("desktop.json"));
                Ok(Some(Claim(lock)))
            }
            Err(TryLockError::WouldBlock) => Ok(None),
            Err(TryLockError::Error(reason)) => Err(problem(reason)),
        }
    }

    pub fn is_running(&self) -> bool {
        File::open(self.folder.join("lock")).is_ok_and(|lock| {
            // A shared lock, so that two commands looking at once don't mislead each other.
            matches!(lock.try_lock_shared(), Err(TryLockError::WouldBlock))
        })
    }

    /// Creates a file that only this person can read, replacing any older one.
    pub fn create(&self, name: &str) -> Result<File, String> {
        let path = self.folder.join(name);
        writable()
            .truncate(true)
            .open(&path)
            .map_err(|reason| format!("Can't write {}: {reason}", path.display()))
    }

    pub fn save(&self, desktop: &Desktop) -> Result<(), String> {
        let file = self.create("desktop.json")?;
        serde_json::to_writer(file, desktop).map_err(|reason| reason.to_string())
    }

    fn load(&self) -> Option<Desktop> {
        let text = fs::read(self.folder.join("desktop.json")).ok()?;
        serde_json::from_slice(&text).ok()
    }
}

/// Takes this number, or fails if another of this person's desktops has it.
pub fn take(display: u32) -> Result<(Record, Claim), String> {
    let record = Record::new(display)?;
    let claim = record.claim()?;
    let claim = claim.ok_or_else(|| format!("Fae already has desktop :{display}"))?;
    Ok((record, claim))
}

fn writable() -> OpenOptions {
    let mut options = system::private_file();
    options.write(true).create(true);
    options
}

pub fn running() -> Result<Vec<Desktop>, String> {
    // No folder means that no desktop has run here.
    let Ok(folders) = fs::read_dir(folder()?) else {
        return Ok(Vec::new());
    };
    let mut desktops: Vec<Desktop> = folders
        .flatten()
        .map(|entry| Record {
            folder: entry.path(),
        })
        .filter(Record::is_running)
        .filter_map(|record| record.load())
        .collect();
    desktops.sort_by_key(|desktop| desktop.display);
    Ok(desktops)
}

/// The folder for this computer. Several computers can share one home.
pub fn folder() -> Result<PathBuf, String> {
    let absolute = |name| {
        let path = std::env::var_os(name).map(PathBuf::from);
        path.filter(|path| path.is_absolute())
    };
    let state = absolute("XDG_STATE_HOME")
        .or_else(|| Some(absolute("HOME")?.join(".local/state")))
        .ok_or("$HOME is not set, so Fae has nowhere to keep track of desktops")?;
    Ok(state.join("fae").join(system::computer()))
}
