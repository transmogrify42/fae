//! The secrets that let someone in over the network: links, which work once, and tokens,
//! with which a client that was let in can come back.
//!
//! Each is an empty file in the desktop's folder, which only its owner can open. The
//! name is a hash, so the files don't give the secrets away.

use super::records::Record;
use aws_lc_rs::digest::{SHA256, digest};
use fae_protocol::link::Secret;
use std::fs;
use std::path::PathBuf;
use std::time::Duration;

/// How long links and tokens can be used. For a token this starts again whenever it is
/// used, and when that connection ends.
const VALID: Duration = Duration::from_secs(24 * 60 * 60);

pub struct Keys {
    record: Record,
}

impl Keys {
    pub fn new(record: Record) -> Self {
        Self { record }
    }

    /// Makes all links and tokens useless.
    pub fn forget_all(&self) -> Result<(), String> {
        let problem = |reason| format!("Can't remove old links: {reason}");
        for file in fs::read_dir(&self.record.folder)
            .map_err(problem)?
            .flatten()
        {
            let name = file.file_name();
            let name = name.to_string_lossy();
            if name.starts_with("link-") || name.starts_with("token-") {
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
