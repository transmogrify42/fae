//! What lets someone in over the network: links, which work once, a password, and tokens,
//! with which a client that was let in can come back.
//!
//! All are files in the desktop's folder, which only its owner can open. They say who it is
//! for, and what they may do. For links and tokens the name is a hash, so the files don't
//! give the secrets away. The password's file can only check it.

use super::account::account;
use super::records::Record;
use super::strangers::{Guesses, Origin};
use aws_lc_rs::digest::{SHA256, digest};
use fae_protocol::Access;
use fae_protocol::link::{Fingerprint, Secret};
use fae_protocol::password::{self, Check};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, SystemTime};

/// How long links can be used, and the tokens of guests. For a token this starts again whenever
/// it is used, and when that connection ends.
const VALID: Duration = Duration::from_secs(24 * 60 * 60);

/// The same for a code that someone scans.
const CODE_VALID: Duration = Duration::from_secs(10 * 60);

const PASSWORD: &str = "password";

const SHORTEST_PASSWORD: usize = 8;

/// Who someone is to the others, and what they may do. This never comes from themselves.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Grant {
    pub name: String,
    pub access: Access,
}

impl Grant {
    /// For someone else. The name is shown to everyone, so it has to look like one.
    pub fn guest(name: &str, access: Access) -> Result<Self, String> {
        let name = name.trim();
        if name.is_empty() || name.chars().count() > 64 || name.chars().any(char::is_control) {
            return Err("Write a name with at most 64 characters".into());
        }
        Ok(Self {
            name: name.to_owned(),
            access,
        })
    }

    /// For the person whose desktop this is.
    pub fn owner() -> Self {
        Self {
            name: account().name.clone(),
            access: Access::Owner,
        }
    }
}

/// What the password's file has.
#[derive(Serialize, Deserialize, PartialEq)]
pub struct Password {
    check: Vec<u8>,
    access: Access,
}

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
        // First, so that nobody gets a token for it after the others are gone.
        self.forget(&[PASSWORD])?;
        self.forget(&["link-", "token-"])
    }

    /// Changes the password and what people may do with it, or removes it. Links and tokens
    /// from before stop working, so this also helps when one of them got into the wrong
    /// hands.
    pub fn set_password(&self, password: Option<&str>, access: Access) -> Result<(), String> {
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
            let check = check.to_bytes();
            self.write(PASSWORD, &Password { check, access })?;
        }
        Ok(())
    }

    /// Starts to check a password, and returns what to answer.
    pub fn check_password(
        &self,
        first: &[u8],
        certificate: &Fingerprint,
        origin: Origin,
    ) -> Result<(Check, Password, Vec<u8>), String> {
        let (kept, password) = self.password()?;
        let (check, answer) = kept
            .answer(first, certificate)
            .map_err(|_| "The client sent something damaged")?;
        self.guess(origin)?;
        Ok((check, password, answer))
    }

    /// Checks a password that someone has told, and returns it if it is right. This takes a while.
    pub fn is_password(&self, told: &str, origin: Origin) -> Result<Option<Password>, String> {
        let (kept, password) = self.password()?;
        self.guess(origin)?;
        // One at a time, so that strangers can't use up this computer's memory.
        let _turn = self.checking.lock().expect("nothing panics");
        Ok(kept.accepts(told).then_some(password))
    }

    #[cfg(target_os = "linux")]
    pub fn has_password(&self) -> bool {
        self.password().is_ok()
    }

    fn password(&self) -> Result<(password::Record, Password), String> {
        let kept: Option<Password> = read(&self.record.folder.join(PASSWORD));
        let kept = kept.and_then(|kept| Some((password::Record::from_bytes(&kept.check)?, kept)));
        kept.ok_or_else(|| {
            "This desktop has no password. To set one, run “fae password” on its computer.".into()
        })
    }

    /// Counts a try. It is given back if it was right.
    fn guess(&self, origin: Origin) -> Result<(), String> {
        if self.guesses.lock().expect("nothing panics").take(origin) {
            Ok(())
        } else {
            Err("Too many wrong passwords. Wait a minute and try again".into())
        }
    }

    /// Returns the token for someone who knew this password.
    pub fn admit_with_password(
        &self,
        password: &Password,
        origin: Origin,
    ) -> Result<(Secret, Grant), String> {
        let mut guesses = self.guesses.lock().expect("nothing panics");
        guesses.give_back(origin);
        drop(guesses);
        let grant = Grant {
            name: format!("Guest from {origin}"),
            access: password.access,
        };
        let token = self.new_token(&grant)?;
        // The owner could have changed it since the check started. This comes after making the
        // token, because changing it removes all tokens that there are.
        if self.password().is_ok_and(|(_, now)| now == *password) {
            Ok((token, grant))
        } else {
            self.revoke(&token)?;
            Err("The password has changed".into())
        }
    }

    /// Makes a token for someone who has proved in another way that they may connect.
    pub fn new_token(&self, grant: &Grant) -> Result<Secret, String> {
        self.make("token", grant)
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

    /// Removes the tokens that are too old to work.
    #[cfg(target_os = "linux")]
    pub fn forget_old(&self) {
        let files = fs::read_dir(&self.record.folder).into_iter().flatten();
        for file in files.flatten().map(|file| file.path()) {
            let name = file.file_name().unwrap_or_default().to_string_lossy();
            if name.starts_with("token-") && !is_fresh(&file) {
                let _ = fs::remove_file(file);
            }
        }
    }

    /// Makes the secret for a link.
    pub fn new_link(&self, grant: &Grant) -> Result<Secret, String> {
        self.make("link", grant)
    }

    /// Makes the secret for a link that works only for a few minutes, because it stands on a screen.
    pub fn new_code(&self, grant: &Grant) -> Result<Secret, String> {
        let secret = self.new_link(grant)?;
        let file = File::options().write(true).open(self.path("link", &secret));
        // As if it had been made long ago.
        file.and_then(|file| file.set_modified(SystemTime::now() - (VALID - CODE_VALID)))
            .map_err(|reason| format!("Can't make a link for a short time: {reason}"))?;
        Ok(secret)
    }

    /// Checks the secret of someone who wants to connect. Returns the token with which they
    /// can come back, or None if they may not connect.
    pub fn admit(&self, secret: &[u8]) -> Option<(Secret, Grant)> {
        let secret = Secret::try_from(secret).ok()?;
        let link = self.path("link", &secret);
        let grant = is_fresh(&link).then(|| read(&link)).flatten();
        // Only one of several who try at once can remove it.
        if fs::remove_file(&link).is_ok()
            && let Some(grant) = grant
        {
            return Some((self.new_token(&grant).ok()?, grant));
        }
        let grant = self.granted(&secret)?;
        self.renew(&secret);
        Some((secret, grant))
    }

    /// What a token allows now. None if nobody may come back with it.
    pub fn granted(&self, token: &Secret) -> Option<Grant> {
        let token = self.path("token", token);
        let grant: Grant = read(&token)?;
        // The owner's own computers can come back for as long as the desktop exists.
        (grant.access == Access::Owner || is_fresh(&token)).then_some(grant)
    }

    /// Changes what a token allows, unless it is gone.
    pub fn change(&self, token: &Secret, access: Access) -> Result<(), String> {
        match self.granted(token) {
            Some(grant) => self.write(&name("token", token), &Grant { access, ..grant }),
            None => Ok(()),
        }
    }

    /// From now on nobody can come back with this token.
    pub fn revoke(&self, token: &Secret) -> Result<(), String> {
        match fs::remove_file(self.path("token", token)) {
            Err(reason) if reason.kind() != io::ErrorKind::NotFound => {
                Err(format!("Can't remove an old token: {reason}"))
            }
            _ => Ok(()),
        }
    }

    pub fn renew(&self, token: &Secret) {
        // It isn't made again if it is gone.
        if let Ok(file) = File::options().write(true).open(self.path("token", token)) {
            let _ = file.set_modified(SystemTime::now());
        }
    }

    fn make(&self, kind: &str, grant: &Grant) -> Result<Secret, String> {
        let mut secret = Secret::default();
        aws_lc_rs::rand::fill(&mut secret).map_err(|_| "Can't make a secret")?;
        self.write(&name(kind, &secret), grant)?;
        Ok(secret)
    }

    fn write(&self, name: &str, what: &impl Serialize) -> Result<(), String> {
        let text = serde_json::to_vec(what).map_err(|reason| reason.to_string())?;
        let written = self.record.create(name)?.write_all(&text);
        written.map_err(|reason| format!("Can't write in the desktop's folder: {reason}"))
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

fn read<T: DeserializeOwned>(file: &Path) -> Option<T> {
    serde_json::from_slice(&fs::read(file).ok()?).ok()
}

fn is_fresh(file: &Path) -> bool {
    let changed = fs::metadata(file).and_then(|about| about.modified());
    // Without an answer, the clock was set back since then.
    changed.is_ok_and(|time| time.elapsed().is_ok_and(|age| age < VALID))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn guest() -> Grant {
        Grant {
            name: "Zo\u{eb}".into(),
            access: Access::Watching,
        }
    }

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
        let link = keys.new_link(&guest()).unwrap();
        let (token, grant) = keys.admit(&link).unwrap();
        assert_eq!(grant, guest());
        assert_eq!(keys.admit(&link), None);
        assert_eq!(keys.admit(&token), Some((token, guest())));
        assert_eq!(keys.admit(&token), Some((token, guest())));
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
    fn what_a_token_allows_can_change_and_end() {
        let keys = keys("change");
        let token = keys.new_token(&guest()).unwrap();
        keys.change(&token, Access::Control).unwrap();
        keys.renew(&token);
        let access = Access::Control;
        let changed = Grant { access, ..guest() };
        assert_eq!(keys.admit(&token), Some((token, changed)));
        keys.revoke(&token).unwrap();
        keys.revoke(&token).unwrap();
        keys.change(&token, Access::Control).unwrap();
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
            let (check, _, answer) = keys.check_password(&first, &certificate, origin)?;
            let proof = login.finish(&answer, &certificate).unwrap_or_default();
            Ok::<_, String>(check.is_right(&proof, &certificate))
        };
        assert!(check("right one").unwrap_err().contains("no password"));
        let watching = Access::Watching;
        assert!(keys.set_password(Some("short"), watching).is_err());
        let link = keys.new_link(&guest()).unwrap();
        keys.set_password(Some("right one"), watching).unwrap();
        assert_eq!(keys.admit(&link), None);
        let old = keys.password().unwrap().1;
        for _ in 0..20 {
            assert_eq!(check("right one"), Ok(true));
            keys.admit_with_password(&old, origin).unwrap();
        }
        let (token, grant) = keys.admit_with_password(&old, origin).unwrap();
        assert_eq!(grant.name, "Guest from 10.0.0.1");
        assert_eq!(grant.access, watching);
        for _ in 0..10 {
            assert_eq!(check("wrong one"), Ok(false));
        }
        assert!(check("right one").unwrap_err().contains("Too many"));
        assert_eq!(keys.admit(&token), Some((token, grant)));
        // Someone who has started to use the old one doesn't get what the new one allows.
        keys.set_password(Some("another one"), Access::Control)
            .unwrap();
        assert!(keys.admit_with_password(&old, origin).is_err());
        let files = fs::read_dir(&keys.record.folder).unwrap().flatten();
        let mut names = files.map(|file| file.file_name().into_string().unwrap());
        assert!(!names.any(|name| name.starts_with("token-")));
        keys.set_password(None, watching).unwrap();
        assert_eq!(keys.admit(&token), None);
        assert!(check("right one").unwrap_err().contains("no password"));
        fs::remove_dir_all(&keys.record.folder).unwrap();
    }

    #[test]
    fn old_links_and_tokens_stop_working() {
        let keys = keys("old");
        let link = keys.new_link(&guest()).unwrap();
        age(&keys, "link", &link);
        assert_eq!(keys.admit(&link), None);
        let token = keys.new_token(&guest()).unwrap();
        age(&keys, "token", &token);
        assert_eq!(keys.admit(&token), None);
        let token = keys.new_token(&Grant::owner()).unwrap();
        age(&keys, "token", &token);
        assert_eq!(keys.admit(&token), Some((token, Grant::owner())));
        fs::remove_dir_all(&keys.record.folder).unwrap();
    }
}
