//! Keeps what has arrived of files that people upload, so that they can go on after a pause or on
//! a new connection. All of it goes away with the desktop.

use super::viewers::Whose;
use fae_protocol::link::Secret;
use fae_protocol::saving::Unfinished;
use std::collections::HashMap;
use std::io::{self, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// How long to wait for someone to go on.
const PATIENCE: Duration = Duration::from_hours(24);

/// How many files of one person wait at most. Each one is open.
const MOST: usize = 64;

/// The files on their way to one desktop, by the key that only those who upload them know.
#[derive(Default)]
pub struct Uploads(Mutex<HashMap<Secret, Kept>>);

struct Kept {
    whose: Whose,
    slot: Arc<Slot>,
    /// When it was last on its way.
    at: Instant,
}

/// Where a file is while it arrives. After a connection is lost, the old one can still write to it
/// when the new one takes over.
#[derive(Default)]
struct Slot(Mutex<State>);

#[derive(Default)]
enum State {
    #[default]
    Empty,
    /// Whoever has this turn adds to it.
    Filling(u64, Upload),
    /// Nobody wants it.
    Over,
}

/// Part of a file.
pub struct Upload {
    pub about: About,
    pub unfinished: Unfinished,
    pub bytes: u64,
}

/// Which file it is. If any of this differs, it is another one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct About {
    pub folder: PathBuf,
    pub name: String,
    pub size: u64,
    pub changed: u64,
}

/// The way to one file. If this is dropped, the file stays, unless it has no key.
#[derive(Clone)]
pub struct Place {
    uploads: Arc<Uploads>,
    key: Option<Secret>,
    slot: Arc<Slot>,
}

impl Uploads {
    /// The place of the file with this key, or a new one. Someone else's key is as good as none.
    pub fn open(self: &Arc<Self>, key: &[u8], whose: Option<Whose>) -> Place {
        let mut place = Place {
            uploads: Arc::clone(self),
            key: None,
            slot: Arc::default(),
        };
        let (Ok(key), Some(whose)) = (Secret::try_from(key), whose) else {
            return place;
        };
        let mut list = self.list();
        if let Some(kept) = list.get_mut(&key) {
            if kept.whose.is_same(&whose) {
                (kept.whose, kept.at) = (whose, Instant::now());
                (place.key, place.slot) = (Some(key), Arc::clone(&kept.slot));
            }
            return place;
        }
        let own = list.iter().filter(|(_, kept)| kept.whose.is_same(&whose));
        if own.clone().count() >= MOST {
            let waiting = own.filter(|(_, kept)| !kept.is_going());
            let Some(oldest) = waiting.min_by_key(|(_, kept)| kept.at) else {
                return place;
            };
            let oldest = *oldest.0;
            list.remove(&oldest);
        }
        place.key = Some(key);
        let kept = Kept {
            whose,
            slot: Arc::clone(&place.slot),
            at: Instant::now(),
        };
        list.insert(key, kept);
        place
    }

    /// Forgets what nobody has gone on with for a long time.
    pub fn tidy(&self) {
        let old = self.take_old(Instant::now());
        // Removing files can take a while.
        drop(old);
    }

    fn take_old(&self, now: Instant) -> Vec<Kept> {
        let mut list = self.list();
        let old = list.extract_if(|_, kept| {
            if kept.is_going() {
                kept.at = now;
            }
            now.duration_since(kept.at) > PATIENCE
        });
        old.map(|(_, kept)| kept).collect()
    }

    fn list(&self) -> MutexGuard<'_, HashMap<Secret, Kept>> {
        self.0.lock().expect("nothing panics while holding it")
    }
}

impl Kept {
    /// Whether a connection still has its place.
    fn is_going(&self) -> bool {
        Arc::strong_count(&self.slot) > 1
    }
}

impl Slot {
    fn state(&self) -> MutexGuard<'_, State> {
        self.0.lock().expect("nothing panics while holding it")
    }
}

impl Place {
    /// What is there of this file. Nothing if it is another one, and then that is gone.
    pub fn take(&self, about: &About) -> Option<Upload> {
        let mut state = self.slot.state();
        if matches!(*state, State::Over) {
            return None;
        }
        let State::Filling(_, upload) = std::mem::take(&mut *state) else {
            return None;
        };
        let is_known = about.changed != 0;
        let is_it = is_known && upload.about == *about && upload.unfinished.has(upload.bytes);
        is_it.then_some(upload)
    }

    /// Only whoever has the turn that this returns adds to it. None if nobody wants it.
    pub fn fill(&self, upload: Upload) -> Option<u64> {
        static TURNS: AtomicU64 = AtomicU64::new(0);
        let mut state = self.slot.state();
        if matches!(*state, State::Over) {
            return None;
        }
        let turn = TURNS.fetch_add(1, Ordering::Relaxed);
        *state = State::Filling(turn, upload);
        Some(turn)
    }

    /// Returns how much there is now. None if this turn is over.
    pub fn add(&self, turn: u64, part: &[u8]) -> io::Result<Option<u64>> {
        match &mut *self.slot.state() {
            State::Filling(now, upload) if *now == turn => {
                upload.unfinished.file.write_all(part)?;
                upload.bytes += part.len() as u64;
                Ok(Some(upload.bytes))
            }
            _ => Ok(None),
        }
    }

    /// Takes the whole file out. None if this turn is over.
    pub fn finish(&self, turn: u64) -> Option<Upload> {
        let mut state = self.slot.state();
        if !matches!(&*state, State::Filling(now, _) if *now == turn) {
            return None;
        }
        let State::Filling(_, upload) = std::mem::take(&mut *state) else {
            return None;
        };
        drop(state);
        self.leave();
        Some(upload)
    }

    /// Nobody goes on with it, and nothing stays.
    pub fn forget(&self) {
        self.leave();
        *self.slot.state() = State::Over;
    }

    fn leave(&self) {
        if let Some(key) = &self.key {
            let mut list = self.uploads.list();
            // Someone may have started over with the same key.
            if (list.get(key)).is_some_and(|kept| Arc::ptr_eq(&kept.slot, &self.slot)) {
                list.remove(key);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::desktop::client::Client;
    use crate::desktop::keys::Grant;
    use crate::desktop::viewers::Viewers;
    use crate::desktop::viewers::tests::nobody;
    use fae_protocol::Access;
    use std::fs;

    fn whose(viewers: &Viewers, who: Grant, token: Option<Secret>) -> Option<Whose> {
        let (joined, _) = viewers.join(who, Client::default(), token);
        viewers.whose(joined.id)
    }

    #[test]
    fn only_the_same_person_goes_on_and_nothing_is_left() {
        let folder = std::env::temp_dir().join(format!("fae-uploads-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let count = || fs::read_dir(&folder).unwrap().count();
        let about = About {
            folder: folder.clone(),
            name: "a".into(),
            size: 9,
            changed: 5,
        };
        let new = |hidden: &str| Upload {
            about: about.clone(),
            unfinished: Unfinished::new(&folder, hidden).unwrap(),
            bytes: 0,
        };
        let uploads = Arc::new(Uploads::default());
        let viewers = nobody();
        let owner = || whose(&viewers, Grant::owner(), None);
        let guest = |token| {
            let guest = Grant::guest("Zo\u{eb}", Access::Control).unwrap();
            whose(&viewers, guest, token)
        };
        let key = [1; 16];

        let old = uploads.open(&key, guest(Some([2; 16])));
        assert!(old.take(&about).is_none());
        let first = old.fill(new("1")).unwrap();
        assert_eq!(old.add(first, b"123").unwrap(), Some(3));
        // Not with another link, and not even with the same name.
        for other in [guest(Some([3; 16])), guest(None), owner(), None] {
            let other = uploads.open(&key, other);
            assert!(other.take(&about).is_none());
            other.forget();
        }
        // The old connection doesn't know yet that it is lost.
        let place = uploads.open(&key, guest(Some([2; 16])));
        let had = place.take(&about).unwrap();
        assert_eq!(had.bytes, 3);
        let second = place.fill(had).unwrap();
        assert_eq!(old.add(first, b"4").unwrap(), None);
        assert!(old.finish(first).is_none());
        assert_eq!(place.add(second, b"4").unwrap(), Some(4));
        drop(old);

        // Another version starts over, and so does one that someone has changed here.
        let mut newer = about.clone();
        newer.changed += 1;
        assert!(place.take(&newer).is_none());
        assert_eq!(count(), 0);
        let third = place.fill(new("2")).unwrap();
        place.add(third, b"12").unwrap();
        fs::write(folder.join("2"), "other").unwrap();
        assert!(place.take(&about).is_none());

        assert!(place.fill(new("3")).is_some());
        let later = Instant::now() + PATIENCE + Duration::from_mins(1);
        assert!(uploads.take_old(later).is_empty(), "it is on its way");
        drop(place);
        assert_eq!(count(), 1);
        assert_eq!(uploads.take_old(later + PATIENCE * 2).len(), 1);
        assert_eq!(count(), 0);

        // Stopping it counts also for whoever begins only now.
        let place = uploads.open(&key, owner());
        uploads.open(&key, owner()).forget();
        assert!(place.fill(new("4")).is_none());
        assert_eq!(count(), 0);
        for number in 0..=MOST as u8 {
            let place = uploads.open(&[number; 16], owner());
            assert!(place.fill(new(&number.to_string())).is_some());
        }
        assert_eq!(count(), MOST);
        drop((place, uploads));
        fs::remove_dir(folder).unwrap();
    }
}
