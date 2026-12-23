//! Lets people come back for a while without signing in again.

use crate::desktop::certificates::hash_of;
use serde::{Deserialize, Serialize};
use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

/// After this long without use, they have to sign in again.
const LIFETIME: Duration = Duration::from_secs(24 * 60 * 60);

/// A file for each token has the account that it is for. Its name is the token's hash, so
/// the files don't help anyone who can read them.
pub struct Tokens {
    folder: PathBuf,
}

#[derive(Serialize, Deserialize)]
struct Kept {
    account: String,
    /// Another account could get the same name later.
    uid: u32,
}

impl Tokens {
    pub fn new(folder: &Path) -> Result<Self, String> {
        let folder = folder.join("tokens");
        let problem = |reason| format!("Can't use {}: {reason}", folder.display());
        fs::create_dir_all(&folder).map_err(problem)?;
        Ok(Self { folder })
    }

    pub fn make(&self, account: &str, uid: u32) -> Result<Vec<u8>, String> {
        self.sweep();
        let mut token = vec![0; 32];
        rustix::rand::getrandom(&mut token, rustix::rand::GetRandomFlags::empty())
            .map_err(|reason| format!("Can't make a token: {reason}"))?;
        let kept = Kept {
            account: account.into(),
            uid,
        };
        let text = serde_json::to_vec(&kept).map_err(|reason| reason.to_string())?;
        let mut options = OpenOptions::new();
        options.write(true).create_new(true).mode(0o600);
        let file = options.open(self.file(&token));
        file.and_then(|mut file| file.write_all(&text))
            .map_err(|reason| format!("Can't keep a token: {reason}"))?;
        Ok(token)
    }

    /// Returns the account and its number. This also counts as using it.
    pub fn find(&self, token: &[u8]) -> Option<(String, u32)> {
        self.sweep();
        let path = self.file(token);
        let kept: Kept = serde_json::from_slice(&fs::read(&path).ok()?).ok()?;
        let file = File::options().write(true).open(path).ok()?;
        file.set_modified(SystemTime::now()).ok()?;
        Some((kept.account, kept.uid))
    }

    fn file(&self, token: &[u8]) -> PathBuf {
        let hash = hash_of(token);
        let name: String = hash.iter().map(|byte| format!("{byte:02x}")).collect();
        self.folder.join(name)
    }

    /// Removes old ones.
    fn sweep(&self) {
        let files = fs::read_dir(&self.folder).into_iter().flatten().flatten();
        for file in files {
            let used = file.metadata().and_then(|about| about.modified());
            let is_old = used.is_ok_and(|used| used.elapsed().is_ok_and(|age| age > LIFETIME));
            if is_old {
                let _ = fs::remove_file(file.path());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokens_work_for_a_while() {
        let folder = std::env::temp_dir().join(format!("fae-tokens-{}", std::process::id()));
        let tokens = Tokens::new(&folder).unwrap();
        let token = tokens.make("jdf", 1000).unwrap();
        assert_eq!(tokens.find(&token), Some(("jdf".into(), 1000)));
        for wrong in [&[][..], &token[1..], &[7; 32]] {
            assert_eq!(tokens.find(wrong), None);
        }
        let file = File::options()
            .write(true)
            .open(tokens.file(&token))
            .unwrap();
        file.set_modified(SystemTime::now() - LIFETIME - Duration::from_secs(5))
            .unwrap();
        assert_eq!(tokens.find(&token), None);
        fs::remove_dir_all(folder).unwrap();
    }
}
