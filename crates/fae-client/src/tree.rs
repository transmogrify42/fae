//! What there is in a folder that someone uploads.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

pub struct Item {
    pub here: PathBuf,
    pub what: What,
}

pub enum What {
    /// And its size.
    File(u64),
    Folder(Vec<Item>),
    /// And why.
    LeftOut(&'static str),
}

pub const UNREADABLE: &str = "This file can't be read. It may have been moved or changed";
const UNREADABLE_FOLDER: &str = "This folder can't be read";
const LINK: &str = "Links to folders can't be uploaded";
pub const SPECIAL: &str = "Only files and folders can be uploaded";

impl Item {
    /// Links are what they lead to. This doesn't look into a folder.
    pub fn new(here: PathBuf) -> Self {
        let what = match fs::metadata(&here) {
            Ok(about) if about.is_file() => What::File(about.len()),
            Ok(about) if about.is_dir() => What::Folder(Vec::new()),
            // Whoever opens a pipe waits for its other end.
            Ok(_) => What::LeftOut(SPECIAL),
            Err(_) => What::LeftOut(UNREADABLE),
        };
        Self { here, what }
    }
}

/// Everything in a folder and in those inside of it. It can end before that if nobody wants it
/// any more.
pub fn read(folder: &Path, is_wanted: &dyn Fn() -> bool) -> What {
    let read = || -> io::Result<_> {
        let mut items = Vec::new();
        for entry in fs::read_dir(folder)? {
            if !is_wanted() {
                break;
            }
            let entry = entry?;
            let mut item = Item::new(entry.path());
            if let What::Folder(_) = item.what {
                item.what = if entry.file_type()?.is_symlink() {
                    // It could lead back to where it is.
                    What::LeftOut(LINK)
                } else {
                    self::read(&item.here, is_wanted)
                };
            }
            items.push(item);
        }
        Ok(items)
    };
    read().map_or(What::LeftOut(UNREADABLE_FOLDER), What::Folder)
}

/// How many there are with those inside of them, and their size.
pub fn sum(items: &[Item]) -> (usize, u64) {
    items.iter().fold((0, 0), |(count, size), item| {
        let (inside, bytes) = match &item.what {
            What::File(size) => (0, *size),
            What::Folder(items) => sum(items),
            What::LeftOut(_) => (0, 0),
        };
        (count + 1 + inside, size + bytes)
    })
}
