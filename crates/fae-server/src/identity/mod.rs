//! Who someone is, and what the simple settings let them do. The service and each desktop's own port
//! ask here, so everyone signs in the same way whichever they reach.

pub mod changing;
pub(crate) mod kept;
pub mod managing;
pub mod people;
pub mod signing_in;
pub mod ssh;

use crate::desktop::account::settings;
use crate::desktop::certificates::{Certificates, Files};
use crate::desktop::{records, system};
use fae_protocol::password;
use kept::Kept;
use people::People;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fmt;
use std::fs::TryLockError;
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// Where an administrator's settings are.
pub const ADMINISTRATOR: &str = "/etc/fae";

const PEOPLE: &str = "people.toml";
const PASSWORDS: &str = "passwords.toml";

const SHORTEST_PASSWORD: usize = 8;

/// How long a computer is recognized after someone has last connected with it.
const RECOGNIZED: Duration = Duration::from_secs(30 * 24 * 60 * 60);

/// The same for those whom someone else vouches for. They may have been removed there, so this counts
/// from when they signed in.
const VOUCHED_FOR: Duration = Duration::from_secs(24 * 60 * 60);

/// How someone has proved who they are.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Way {
    OAuth,
    Pki,
    Password,
    SshKey,
    /// A one-time link that was made for them.
    Link,
    /// They have proved nothing.
    Guest,
}

impl fmt::Display for Way {
    fn fmt(&self, to: &mut fmt::Formatter) -> fmt::Result {
        to.write_str(match self {
            Self::OAuth => "OAuth",
            Self::Pki => "PKI",
            Self::Password => "password",
            Self::SshKey => "SSH key",
            Self::Link => "link",
            Self::Guest => "guest",
        })
    }
}

/// Someone who has proved who they are, in the words of whoever vouches for them.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Proven {
    pub way: Way,
    pub name: String,
    pub groups: Vec<String>,
    pub picture: Option<String>,
}

impl Proven {
    /// Someone whom Fae itself vouches for, or nobody else does.
    pub fn local(way: Way, name: &str) -> Self {
        Self {
            way,
            name: name.into(),
            groups: Vec::new(),
            picture: None,
        }
    }

    pub fn guest() -> Self {
        Self::local(Way::Guest, people::GUEST)
    }
}

/// What a computer's credential stands for.
#[derive(Serialize, Deserialize)]
struct Recognized {
    proven: Proven,
    /// When they signed in, in seconds.
    since: u64,
    /// Of the password or key. The credential ends with it.
    mark: Option<[u8; 32]>,
}

/// The folder with this person's own settings.
fn own() -> Result<PathBuf, String> {
    settings().ok_or_else(|| "You have no home folder, so Fae can't keep settings".into())
}

/// Asks those who connect for their certificate, if this person has set up PKI.
#[cfg(target_os = "linux")]
pub(crate) fn of_people() -> Option<crate::desktop::network::OfPeople> {
    own()
        .ok()
        .map(|folder| crate::service::certificates::own_verifier(&folder))
}

#[cfg(not(target_os = "linux"))]
pub(crate) fn of_people() -> Option<crate::desktop::network::OfPeople> {
    None
}

/// Whether changes are for everyone on this computer. That is so for root where Fae is set up for many
/// people, but not where root is the only one, as in many containers.
pub fn is_for_everyone() -> bool {
    system::is_administrator() && Path::new(ADMINISTRATOR).is_dir()
}

/// The folder whose settings this person changes.
pub fn folder() -> Result<PathBuf, String> {
    if is_for_everyone() {
        Ok(ADMINISTRATOR.into())
    } else {
        own()
    }
}

/// None if there is no such file.
fn read(file: &Path) -> Result<Option<String>, String> {
    match std::fs::read_to_string(file) {
        Ok(text) => Ok(Some(text)),
        Err(reason) if reason.kind() == ErrorKind::NotFound => Ok(None),
        Err(reason) => Err(format!("Can't read {}: {reason}", file.display())),
    }
}

fn read_people(folder: &Path) -> Result<People, String> {
    let file = folder.join(PEOPLE);
    let text = read(&file)?.unwrap_or_default();
    People::read(&text).map_err(|reason| format!("Can't use {}: {reason}", file.display()))
}

type Passwords = BTreeMap<String, String>;

fn read_passwords(folder: &Path) -> Result<Passwords, String> {
    let file = folder.join(PASSWORDS);
    let text = read(&file)?.unwrap_or_default();
    toml::from_str(&text).map_err(|reason| format!("Can't use {}: {reason}", file.display()))
}

/// Those in the administrator's file alone.
#[cfg(target_os = "linux")]
pub(crate) fn of_administrator() -> Result<People, String> {
    read_people(Path::new(ADMINISTRATOR))
}

/// Everyone who counts here: this person's settings, and the administrator's above them.
pub fn everyone() -> Result<People, String> {
    let administrator = read_people(Path::new(ADMINISTRATOR))?;
    let own = settings().map(|folder| read_people(&folder)).transpose()?;
    Ok(own.unwrap_or_default().under(administrator))
}

/// Only those in the file that this person can change.
pub fn own_people() -> Result<People, String> {
    read_people(&folder()?)
}

/// Changes that file. Others who want to do so meanwhile wait.
pub fn change<R>(change: impl FnOnce(&mut People) -> Result<R, String>) -> Result<R, String> {
    let folder = folder()?;
    let _lock = lock(&folder)?;
    let mut people = read_people(&folder)?;
    let result = change(&mut people)?;
    write(&folder, PEOPLE, &people.write(), is_for_everyone())?;
    Ok(result)
}

/// Keeps what checks someone's password, or removes it. Computers that used the old one are forgotten.
fn keep_password(name: &str, check: Option<&[u8]>) -> Result<(), String> {
    let folder = folder()?;
    let _lock = lock(&folder)?;
    let mut passwords = read_passwords(&folder)?;
    match check {
        Some(check) => drop(passwords.insert(name.into(), encode(check))),
        None => drop(passwords.remove(name)),
    }
    let text = toml::to_string(&passwords).expect("it has only text");
    write(&folder, PASSWORDS, &text, false)
}

/// Something that can only check this password.
pub fn check_of(password: &str) -> Result<Vec<u8>, String> {
    if password.chars().count() < SHORTEST_PASSWORD {
        return Err(format!(
            "Choose a password with at least {SHORTEST_PASSWORD} characters"
        ));
    }
    let record = password::Record::new(password);
    let record = record.map_err(|reason| format!("Can't use this password: {reason}"))?;
    Ok(record.to_bytes())
}

fn lock(folder: &Path) -> Result<std::fs::File, String> {
    let problem = |reason| format!("Can't write in {}: {reason}", folder.display());
    if folder != Path::new(ADMINISTRATOR) {
        system::make_private_folder(folder).map_err(problem)?;
    }
    let mut options = system::private_file();
    let lock = options.write(true).create(true);
    let lock = lock.open(folder.join(".lock")).map_err(problem)?;
    match lock.try_lock() {
        Ok(()) => {}
        Err(TryLockError::WouldBlock) => lock.lock().map_err(problem)?,
        Err(TryLockError::Error(reason)) => return Err(problem(reason)),
    }
    Ok(lock)
}

/// Reads one of this person's own settings files. None if there is none.
pub fn read_own(name: &str) -> Result<Option<String>, String> {
    read(&own()?.join(name))
}

/// Replaces one of them, or removes it.
pub fn write_own(name: &str, text: Option<&str>) -> Result<(), String> {
    write_in(&own()?, name, text)
}

/// The same in the folder whose settings this person changes, which can be everyone's.
fn write_setting(name: &str, text: Option<&str>) -> Result<(), String> {
    write_in(&folder()?, name, text)
}

/// The same for what isn't secret. The part of the service that the network can reach reads it too.
#[cfg(target_os = "linux")]
fn write_public(name: &str, text: &str) -> Result<(), String> {
    let folder = folder()?;
    let _lock = lock(&folder)?;
    write(&folder, name, text, is_for_everyone())
}

fn write_in(folder: &Path, name: &str, text: Option<&str>) -> Result<(), String> {
    let _lock = lock(folder)?;
    match text {
        Some(text) => write(folder, name, text, false),
        None => match std::fs::remove_file(folder.join(name)) {
            Err(reason) if reason.kind() != ErrorKind::NotFound => Err(reason.to_string()),
            _ => Ok(()),
        },
    }
}

/// Replaces a file at once, so that nobody reads half of it.
fn write(folder: &Path, name: &str, text: &str, for_everyone: bool) -> Result<(), String> {
    let (file, new) = (folder.join(name), folder.join(format!(".{name}")));
    let problem = |reason| format!("Can't write {}: {reason}", file.display());
    let _ = std::fs::remove_file(&new);
    let mut options = system::private_file();
    let written = options.write(true).create_new(true).open(&new);
    written
        .and_then(|mut file| {
            file.write_all(text.as_bytes())?;
            file.sync_all()?;
            // Everyone's desktops need to know whom the administrator has blocked.
            if for_everyone {
                system::let_everyone_read(&file)?;
            }
            Ok(())
        })
        .and_then(|()| std::fs::rename(&new, &file))
        .map_err(problem)
}

fn encode(bytes: &[u8]) -> String {
    use base64::Engine;
    base64::engine::general_purpose::STANDARD_NO_PAD.encode(bytes)
}

fn decode(text: &str) -> Option<Vec<u8>> {
    use base64::Engine;
    base64::engine::general_purpose::STANDARD_NO_PAD
        .decode(text)
        .ok()
}

/// What this person's desktops and service on this computer prove with that they are the right ones. It is
/// always the same, because clients remember it.
pub fn certificates(for_browsers: Option<Files>) -> Result<Certificates, String> {
    let folder = records::folder()?.join(".identity");
    system::make_private_folder(&folder)
        .map_err(|reason| format!("Can't write in {}: {reason}", folder.display()))?;
    let _lock = lock(&folder)?;
    Certificates::kept_in(&folder, for_browsers)
}

/// The credentials of computers that this person's desktops and service recognize.
fn recognized() -> Result<Kept, String> {
    kept("recognized", RECOGNIZED)
}

/// Those that people have started on the provider's page.
fn started() -> Result<Kept, String> {
    kept("sign-ins", Duration::from_secs(10 * 60))
}

fn kept(name: &str, lifetime: Duration) -> Result<Kept, String> {
    let folder = records::folder()?.join(".identity").join(name);
    system::make_private_folder(&folder)
        .map_err(|reason| format!("Can't write in {}: {reason}", folder.display()))?;
    Kept::new(folder, lifetime)
}

/// Makes someone sign in again on all their computers. Returns how many those are.
pub fn sign_out(name: &str) -> Result<usize, String> {
    let (people, owner) = (everyone()?, crate::desktop::account::own_name());
    let is_theirs = |one: &Recognized| {
        let known = people.know(&one.proven, &owner);
        known.name == name || known.identity == name
    };
    Ok(recognized()?.forget(is_theirs, 0))
}

fn now() -> u64 {
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    now.map_or(0, |now| now.as_secs())
}
