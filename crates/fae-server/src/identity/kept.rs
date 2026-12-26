//! Keeps what a secret stands for, for a while: someone who has signed in and can come back, or
//! a sign-in that isn't finished.

use crate::desktop::certificates::hash_of;
use crate::desktop::system;
use serde::Serialize;
use serde::de::DeserializeOwned;
use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

/// More than this at once isn't people who sign in.
const MOST: usize = 20_000;

/// There is a file for each. Its name is the secret's hash, so the files don't help anyone who
/// can read them.
pub struct Kept {
    folder: PathBuf,
    lifetime: Duration,
}

impl Kept {
    pub fn new(folder: PathBuf, lifetime: Duration) -> Result<Self, String> {
        fs::create_dir_all(&folder)
            .map_err(|reason| format!("Can't use {}: {reason}", folder.display()))?;
        Ok(Self { folder, lifetime })
    }

    pub fn keep(&self, secret: &[u8], what: &impl Serialize) -> Result<(), String> {
        if self.sweep() >= MOST {
            return Err("Too many people are signing in".into());
        }
        let text = serde_json::to_vec(what).map_err(|reason| reason.to_string())?;
        let mut options = system::private_file();
        options.write(true).create_new(true);
        let file = options.open(self.file(secret));
        file.and_then(|mut file| file.write_all(&text))
            .map_err(|reason| format!("Can't write to {}: {reason}", self.folder.display()))
    }

    pub fn find<T: DeserializeOwned>(&self, secret: &[u8]) -> Option<T> {
        self.sweep();
        serde_json::from_slice(&fs::read(self.file(secret)).ok()?).ok()
    }

    /// Finds it only once, also if two ask at the same time.
    pub fn take<T: DeserializeOwned>(&self, secret: &[u8]) -> Option<T> {
        let found = self.find(secret)?;
        fs::remove_file(self.file(secret)).ok()?;
        Some(found)
    }

    /// Forgets all but the newest of those that `belongs` says.
    pub fn forget<T: DeserializeOwned>(
        &self,
        belongs: impl Fn(&T) -> bool,
        newest: usize,
    ) -> usize {
        self.sweep();
        let files = fs::read_dir(&self.folder).into_iter().flatten().flatten();
        let mut found: Vec<_> = files
            .filter_map(|file| {
                let what = serde_json::from_slice(&fs::read(file.path()).ok()?).ok()?;
                let changed = file.metadata().and_then(|about| about.modified()).ok()?;
                belongs(&what).then(|| (changed, file.path()))
            })
            .collect();
        found.sort_unstable();
        let older = found.len().saturating_sub(newest);
        let gone = found[..older].iter();
        gone.filter(|(_, file)| fs::remove_file(file).is_ok())
            .count()
    }

    /// All of them, and when each was last used, in seconds since 1970.
    pub fn all<T: DeserializeOwned>(&self) -> Vec<(T, u64)> {
        self.sweep();
        let files = fs::read_dir(&self.folder).into_iter().flatten().flatten();
        let read = files.filter_map(|file| {
            let what = serde_json::from_slice(&fs::read(file.path()).ok()?).ok()?;
            let used = file.metadata().and_then(|about| about.modified()).ok()?;
            let used = used.duration_since(SystemTime::UNIX_EPOCH).ok()?;
            Some((what, used.as_secs()))
        });
        read.collect()
    }

    /// Its time starts again.
    pub fn renew(&self, secret: &[u8]) {
        let file = File::options().write(true).open(self.file(secret));
        let _ = file.and_then(|file| file.set_modified(SystemTime::now()));
    }

    fn file(&self, secret: &[u8]) -> PathBuf {
        let hash = hash_of(secret);
        let name: String = hash.iter().map(|byte| format!("{byte:02x}")).collect();
        self.folder.join(name)
    }

    /// Removes old ones, and counts the others.
    fn sweep(&self) -> usize {
        let is_old = |file: &Path| {
            let renewed = fs::metadata(file).and_then(|about| about.modified());
            let age = renewed.ok().and_then(|renewed| renewed.elapsed().ok());
            age.is_some_and(|age| age > self.lifetime)
        };
        let files = fs::read_dir(&self.folder).into_iter().flatten().flatten();
        files
            .filter(|file| !is_old(&file.path()) || fs::remove_file(file.path()).is_err())
            .count()
    }
}

/// Something that nobody can guess.
pub fn make_secret() -> Result<Vec<u8>, String> {
    let mut secret = vec![0; 32];
    aws_lc_rs::rand::fill(&mut secret).map_err(|_| "Can't make a secret")?;
    Ok(secret)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secrets_work_for_a_while() {
        let folder = std::env::temp_dir().join(format!("fae-kept-secrets-{}", std::process::id()));
        let lifetime = Duration::from_secs(60);
        let kept = Kept::new(folder.clone(), lifetime).unwrap();
        let secret = make_secret().unwrap();
        kept.keep(&secret, &"jdf").unwrap();
        assert_eq!(kept.find(&secret), Some("jdf".to_owned()));
        for wrong in [&[][..], &secret[1..], &[7; 32]] {
            assert_eq!(kept.find::<String>(wrong), None);
        }
        let make_old = || {
            let file = File::options().write(true).open(kept.file(&secret));
            let before = SystemTime::now() - lifetime - Duration::from_secs(5);
            file.unwrap().set_modified(before).unwrap();
        };
        make_old();
        kept.renew(&secret);
        assert!(kept.find::<String>(&secret).is_some());
        make_old();
        assert_eq!(kept.find::<String>(&secret), None);

        kept.keep(&secret, &"zo").unwrap();
        assert_eq!(kept.take(&secret), Some("zo".to_owned()));
        assert_eq!(kept.take::<String>(&secret), None);

        for (name, number) in [("jdf", 1), ("zo", 2), ("jdf", 3), ("jdf", 4)] {
            kept.keep(&[number], &name).unwrap();
            let file = File::options().write(true).open(kept.file(&[number]));
            let before = SystemTime::now() - Duration::from_secs(40 - u64::from(number));
            file.unwrap().set_modified(before).unwrap();
        }
        assert_eq!(kept.forget(|name: &String| name == "jdf", 2), 1);
        let left = [1, 2, 3, 4].map(|number| kept.find::<String>(&[number]).is_some());
        assert_eq!(left, [false, true, true, true]);
        fs::remove_dir_all(folder).unwrap();
    }
}
