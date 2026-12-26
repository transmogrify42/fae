//! What a gateway writes about someone who has signed in there, so that a server lets them in. Only
//! root has the gateway's key. A note counts for one server, once, and for a minute.

use super::accounts::{self, Identity};
use super::orders::Order;
use super::pools::Pool;
use super::{STATE, now};
use crate::desktop::certificates::hash_of;
use crate::identity::kept::{Kept, make_secret};
use aws_lc_rs::signature::{ED25519, Ed25519KeyPair, KeyPair, UnparsedPublicKey};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use fae_protocol::link::Fingerprint;
use serde::{Deserialize, Serialize};
use std::fs::{self, OpenOptions};
use std::io::{ErrorKind, Write};
use std::net::IpAddr;
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;
use std::time::Duration;

const KEY: &str = "/etc/fae/gateway.key";

/// Whom a server trusts.
const TRUSTED: &str = "/etc/fae/gateways.toml";

/// In seconds.
const LIFETIME: u64 = 60;

/// How much the clocks of two computers can differ.
const SKEW: u64 = 60;

const SIGNATURE: usize = 64;

#[derive(Debug, Serialize, Deserialize)]
pub struct Note {
    /// The fingerprint of the server that it is for.
    server: Fingerprint,
    /// In seconds.
    since: u64,
    /// Makes each one different.
    number: Vec<u8>,
    pub identity: Identity,
    /// Where the person is.
    pub address: IpAddr,
    /// What they want as an administrator, instead of signing in. The gateway has decided that they
    /// may.
    pub order: Option<Order>,
    /// The kinds of desktops that they can start there. None if the gateway has no kinds.
    #[serde(default)]
    pub pools: Option<Vec<Pool>>,
}

/// A gateway's key.
pub struct Key(Ed25519KeyPair);

impl Key {
    /// Makes one if there is none. Only root can.
    pub fn load() -> Result<Self, String> {
        Self::kept_in(Path::new(KEY))
    }

    fn kept_in(file: &Path) -> Result<Self, String> {
        let problem =
            |reason: &dyn std::fmt::Display| format!("Can't use {}: {reason}", file.display());
        let bytes = match fs::read(file) {
            Ok(bytes) => bytes,
            Err(reason) if reason.kind() == ErrorKind::NotFound => {
                let pair = Ed25519KeyPair::generate().map_err(|reason| problem(&reason))?;
                let made = pair.to_pkcs8v1().map_err(|reason| problem(&reason))?;
                let mut options = OpenOptions::new();
                fs::create_dir_all(file.parent().expect("it is in a folder"))
                    .and_then(|()| options.write(true).create_new(true).mode(0o600).open(file))
                    .and_then(|mut file| file.write_all(made.as_ref()))
                    .map_err(|reason| problem(&reason))?;
                made.as_ref().to_vec()
            }
            Err(reason) => return Err(problem(&reason)),
        };
        Ed25519KeyPair::from_pkcs8(&bytes)
            .map(Self)
            .map_err(|reason| problem(&reason))
    }

    /// What servers know this gateway by.
    pub fn public(&self) -> String {
        URL_SAFE_NO_PAD.encode(self.0.public_key())
    }

    pub fn write(
        &self,
        server: Fingerprint,
        identity: &Identity,
        address: IpAddr,
        order: Option<&Order>,
        pools: Option<Vec<Pool>>,
    ) -> Result<Vec<u8>, String> {
        let note = Note {
            server,
            since: now(),
            number: make_secret()?,
            identity: identity.clone(),
            address,
            order: order.cloned(),
            pools,
        };
        let text = serde_json::to_vec(&note).map_err(|reason| reason.to_string())?;
        Ok([self.0.sign(&text).as_ref(), &text].concat())
    }
}

/// The gateways that a server trusts.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Trusted {
    keys: Vec<String>,
}

impl Trusted {
    /// None if this isn't behind a gateway.
    pub fn load() -> Result<Option<Self>, String> {
        accounts::load(Path::new(TRUSTED), |trusted: &Self| {
            trusted
                .keys
                .iter()
                .try_for_each(|key| read_key(key).map(drop))
        })
    }

    /// Trusts another one from now on.
    pub fn add(key: &str) -> Result<(), String> {
        read_key(key)?;
        let mut keys = Self::load()?.map_or(Vec::new(), |trusted| trusted.keys);
        if keys.iter().any(|known| known == key) {
            return Ok(());
        }
        keys.push(key.to_owned());
        let text = format!(
            "# The gateways that can sign people in here. Each can say that someone is anyone but root.\n\
             keys = {keys:?}\n"
        );
        let file = Path::new(TRUSTED);
        fs::create_dir_all(file.parent().expect("it is in a folder"))
            .and_then(|()| fs::write(file, text))
            .map_err(|reason| format!("Can't write {TRUSTED}: {reason}"))
    }

    /// Reads a note for this server.
    pub fn read(&self, note: &[u8], own: Fingerprint) -> Result<Note, String> {
        let used = Kept::new(
            Path::new(STATE).join("notes"),
            Duration::from_secs(LIFETIME + 2 * SKEW),
        )?;
        self.read_once(note, own, now(), &used)
    }

    fn read_once(
        &self,
        note: &[u8],
        own: Fingerprint,
        now: u64,
        used: &Kept,
    ) -> Result<Note, String> {
        let (signature, text) = note
            .split_at_checked(SIGNATURE)
            .ok_or("The note is damaged")?;
        let is_right = |key: &String| {
            let key = read_key(key).unwrap_or_default();
            UnparsedPublicKey::new(&ED25519, key)
                .verify(text, signature)
                .is_ok()
        };
        if !self.keys.iter().any(is_right) {
            return Err("This server doesn't trust that gateway".into());
        }
        let note: Note = serde_json::from_slice(text).map_err(|reason| reason.to_string())?;
        if note.server != own {
            return Err("The note is for another server".into());
        }
        if now > note.since + LIFETIME + SKEW || now + SKEW < note.since {
            return Err("The note is too old, or the clocks of the servers differ".into());
        }
        // This fails if it is there already.
        used.keep(&note.number, &())
            .map_err(|_| "The note has been used already")?;
        Ok(note)
    }
}

fn read_key(key: &str) -> Result<Vec<u8>, String> {
    let bytes = URL_SAFE_NO_PAD.decode(key).ok();
    let bytes = bytes.filter(|bytes| bytes.len() == 32);
    bytes.ok_or_else(|| format!("{key} isn't the key of a gateway"))
}

/// The fingerprint of the service on this computer, which keeps its certificate in this folder.
pub fn own_fingerprint(folder: &Path) -> Result<Fingerprint, String> {
    let file = folder.join("certificate.der");
    let certificate = fs::read(&file).map_err(|reason| {
        format!(
            "Can't read {}: {reason}. Has the service started yet?",
            file.display()
        )
    })?;
    Ok(hash_of(&certificate))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_note_counts_once_and_only_where_it_should() {
        let folder = std::env::temp_dir().join(format!("fae-notes-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let used = Kept::new(folder.join("used"), Duration::from_secs(600)).unwrap();
        let file = folder.join("gateway.key");
        let key = Key::kept_in(&file).unwrap();
        assert_eq!(Key::kept_in(&file).unwrap().public(), key.public());
        let other = Key::kept_in(&folder.join("other.key")).unwrap();
        let trusted = Trusted {
            keys: vec![key.public()],
        };
        let zoe = Identity {
            person: "zo\u{eb}@example.com".into(),
            groups: vec!["3d".into()],
            account: "zoe".into(),
            picture: None,
            is_managed: true,
        };
        let address = "10.0.0.7".parse().unwrap();
        let write = |key: &Key| key.write([1; 32], &zoe, address, None, None).unwrap();
        let read = |note: &[u8], own, now| trusted.read_once(note, own, now, &used);

        let note = write(&key);
        assert!(read(&note, [2; 32], now()).is_err());
        assert!(read(&note, [1; 32], now() + 1000).is_err());
        assert!(read(&note, [1; 32], now() - 1000).is_err());
        let found = read(&note, [1; 32], now()).unwrap();
        assert_eq!((found.identity, found.address), (zoe.clone(), address));
        assert!(read(&note, [1; 32], now()).is_err());

        assert!(read(&write(&other), [1; 32], now()).is_err());
        let mut changed = write(&key);
        *changed.last_mut().unwrap() ^= 1;
        assert!(read(&changed, [1; 32], now()).is_err());
        assert!(read(&[], [1; 32], now()).is_err());
        fs::remove_dir_all(folder).unwrap();
    }
}
