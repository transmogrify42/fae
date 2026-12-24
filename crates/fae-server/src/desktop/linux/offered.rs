//! What tells programs in the desktop which devices there are: a folder with a file for each. Fae's
//! library in those programs looks there.

use fae_devices::{FIRST, MOST};
use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};

/// Devices of one kind, by the numbers in their names. `K` says which device it is, and `V` is what
/// Fae needs for it.
pub struct Offered<K, V> {
    folder: PathBuf,
    /// In front of the number.
    name: &'static str,
    all: BTreeMap<u16, (K, V)>,
}

impl<K: PartialEq, V> Offered<K, V> {
    pub fn new(folder: PathBuf, name: &'static str) -> io::Result<Self> {
        // Some could be left from the last desktop with this number.
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir(&folder)?;
        let all = BTreeMap::new();
        Ok(Self { folder, name, all })
    }

    pub fn get(&self, number: u32) -> Option<&(K, V)> {
        self.all.get(&u16::try_from(number).ok()?)
    }

    /// Changes them to these. Those that stay keep their numbers. `make` gets the number, and
    /// also returns what the file says.
    pub fn update(
        &mut self,
        mut now: Vec<K>,
        mut make: impl FnMut(&K, u16) -> io::Result<(V, String)>,
    ) {
        let (folder, name) = (&self.folder, self.name);
        let file = |number: u16| folder.join(format!("{name}{number}"));
        self.all.retain(|number, (key, _)| {
            let place = now.iter().position(|one| one == key);
            match place {
                Some(place) => drop(now.swap_remove(place)),
                // It is gone already if someone else has removed it.
                None => drop(std::fs::remove_file(file(*number))),
            }
            place.is_some()
        });
        for key in now {
            let mut free = FIRST..FIRST + MOST;
            let Some(number) = free.find(|number| !self.all.contains_key(number)) else {
                return;
            };
            let made = make(&key, number).and_then(|(value, about)| {
                write(folder, &file(number), &about)?;
                Ok(value)
            });
            match made {
                Ok(value) => drop(self.all.insert(number, (key, value))),
                Err(reason) => log!("Programs can't use {name}{number}: {reason}"),
            }
        }
    }
}

/// Programs see the file when it is complete.
fn write(folder: &Path, file: &Path, about: &str) -> io::Result<()> {
    let new = folder.with_extension("new");
    std::fs::write(&new, about)?;
    std::fs::rename(new, file)
}
