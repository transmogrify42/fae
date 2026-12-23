//! What lets someone in over the network: links, which work once, a password, and tokens,
//! with which a client that was let in can come back.
//!
//! All are files in the desktop's folder, which only its owner can open. For links and
//! tokens the name is a hash, so the files don't give the secrets away. The password's file
//! can only check it.

use super::records::Record;
use super::strangers::{Guesses, Origin};
use aws_lc_rs::digest::{SHA256, digest};
use fae_protocol::link::{Fingerprint, Secret};
use fae_protocol::password::{self, Check};
use std::fs;
use std::io::Write;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::Duration;

/// How long links and tokens can be used. For a token this starts again whenever it is
/// used, and when that connection ends.
const VALID: Duration = Duration::from_secs(24 * 60 * 60);

const PASSWORD: &str = "password";

const SHORTEST_PASSWORD: usize = 8;

pub struct Keys {
    record: Record,
    guesses: Mutex<Guesses>,
    /// Held while a password is checked.
    checking: Mutex<()>,
}

impl Keys {
    pub fn new(record: Record) -> Self {
        Self {
            record,
            guesses: Mutex::default(),
            checking: Mutex::default(),
        }
    }

    /// Forgets the password, and makes all links and tokens useless.
    pub fn forget_all(&self) -> Result<(), String> {
        self.forget(&["link-", "token-", PASSWORD])
    }

    /// Changes the password, or removes it. Links and tokens from before stop working, so
    /// this also helps when one of them got into the wrong hands.
    pub fn set_password(&self, password: Option<&str>) -> Result<(), String> {
        let is_short = |password: &str| password.chars().count() < SHORTEST_PASSWORD;
        if password.is_some_and(is_short) {
            return Err(format!(
                "Choose a password with at least {SHORTEST_PASSWORD} characters"
            ));
        }
        self.forget_all()?;
        if let Some(password) = password {
            let check = password::Record::new(password);
            let check = check.map_err(|reason| format!("Can't use this password: {reason}"))?;
            self.record
                .create(PASSWORD)?
                .write_all(&check.to_bytes())
                .map_err(|reason| format!("Can't save the password: {reason}"))?;
        }
        Ok(())
    }

    /// Starts to check a password, and returns what to answer.
    pub fn check_password(
        &self,
        first: &[u8],
        certificate: &Fingerprint,
        origin: Origin,
    ) -> Result<(Check, Vec<u8>), String> {
        let kept = self.password()?;
        let answer = kept
            .answer(first, certificate)
            .map_err(|_| "The client sent something damaged")?;
        self.guess(origin)?;
        Ok(answer)
    }

    /// Checks a password that someone has told. This takes a while.
    pub fn is_password(&self, password: &str, origin: Origin) -> Result<bool, String> {
        let kept = self.password()?;
        self.guess(origin)?;
        // One at a time, so that strangers can't use up this computer's memory.
        let _turn = self.checking.lock().expect("nothing panics");
        Ok(kept.accepts(password))
    }

    fn password(&self) -> Result<password::Record, String> {
        let kept = fs::read(self.record.folder.join(PASSWORD)).ok();
        let kept = kept.and_then(|kept| password::Record::from_bytes(&kept));
        kept.ok_or_else(|| "This desktop has no password. `fae password` there sets one".into())
    }

    /// Counts a try. It is given back if it was right.
    fn guess(&self, origin: Origin) -> Result<(), String> {
        if self.guesses.lock().expect("nothing panics").take(origin) {
            Ok(())
        } else {
            Err("Too many wrong passwords. Wait a minute, or use a link".into())
        }
    }

    /// Returns the token for someone who knew the password.
    pub fn admit_with_password(&self, origin: Origin) -> Option<Secret> {
        let mut guesses = self.guesses.lock().expect("nothing panics");
        guesses.give_back(origin);
        drop(guesses);
        self.new_token()
    }

    /// Makes a token for someone who has proved in another way that they may connect.
    pub fn new_token(&self) -> Option<Secret> {
        self.make("token").ok()
    }

    /// Removes all files whose names start like one of these.
    fn forget(&self, kinds: &[&str]) -> Result<(), String> {
        let problem = |reason| format!("Can't remove old links: {reason}");
        for file in fs::read_dir(&self.record.folder)
            .map_err(problem)?
            .flatten()
        {
            let name = file.file_name();
            let name = name.to_string_lossy();
            if kinds.iter().any(|kind| name.starts_with(kind)) {
                fs::remove_file(file.path()).map_err(problem)?;
            }
        }
        Ok(())
    }

    /// Makes the secret for a link.
    pub fn new_link(&self) -> Result<Secret, String> {
        self.make("link")
    }

    /// Checks the secret of someone who wants to connect. Returns the token with which they
    /// can come back, or None if they may not connect.
    pub fn admit(&self, secret: &[u8]) -> Option<Secret> {
        let secret = Secret::try_from(secret).ok()?;
        let link = self.path("link", &secret);
        let is_valid = is_fresh(&link);
        // Only one of several who try at once can remove it.
        if fs::remove_file(&link).is_ok() && is_valid {
            return self.make("token").ok();
        }
        is_fresh(&self.path("token", &secret)).then(|| {
            self.renew(&secret);
            secret
        })
    }

    pub fn renew(&self, token: &Secret) {
        // Not if it is gone: then nobody may come back with it.
        if self.path("token", token).exists() {
            let _ = self.record.create(&name("token", token));
        }
    }

    fn make(&self, kind: &str) -> Result<Secret, String> {
        let mut secret = Secret::default();
        rustix::rand::getrandom(&mut secret, rustix::rand::GetRandomFlags::empty())
            .map_err(|reason| format!("Can't make a secret: {reason}"))?;
        self.record.create(&name(kind, &secret))?;
        Ok(secret)
    }

    fn path(&self, kind: &str, secret: &Secret) -> PathBuf {
        self.record.folder.join(name(kind, secret))
    }
}

fn name(kind: &str, secret: &Secret) -> String {
    let hash = digest(&SHA256, secret);
    let hash = hash.as_ref().iter().map(|byte| format!("{byte:02x}"));
    format!("{kind}-{}", hash.collect::<String>())
}

fn is_fresh(file: &PathBuf) -> bool {
    let changed = fs::metadata(file).and_then(|about| about.modified());
    // Without an answer, the clock was set back since then.
    changed.is_ok_and(|time| time.elapsed().is_ok_and(|age| age < VALID))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::SystemTime;

    fn keys(test: &str) -> Keys {
        let name = format!("fae-keys-{test}-{}", std::process::id());
        let folder = std::env::temp_dir().join(name);
        fs::create_dir_all(&folder).unwrap();
        Keys::new(Record { folder })
    }

    fn age(keys: &Keys, kind: &str, secret: &Secret) {
        let file = fs::File::options()
            .write(true)
            .open(keys.path(kind, secret));
        let long_ago = SystemTime::now() - VALID - Duration::from_secs(1);
        file.unwrap().set_modified(long_ago).unwrap();
    }

    #[test]
    fn a_link_works_once_and_its_token_again() {
        let keys = keys("once");
        let link = keys.new_link().unwrap();
        let token = keys.admit(&link).unwrap();
        assert_eq!(keys.admit(&link), None);
        assert_eq!(keys.admit(&token), Some(token));
        assert_eq!(keys.admit(&token), Some(token));
        for wrong in [&[][..], &[0; 16], &token[..15]] {
            assert_eq!(keys.admit(wrong), None);
        }
        keys.forget_all().unwrap();
        assert_eq!(keys.admit(&token), None);
        keys.renew(&token);
        assert_eq!(keys.admit(&token), None);
        fs::remove_dir_all(&keys.record.folder).unwrap();
    }

    #[test]
    fn a_password_can_be_guessed_only_a_few_times() {
        let keys = keys("password");
        let certificate = [1; 32];
        let origin = Origin::from(std::net::IpAddr::from([10, 0, 0, 1]));
        let check = |password: &str| {
            let (login, first) = password::Login::start(password).unwrap();
            let (check, answer) = keys.check_password(&first, &certificate, origin)?;
            let proof = login.finish(&answer, &certificate).unwrap_or_default();
            Ok::<_, String>(check.is_right(&proof, &certificate))
        };
        assert!(check("right one").unwrap_err().contains("no password"));
        assert!(keys.set_password(Some("short")).is_err());
        let link = keys.new_link().unwrap();
        keys.set_password(Some("right one")).unwrap();
        assert_eq!(keys.admit(&link), None);
        for _ in 0..20 {
            assert_eq!(check("right one"), Ok(true));
            keys.admit_with_password(origin).unwrap();
        }
        let token = keys.admit_with_password(origin).unwrap();
        for _ in 0..10 {
            assert_eq!(check("wrong one"), Ok(false));
        }
        assert!(check("right one").unwrap_err().contains("Too many"));
        assert_eq!(keys.admit(&token), Some(token));
        keys.set_password(None).unwrap();
        assert_eq!(keys.admit(&token), None);
        assert!(check("right one").unwrap_err().contains("no password"));
        fs::remove_dir_all(&keys.record.folder).unwrap();
    }

    #[test]
    fn old_links_and_tokens_stop_working() {
        let keys = keys("old");
        let link = keys.new_link().unwrap();
        age(&keys, "link", &link);
        assert_eq!(keys.admit(&link), None);
        let token = keys.admit(&keys.new_link().unwrap()).unwrap();
        age(&keys, "token", &token);
        assert_eq!(keys.admit(&token), None);
        fs::remove_dir_all(&keys.record.folder).unwrap();
    }
}
