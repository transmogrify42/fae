//! What lets someone in without signing in: links, which work once, and tokens, with which a client that
//! was let in can come back. And the desktop's password, which everyone has to know if there is one.
//!
//! All are files in the desktop's folder, which only its owner can open. Those of links and tokens say
//! who it is for, and what they may do. Their names are hashes, so the files don't give the secrets
//! away. The password's file can only check it.

use super::account::account;
use super::certificates::hash_of;
use super::records::Record;
use super::strangers::{Guesses, Origin};
use crate::identity::people::Known;
use crate::identity::{Way, check_of};
use aws_lc_rs::digest::{SHA256, digest};
use fae_protocol::Access;
use fae_protocol::link::Secret;
use fae_protocol::password;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime};

/// How long links can be used, and the tokens of guests. For a token this starts again whenever
/// it is used, and when that connection ends.
const VALID: Duration = Duration::from_secs(24 * 60 * 60);

/// The same for a code that someone scans.
const CODE_VALID: Duration = Duration::from_secs(10 * 60);

const PASSWORD: &str = "password";

/// How long after someone's connection has ended they needn't enter the desktop's password again.
const STILL_KNOWS: Duration = Duration::from_secs(10 * 60);

/// Who someone is to the others, and what they may do. This never comes from themselves.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Grant {
    pub name: String,
    pub access: Access,
    /// None for those who have a link and no identity.
    #[serde(default)]
    pub known: Option<Known>,
}

impl Grant {
    /// Whether the name says who they are, and not only what the owner calls them.
    pub fn is_identified(&self) -> bool {
        let known = self.known.as_ref();
        self.access == Access::Owner || known.is_some_and(|known| known.proven.way != Way::Guest)
    }

    /// Whether a one-time link has said who they are.
    pub fn came_by_link(&self) -> bool {
        let known = self.known.as_ref();
        known.is_some_and(|known| known.proven.way == Way::Link)
    }

    /// For someone else. The name is shown to everyone, so it has to look like one.
    pub fn guest(name: &str, access: Access) -> Result<Self, String> {
        let name = name.trim();
        if name.is_empty() || name.chars().count() > 64 || name.chars().any(char::is_control) {
            return Err("Write a name with at most 64 characters".into());
        }
        Ok(Self {
            name: name.to_owned(),
            access,
            known: None,
        })
    }

    /// For the person whose desktop this is.
    pub fn owner() -> Self {
        Self {
            name: account().name.clone(),
            access: Access::Owner,
            known: None,
        }
    }
}

/// The hash of the password's file. It changes when the password does.
type Mark = [u8; 32];

pub struct Keys {
    record: Record,
    guesses: Mutex<Guesses>,
    /// Held while a password is checked.
    checking: Mutex<()>,
    /// Those who have entered this password, and when they left.
    knowing: Mutex<HashMap<Secret, (Mark, Option<Instant>)>>,
}

impl Keys {
    pub fn new(record: Record) -> Self {
        Self {
            record,
            guesses: Mutex::default(),
            checking: Mutex::default(),
            knowing: Mutex::default(),
        }
    }

    /// Forgets the password, and makes all links and tokens useless.
    pub fn forget_all(&self) -> Result<(), String> {
        // First, so that nobody gets a token for it after the others are gone.
        self.forget(&[PASSWORD])?;
        self.forget(&["link-", "token-"])
    }

    /// Changes the password, or removes it.
    pub fn set_password(&self, password: Option<&str>) -> Result<(), String> {
        let check = password.map(check_of).transpose()?;
        self.forget(&[PASSWORD])?;
        check.map_or(Ok(()), |check| self.write_bytes(PASSWORD, &check))
    }

    pub fn has_password(&self) -> bool {
        self.password().is_ok_and(|password| password.is_some())
    }

    fn password(&self) -> Result<Option<(password::Record, Mark)>, String> {
        match fs::read(self.record.folder.join(PASSWORD)) {
            Ok(bytes) => {
                let check = password::Record::from_bytes(&bytes);
                // Nobody gets in because of a damaged file.
                let check = check.ok_or("The password's file is damaged. Set a new password")?;
                Ok(Some((check, hash_of(&bytes))))
            }
            Err(reason) if reason.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(reason) => Err(format!("Can't read the desktop's password: {reason}")),
        }
    }

    /// Checks the password that someone has told. Returns with what their client can show that they knew
    /// it, or None if it is wrong. This takes a while.
    pub fn enter(&self, told: &str, origin: Origin) -> Result<Option<Secret>, String> {
        let Some((check, mark)) = self.password()? else {
            return Ok(Some(Secret::default()));
        };
        if !self.guesses.lock().expect("nothing panics").take(origin) {
            return Err("Too many wrong passwords. Wait a minute and try again".into());
        }
        // One at a time, so that strangers can't use up this computer's memory.
        let _turn = self.checking.lock().expect("nothing panics");
        if !check.accepts(told) {
            return Ok(None);
        }
        // It is given back if it was right.
        self.guesses
            .lock()
            .expect("nothing panics")
            .give_back(origin);
        let secret = make_secret()?;
        let mut knowing = self.knowing.lock().expect("nothing panics");
        knowing.retain(|_, (_, left)| left.is_none_or(|left| left.elapsed() < STILL_KNOWS));
        knowing.insert(secret, (mark, None));
        Ok(Some(secret))
    }

    /// Whether someone with this has entered the password that the desktop has now, a moment ago.
    pub fn knows(&self, passed: &[u8]) -> Option<Secret> {
        let secret = Secret::try_from(passed).ok()?;
        let (_, now) = self.password().ok()??;
        let mut knowing = self.knowing.lock().expect("nothing panics");
        let (mark, left) = knowing.get_mut(&secret)?;
        let is_soon = left.is_none_or(|left| left.elapsed() < STILL_KNOWS);
        if *mark != now || !is_soon {
            return None;
        }
        *left = None;
        Some(secret)
    }

    /// Their time starts.
    pub fn has_left(&self, passed: &Secret) {
        let mut knowing = self.knowing.lock().expect("nothing panics");
        if let Some((_, left)) = knowing.get_mut(passed) {
            *left = Some(Instant::now());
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
        // So can everyone whom Fae knows, because what they may do is looked up each time.
        let stays = grant.access == Access::Owner || grant.known.is_some();
        (stays || is_fresh(&token)).then_some(grant)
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
        let secret = make_secret()?;
        self.write(&name(kind, &secret), grant)?;
        Ok(secret)
    }

    fn write(&self, name: &str, what: &impl Serialize) -> Result<(), String> {
        let text = serde_json::to_vec(what).map_err(|reason| reason.to_string())?;
        self.write_bytes(name, &text)
    }

    fn write_bytes(&self, name: &str, text: &[u8]) -> Result<(), String> {
        let written = self.record.create(name)?.write_all(text);
        written.map_err(|reason| format!("Can't write in the desktop's folder: {reason}"))
    }

    fn path(&self, kind: &str, secret: &Secret) -> PathBuf {
        self.record.folder.join(name(kind, secret))
    }
}

fn make_secret() -> Result<Secret, String> {
    let mut secret = Secret::default();
    aws_lc_rs::rand::fill(&mut secret).map_err(|_| "Can't make a secret")?;
    Ok(secret)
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
            known: None,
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
        let origin = Origin::from(std::net::IpAddr::from([10, 0, 0, 1]));
        let is_right = |password: &str| keys.enter(password, origin).map(|passed| passed.is_some());
        assert!(!keys.has_password() && is_right("anything") == Ok(true));
        assert!(keys.set_password(Some("short")).is_err());
        let link = keys.new_link(&guest()).unwrap();
        keys.set_password(Some("right one")).unwrap();
        assert!(keys.has_password() && keys.admit(&link).is_some());
        let passed = keys.enter("right one", origin).unwrap().unwrap();
        assert_eq!(keys.knows(&passed), Some(passed));
        keys.has_left(&passed);
        assert_eq!(keys.knows(&passed), Some(passed));
        assert!(keys.knows(&[]).is_none() && keys.knows(&[0; 16]).is_none());
        for _ in 0..10 {
            assert_eq!(is_right("wrong one"), Ok(false));
        }
        assert!(is_right("right one").unwrap_err().contains("Too many"));
        // The old one says nothing about the new one.
        keys.set_password(Some("another one")).unwrap();
        assert_eq!(keys.knows(&passed), None);
        keys.set_password(None).unwrap();
        assert_eq!(is_right("anything"), Ok(true));
        fs::write(keys.record.folder.join(PASSWORD), "damaged").unwrap();
        assert!(is_right("anything").is_err());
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
