//! Keeps a history in files. Each clipping has its own, which appear whole or not at all, so that several
//! desktops of one person can write at once.
//!
//! The key is in another folder, so that a copy of the history alone says nothing. It belongs to the
//! account, and not to a password or a certificate, so changing those loses nothing. But whoever can
//! read all files of the account, such as this computer's administrator, can open the history. If
//! that is too much, the history can be sealed: then only its owner has the key, and this keeps what
//! it can't read.

use crate::face::{Face, Things, body};
use crate::sealing::{Key, KeyBytes};
use fae_protocol::{Clipping, Holder, Kind, Piece, Settings, Source, Target};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::fs::{self, File, OpenOptions};
use std::io::{self, ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// How many clippings there are at most, and how many bytes they have together.
const MOST: usize = 1000;
const MOST_BYTES: u64 = 512 << 20;

/// What is left of something that didn't get ready goes after this long.
const ABANDONED: Duration = Duration::from_hours(24);

const DAY: u64 = 24 * 60 * 60 * 1000;

/// The groups that someone can have, and the devices that open a sealed history or ask for that.
const MOST_GROUPS: usize = 100;
const MOST_HOLDERS: usize = 32;

const CHANGED: &str = "The history has changed on another device. Open it again";
const FULL: &str = "The clipboard history is full. Delete some cards first";

/// What the file about the history has.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct About {
    settings: Settings,
    /// The folder where the clippings are. Its key has the same name.
    cards: String,
    /// Those who can open it if it is sealed, or ask for that.
    holders: Vec<Holder>,
}

impl Default for About {
    fn default() -> Self {
        Self {
            settings: Settings::default(),
            // The same for all desktops, so that two that start at once don't make two.
            cards: "cards".into(),
            holders: Vec::new(),
        }
    }
}

/// Something that was copied, or pasted from someone's own computer.
pub struct Collected {
    pub things: Things,
    pub source: Source,
    /// From `small_icon`, or nothing.
    pub icon: Vec<u8>,
    pub display: u32,
    pub name: String,
}

impl Collected {
    /// Its card, and the id of its icon if it has one. `before` finds the face of one that is there.
    pub fn clipping(
        &self,
        key: &Key,
        mut before: impl FnMut(&str) -> Option<Face>,
    ) -> (Clipping, Face) {
        let mut id = key.id(&self.things);
        let mut old = before(&id);
        // Someone has changed that one, so it is something else now.
        while old.as_ref().is_some_and(|old| old.is_edited) {
            id = key.id(&[(Kind::Text, id.into_bytes())]);
            old = before(&id);
        }
        let mut face = Face::new(&self.things, self.source.clone());
        // The same as before stays in its groups.
        face.groups = old.unwrap_or_default().groups;
        let icon = [(Kind::Image, self.icon.clone())];
        let clipping = Clipping {
            id,
            at: now(),
            kinds: self.things.iter().map(|(kind, _)| *kind).collect(),
            is_kept: !face.groups.is_empty(),
            icon: if self.icon.is_empty() {
                String::new()
            } else {
                key.id(&icon)
            },
            display: self.display,
            name: self.name.clone(),
            ..Clipping::default()
        };
        (clipping, face)
    }
}

pub struct Shelf {
    folder: PathBuf,
    keys: PathBuf,
    /// The one that takes the place of this one soon, and what this one's cards are called.
    next: Option<(String, About)>,
}

impl Shelf {
    /// `folder` and `keys` are only for this person's history.
    pub fn new(folder: PathBuf, keys: PathBuf) -> Self {
        Self {
            folder,
            keys,
            next: None,
        }
    }

    fn about(&self) -> About {
        let about = fs::read(self.folder.join("history.json")).ok();
        let about = about.and_then(|about| serde_json::from_slice(&about).ok());
        about.unwrap_or_default()
    }

    /// Another one whenever something has changed, whoever did that. Files appear by getting another
    /// name, and folders remember when that last happened.
    pub fn stamp(&self) -> [Option<SystemTime>; 2] {
        let changed = |folder: &Path| fs::metadata(folder).and_then(|about| about.modified()).ok();
        [
            changed(&self.folder),
            changed(&self.folder.join(self.about().cards)),
        ]
    }

    pub fn settings(&self) -> Settings {
        self.about().settings
    }

    pub fn holders(&self) -> Vec<Holder> {
        self.about().holders
    }

    /// Only one program changes files while it has this.
    fn lock(&self) -> Result<File, String> {
        make_folder(&self.folder)?;
        let lock = private().create(true).open(self.folder.join("lock"));
        let lock = lock.map_err(|reason| wrong(&self.folder, &reason))?;
        lock.lock().map_err(|reason| wrong(&self.folder, &reason))?;
        Ok(lock)
    }

    /// Changes what the file about the history has.
    fn change(&self, change: impl FnOnce(&mut About)) -> Result<(), String> {
        let _lock = self.lock()?;
        let mut about = self.about();
        change(&mut about);
        let text = serde_json::to_vec(&about).expect("it only has plain data");
        write(&self.folder.join("history.json"), &text)
    }

    pub fn set(&self, is_on: bool, days: u32) -> Result<(), String> {
        self.change(|about| {
            about.settings.is_on = is_on;
            about.settings.days = days.max(1);
        })?;
        self.tidy();
        Ok(())
    }

    /// Lets someone open a sealed history, or no longer. One that asks doesn't replace one that can.
    pub fn hold(&self, holder: Holder, only_asks: bool) -> Result<(), String> {
        let is_removed = holder.wrapped.is_empty() && !only_asks;
        self.change(|about| {
            // It isn't sealed any more, and nobody needs that.
            if !about.settings.is_sealed {
                return;
            }
            let known = about.holders.iter().position(|one| one.id == holder.id);
            match known {
                Some(_) if only_asks => {}
                Some(at) if is_removed => drop(about.holders.remove(at)),
                Some(at) => about.holders[at] = holder,
                None if is_removed || about.holders.len() >= MOST_HOLDERS => {}
                None => about.holders.push(holder),
            }
        })
    }

    fn cards(&self, target: Target) -> Result<About, String> {
        if target == Target::Next {
            let next = self.next.as_ref().map(|(_, next)| next.clone());
            return next.ok_or_else(|| "Nothing has begun".into());
        }
        let about = self.about();
        if about.settings.is_sealed == (target == Target::Sealed) {
            Ok(about)
        } else {
            Err(CHANGED.into())
        }
    }

    /// None for a sealed history.
    fn key(&self, about: &About) -> Result<Option<Key>, String> {
        if about.settings.is_sealed {
            return Ok(None);
        }
        let file = self.keys.join(&about.cards);
        let read = || {
            let key = fs::read(&file)?;
            KeyBytes::try_from(key).map_err(|_| io::Error::from(ErrorKind::InvalidData))
        };
        match read() {
            Ok(key) => return Ok(Some(Key::new(&key))),
            Err(reason) if reason.kind() == ErrorKind::NotFound => {}
            Err(reason) => return Err(wrong(&file, &reason)),
        }
        make_folder(&self.keys)?;
        let new = with_ending(&file, &format!("{}.new", fresh()?));
        write_new(&new, &Key::make()?)?;
        // Another desktop can have been quicker, and then its key counts.
        let _ = fs::hard_link(&new, &file);
        let _ = fs::remove_file(&new);
        let key = read().map_err(|reason| wrong(&file, &reason))?;
        Ok(Some(Key::new(&key)))
    }

    /// Starts an empty history that takes the place of this one after `turn`.
    pub fn begin(&mut self, is_sealed: bool, holders: Vec<Holder>) -> Result<(), String> {
        let about = self.about();
        let next = About {
            settings: Settings {
                is_sealed,
                ..about.settings
            },
            cards: format!("cards-{}", fresh()?),
            holders,
        };
        self.next = Some((about.cards, next));
        Ok(())
    }

    /// The old history goes away, and its key.
    pub fn turn(&mut self) -> Result<(), String> {
        let (old, next) = self.next.take().ok_or("Nothing has begun")?;
        make_folder(&self.folder.join(&next.cards))?;
        let mut is_same = true;
        self.change(|about| {
            is_same = about.cards == old;
            if is_same {
                next.clone_into(about);
            }
        })?;
        if !is_same {
            return Err(CHANGED.into());
        }
        let _ = fs::remove_file(self.keys.join(&old));
        let _ = fs::remove_dir_all(self.folder.join(&old));
        Ok(())
    }

    /// Reads a file, and opens it if this has the key. None if it is gone or damaged.
    pub fn read(&self, piece: Piece, id: &str) -> Option<Vec<u8>> {
        let about = self.about();
        let file = self.file(&about, piece, id)?;
        let mut data = fs::read(file).ok()?;
        if piece == Piece::Face {
            data = split(&data)?.1.to_vec();
        }
        match self.key(&about).ok()? {
            Some(key) => key.open(piece, id, &data),
            None => Some(data),
        }
    }

    /// Writes an icon or a group.
    pub fn put(&self, target: Target, piece: Piece, id: &str, data: &[u8]) -> Result<(), String> {
        let _lock = self.lock()?;
        let about = self.cards(target)?;
        let file = self.file(&about, piece, id).ok_or("This isn't an id")?;
        if piece == Piece::Group && !file.exists() && self.groups().len() >= MOST_GROUPS {
            return Err("There are too many groups".into());
        }
        make_folder(&self.folder.join(&about.cards))?;
        write(&file, &self.sealed(&about, piece, id, data)?)
    }

    fn sealed(
        &self,
        about: &About,
        piece: Piece,
        id: &str,
        data: &[u8],
    ) -> Result<Vec<u8>, String> {
        match self.key(about)? {
            Some(key) => key.seal(piece, id, data),
            None => Ok(data.to_vec()),
        }
    }

    /// Without a body, the one that is there stays.
    pub fn save(
        &self,
        target: Target,
        clipping: &Clipping,
        face: &[u8],
        body: Option<&[u8]>,
    ) -> Result<(), String> {
        let _lock = self.lock()?;
        let about = self.cards(target)?;
        let id = &clipping.id;
        let file = |piece| self.file(&about, piece, id).ok_or("This isn't an id");
        make_folder(&self.folder.join(&about.cards))?;
        if let Some(body) = body {
            write(
                &file(Piece::Body)?,
                &self.sealed(&about, Piece::Body, id, body)?,
            )?;
        } else if !file(Piece::Body)?.exists() {
            return Err("This card is gone".into());
        }
        let size = fs::metadata(file(Piece::Body)?).map_or(0, |about| about.len());
        let clipping = Clipping {
            changed: now().max(clipping.changed + 1),
            bytes: size,
            ..clipping.clone()
        };
        let mut data = serde_json::to_vec(&clipping).expect("it only has plain data");
        data.push(b'\n');
        data.extend(self.sealed(&about, Piece::Face, id, face)?);
        write(&file(Piece::Face)?, &data)?;
        if target != Target::Next {
            self.tidy_all();
            if !file(Piece::Face)?.exists() {
                return Err(FULL.into());
            }
        }
        Ok(())
    }

    /// Puts something at the top. Returns false if the history is off or sealed.
    pub fn collect(&self, what: Collected) -> Result<bool, String> {
        let about = self.about();
        let Some(key) = self.key(&about)?.filter(|_| about.settings.is_on) else {
            return Ok(false);
        };
        let before = |id: &str| serde_json::from_slice(&self.read(Piece::Face, id)?).ok();
        let (clipping, face) = what.clipping(&key, before);
        let icon = &clipping.icon;
        if !icon.is_empty() && self.read(Piece::Icon, icon).is_none() {
            self.put(Target::Open, Piece::Icon, icon, &what.icon)?;
        }
        let face = serde_json::to_vec(&face).expect("it only has plain data");
        self.save(Target::Open, &clipping, &face, Some(&body(&what.things)))?;
        Ok(true)
    }

    pub fn find(&self, id: &str) -> Option<Clipping> {
        let data = fs::read(self.file(&self.about(), Piece::Face, id)?).ok()?;
        serde_json::from_slice(split(&data)?.0).ok()
    }

    pub fn delete(&self, ids: &[String]) {
        let about = self.about();
        for id in ids {
            for piece in [Piece::Face, Piece::Body] {
                if let Some(file) = self.file(&about, piece, id) {
                    let _ = fs::remove_file(file);
                }
            }
        }
    }

    /// What is in it isn't in it any more, but the client says so.
    pub fn delete_group(&self, id: &str) {
        if let Some(file) = self.file(&self.about(), Piece::Group, id) {
            let _ = fs::remove_file(file);
        }
    }

    pub fn clear(&self) -> Result<(), String> {
        let _lock = self.lock()?;
        let ids = self.all().into_iter().filter_map(|(id, clipping)| {
            let is_kept = clipping.is_some_and(|clipping| clipping.is_kept);
            (!is_kept).then_some(id)
        });
        self.delete(&ids.collect::<Vec<_>>());
        self.remove_unused(Duration::ZERO);
        Ok(())
    }

    /// The latest first. Those that are too old, and damaged files, are left out.
    pub fn list(&self) -> Vec<Clipping> {
        let days = u64::from(self.settings().days);
        let oldest = now().saturating_sub(DAY * days);
        let all = self.all().into_iter();
        let mut all: Vec<_> = all.filter_map(|(_, clipping)| clipping).collect();
        all.retain(|clipping| clipping.is_kept || clipping.at >= oldest);
        all.sort_by(|one, other| (other.at, &other.id).cmp(&(one.at, &one.id)));
        all
    }

    /// Nothing comes with an id if its file is damaged.
    fn all(&self) -> Vec<(String, Option<Clipping>)> {
        let files = self.files(&self.about(), Piece::Face).into_iter();
        let read = |(id, file): (String, PathBuf)| {
            let data = fs::read(file).ok()?;
            let clipping = split(&data).and_then(|(about, _)| serde_json::from_slice(about).ok());
            let clipping = clipping.filter(|clipping: &Clipping| clipping.id == id);
            Some((id, clipping))
        };
        files.filter_map(read).collect()
    }

    pub fn groups(&self) -> Vec<String> {
        let files = self.files(&self.about(), Piece::Group);
        files.into_iter().map(|(id, _)| id).collect()
    }

    /// Removes what is too old, and the oldest if there is too much. What is in a group stays.
    pub fn tidy(&self) {
        if self.folder.exists()
            && let Ok(_lock) = self.lock()
        {
            self.tidy_all();
        }
    }

    /// For those who have the lock.
    fn tidy_all(&self) {
        let all = self.list();
        let (mut count, mut bytes) = (0, 0);
        let mut stays: HashSet<&str> = HashSet::new();
        let (kept, rest): (Vec<_>, Vec<_>) = all.iter().partition(|clipping| clipping.is_kept);
        for clipping in kept.into_iter().chain(rest) {
            count += 1;
            bytes += clipping.bytes;
            if !clipping.is_kept && (count > MOST || bytes > MOST_BYTES) {
                break;
            }
            stays.insert(&clipping.id);
        }
        let gone = self.all().into_iter().map(|(id, _)| id);
        let gone: Vec<_> = gone.filter(|id| !stays.contains(&id[..])).collect();
        self.delete(&gone);
        self.remove_unused(ABANDONED);
    }

    /// Files that belong to nothing, if they are older than this. Another desktop can be writing.
    fn remove_unused(&self, age: Duration) {
        let about = self.about();
        let all = self.list();
        let used: HashSet<&str> = (all.iter())
            .flat_map(|clipping| [&clipping.id[..], &clipping.icon[..]])
            .collect();
        let is_old = |file: &Path| {
            let changed = fs::metadata(file).and_then(|about| about.modified()).ok();
            changed.is_some_and(|changed| changed.elapsed().is_ok_and(|elapsed| elapsed >= age))
        };
        for piece in [Piece::Body, Piece::Icon] {
            for (id, file) in self.files(&about, piece) {
                if !used.contains(&id[..]) && is_old(&file) {
                    let _ = fs::remove_file(file);
                }
            }
        }
        // Those that never took the place of another, and files that nobody finished.
        let in_folder = |folder: &Path| {
            let files = fs::read_dir(folder).into_iter().flatten().flatten();
            files.map(|entry| entry.path()).collect::<Vec<_>>()
        };
        for file in in_folder(&self.folder.join(&about.cards)) {
            if file.extension().is_some_and(|ending| ending == "new") && is_old(&file) {
                let _ = fs::remove_file(file);
            }
        }
        for path in in_folder(&self.folder)
            .into_iter()
            .chain(in_folder(&self.keys))
        {
            let name = path.file_name().and_then(|name| name.to_str());
            let is_other =
                name.is_some_and(|name| name.starts_with("cards") && name != about.cards);
            if is_other && is_old(&path) && age > Duration::ZERO {
                let _ = fs::remove_dir_all(&path).or_else(|_| fs::remove_file(&path));
            }
        }
    }

    /// Their ids, and where they are.
    fn files(&self, about: &About, piece: Piece) -> Vec<(String, PathBuf)> {
        let files = fs::read_dir(self.folder.join(&about.cards));
        let files = files.into_iter().flatten().flatten();
        let own = files.filter_map(|entry| {
            let path = entry.path();
            let id = path.file_stem()?.to_str()?.to_owned();
            (path.extension()? == ending(piece) && is_id(&id)).then_some((id, path))
        });
        own.collect()
    }

    /// None if this isn't an id.
    fn file(&self, about: &About, piece: Piece, id: &str) -> Option<PathBuf> {
        let file = format!("{id}.{}", ending(piece));
        is_id(id).then(|| self.folder.join(&about.cards).join(file))
    }
}

fn ending(piece: Piece) -> &'static str {
    match piece {
        Piece::Face => "card",
        Piece::Body => "body",
        Piece::Icon => "icon",
        Piece::Group => "group",
    }
}

/// Clients choose these, and they are a part of a path.
fn is_id(id: &str) -> bool {
    (8..=64).contains(&id.len()) && id.bytes().all(|letter| letter.is_ascii_hexdigit())
}

/// What the desktop knows about a clipping, and its face.
fn split(data: &[u8]) -> Option<(&[u8], &[u8])> {
    let end = data.iter().position(|byte| *byte == b'\n')?;
    Some((&data[..end], &data[end + 1..]))
}

/// Something that nobody else has.
fn fresh() -> Result<String, String> {
    let random = Key::make()?;
    Ok(random[..8]
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect())
}

/// In milliseconds since 1970.
/// In milliseconds since 1970.
pub fn now() -> u64 {
    let since = SystemTime::now().duration_since(UNIX_EPOCH);
    since.unwrap_or_default().as_millis() as u64
}

fn wrong(path: &Path, reason: &io::Error) -> String {
    format!("Can't use {}: {reason}", path.display())
}

/// Only its owner can open these.
fn private() -> OpenOptions {
    let mut options = OpenOptions::new();
    options.write(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options
}

fn make_folder(folder: &Path) -> Result<(), String> {
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder
        .create(folder)
        .map_err(|reason| wrong(folder, &reason))
}

fn with_ending(file: &Path, ending: &str) -> PathBuf {
    let mut name = file.as_os_str().to_owned();
    name.push(".");
    name.push(ending);
    name.into()
}

fn write_new(file: &Path, data: &[u8]) -> Result<(), String> {
    let write = || -> io::Result<()> {
        let mut to: File = private().create_new(true).open(file)?;
        to.write_all(data)?;
        // Otherwise it could have its name and nothing in it after a crash.
        to.sync_data()
    };
    write().map_err(|reason| {
        let _ = fs::remove_file(file);
        wrong(file, &reason)
    })
}

/// Whoever reads it sees the old one or the new one, and never a part.
fn write(file: &Path, data: &[u8]) -> Result<(), String> {
    let new = with_ending(file, &format!("{}.new", fresh()?));
    write_new(&new, data)?;
    fs::rename(&new, file).map_err(|reason| {
        let _ = fs::remove_file(&new);
        wrong(file, &reason)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Place(PathBuf);

    impl Place {
        fn new(name: &str) -> Self {
            let folder = format!("fae-clippings-{name}-{}", std::process::id());
            Self(std::env::temp_dir().join(folder))
        }

        fn shelf(&self) -> Shelf {
            Shelf::new(self.0.join("history"), self.0.join("keys"))
        }

        /// Whether any file has this in it.
        fn has(&self, text: &str) -> bool {
            let mut folders = vec![self.0.clone()];
            while let Some(folder) = folders.pop() {
                for entry in fs::read_dir(folder).unwrap().flatten() {
                    if entry.path().is_dir() {
                        folders.push(entry.path());
                    } else {
                        let data = fs::read(entry.path()).unwrap();
                        if data.windows(text.len()).any(|part| part == text.as_bytes()) {
                            return true;
                        }
                    }
                }
            }
            false
        }
    }

    impl Drop for Place {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn text(text: &str) -> Collected {
        Collected {
            things: vec![(Kind::Text, text.into())],
            source: Source::default(),
            icon: Vec::new(),
            display: 1,
            name: "wing".into(),
        }
    }

    fn texts(shelf: &Shelf) -> Vec<String> {
        let face = |clipping: Clipping| {
            let face = shelf.read(Piece::Face, &clipping.id)?;
            Some(serde_json::from_slice::<Face>(&face).ok()?.text)
        };
        shelf.list().into_iter().filter_map(face).collect()
    }

    fn pause() {
        std::thread::sleep(Duration::from_millis(3));
    }

    #[test]
    fn what_is_copied_again_is_there_once_and_nobody_can_read_it() {
        let place = Place::new("again");
        let shelf = place.shelf();
        for what in ["a secret plan", "second", "a secret plan"] {
            assert!(shelf.collect(text(what)).unwrap());
            pause();
        }
        // Another desktop sees the same.
        assert_eq!(texts(&place.shelf()), ["a secret plan", "second"]);
        assert!(!place.has("secret plan") && !place.has("second"));
        let [first, _] = &shelf.list()[..] else {
            panic!()
        };
        assert_eq!(
            shelf.read(Piece::Body, &first.id).unwrap(),
            b"a secret plan"
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode(&place.0.join("keys")), 0o700);
            assert_eq!(mode(&place.0.join("keys/cards")), 0o600);
        }
        shelf.set(false, 30).unwrap();
        assert!(!shelf.collect(text("third")).unwrap());
        assert_eq!(shelf.list().len(), 2);
    }

    #[test]
    fn groups_stay_and_damaged_files_do_no_harm() {
        let place = Place::new("groups");
        let shelf = place.shelf();
        for what in ["one", "two", "three"] {
            shelf.collect(text(what)).unwrap();
            pause();
        }
        let all = shelf.list();
        let mut kept = all[1].clone();
        let mut face: Face =
            serde_json::from_slice(&shelf.read(Piece::Face, &kept.id).unwrap()).unwrap();
        face.groups.push("abcdef01".into());
        // From long ago.
        (kept.is_kept, kept.at) = (true, 5);
        let face = serde_json::to_vec(&face).unwrap();
        shelf.save(Target::Open, &kept, &face, None).unwrap();
        shelf
            .put(Target::Open, Piece::Group, "abcdef01", b"Plans")
            .unwrap();
        assert_eq!(texts(&shelf), ["three", "one", "two"]);
        assert_eq!(shelf.read(Piece::Group, "abcdef01").unwrap(), b"Plans");

        let file = place.0.join(format!("history/cards/{}.card", all[0].id));
        fs::write(&file, b"nothing good").unwrap();
        assert_eq!(texts(&shelf), ["one", "two"]);
        shelf.clear().unwrap();
        assert_eq!(texts(&shelf), ["two"]);
        assert!(!file.exists());
        // It stays in its group when someone copies it again.
        shelf.collect(text("two")).unwrap();
        assert!(shelf.list()[0].is_kept);
        assert!(
            shelf
                .put(Target::Open, Piece::Group, "../../etc", b"")
                .is_err()
        );
        let gone = Clipping {
            id: "0123456789".into(),
            ..Clipping::default()
        };
        assert!(shelf.save(Target::Open, &gone, b"", None).is_err());
    }

    #[test]
    fn the_oldest_make_room() {
        let place = Place::new("room");
        let shelf = place.shelf();
        for number in 0..5_u32 {
            let large = vec![number as u8; 120 << 20];
            let clipping = Clipping {
                id: format!("{number:08x}"),
                at: now(),
                bytes: large.len() as u64,
                is_kept: number == 0,
                ..Clipping::default()
            };
            shelf
                .save(Target::Open, &clipping, b"face", Some(&large))
                .unwrap();
            pause();
        }
        let ids: Vec<_> = shelf
            .list()
            .into_iter()
            .map(|clipping| clipping.id)
            .collect();
        assert_eq!(ids, ["00000004", "00000003", "00000002", "00000000"]);
        assert_eq!(shelf.files(&shelf.about(), Piece::Body).len(), 4);
    }

    #[test]
    fn a_sealed_one_takes_its_place_and_the_key_goes() {
        let place = Place::new("sealed");
        let mut shelf = place.shelf();
        let empty = shelf.stamp();
        shelf.collect(text("open")).unwrap();
        assert_ne!(shelf.stamp(), empty);
        assert_eq!(shelf.stamp(), place.shelf().stamp());
        let old = shelf.list().remove(0);
        let holder = Holder {
            id: "me".into(),
            wrapped: "key".into(),
            ..Holder::default()
        };
        shelf.begin(true, vec![holder]).unwrap();
        shelf
            .save(Target::Next, &old, b"sealed face", Some(b"sealed body"))
            .unwrap();
        assert_eq!(texts(&shelf), ["open"]);
        shelf.turn().unwrap();
        assert!(!place.0.join("keys/cards").exists());
        assert!(!place.0.join("history/cards").exists());
        // Another desktop hears of it.
        let other = place.shelf();
        assert!(other.save(Target::Open, &old, b"plain", None).is_err());
        assert!(other.settings().is_sealed && !other.collect(text("no")).unwrap());
        assert_eq!(other.read(Piece::Body, &old.id).unwrap(), b"sealed body");
        let asks = |id: &str| Holder {
            id: id.into(),
            ..Holder::default()
        };
        other.hold(asks("me"), true).unwrap();
        other.hold(asks("you"), true).unwrap();
        assert_eq!(other.holders().len(), 2);
        assert_eq!(other.holders()[0].wrapped, "key");
        other.hold(asks("you"), false).unwrap();
        assert_eq!(other.holders().len(), 1);
    }

    #[test]
    fn two_desktops_can_start_at_once() {
        let place = Place::new("twice");
        std::thread::scope(|threads| {
            for number in 0..8 {
                let shelf = place.shelf();
                threads.spawn(move || shelf.collect(text(&format!("number {number}"))).unwrap());
            }
        });
        assert_eq!(texts(&place.shelf()).len(), 8);
    }
}
