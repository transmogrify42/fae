//! Signs with the person's SSH keys, through OpenSSH's own programs. So keys in an agent and on security
//! keys work, and Fae never sees a private one. Nothing here connects over SSH.

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use std::path::{Path, PathBuf};
use std::process::{Output, Stdio};
use tokio::io::AsyncWriteExt;
use tokio::process::Command;

/// What a signature is for, so that it is useless for anything else.
const NAMESPACE: &str = "fae";

/// The keys that this person can sign with.
#[derive(Default)]
pub struct Signer {
    keys: Vec<Key>,
}

struct Key {
    /// As SSH writes it.
    public: Vec<u8>,
    /// The same as text, for `ssh-keygen`.
    line: String,
    /// None if only the agent has it.
    file: Option<PathBuf>,
}

impl Signer {
    /// Those of the agent come first, because it doesn't ask for a passphrase.
    pub async fn find() -> Self {
        let mut keys: Vec<Key> = Vec::new();
        let mut add = |text: &str, file: Option<&Path>| {
            for line in text.lines() {
                let public = line.split_whitespace().nth(1);
                let public = public.and_then(|public| STANDARD.decode(public).ok());
                let Some(public) = public else { continue };
                if !keys.iter().any(|key| key.public == public) {
                    keys.push(Key {
                        public,
                        line: line.to_owned(),
                        file: file.map(Path::to_owned),
                    });
                }
            }
        };
        let agent = Command::new("ssh-add")
            .arg("-L")
            .stdin(Stdio::null())
            .output();
        if let Ok(Output { status, stdout, .. }) = agent.await
            && status.success()
        {
            add(&String::from_utf8_lossy(&stdout), None);
        }
        let folder = std::env::home_dir().map(|home| home.join(".ssh"));
        let files = folder.and_then(|folder| std::fs::read_dir(folder).ok());
        for file in files
            .into_iter()
            .flatten()
            .flatten()
            .map(|file| file.path())
        {
            // Without its other half it is someone else's.
            let private = file.with_extension("");
            if file.extension().is_some_and(|end| end == "pub") && private.exists() {
                add(
                    &std::fs::read_to_string(&file).unwrap_or_default(),
                    Some(&private),
                );
            }
        }
        Self { keys }
    }

    pub fn keys(&self) -> Vec<u8> {
        fae_protocol::with_keys(self.keys.iter().map(|key| &key.public[..]))
    }

    pub async fn sign(&self, public: &[u8], text: &[u8]) -> Result<Vec<u8>, String> {
        let key = self.keys.iter().find(|key| key.public == public);
        let key = key.ok_or("The server asks for a key that you don't have")?;
        if let Some(file) = &key.file {
            return sign_with(file, text).await;
        }
        // The agent signs if there is only the public key.
        let name = format!("fae-key-{}.pub", std::process::id());
        let file = crate::kept::folder()?.join(name);
        std::fs::create_dir_all(crate::kept::folder()?)
            .and_then(|()| std::fs::write(&file, &key.line))
            .map_err(|reason| format!("Can't write {}: {reason}", file.display()))?;
        let signed = sign_with(&file, text).await;
        let _ = std::fs::remove_file(file);
        signed
    }
}

async fn sign_with(key: &Path, text: &[u8]) -> Result<Vec<u8>, String> {
    let problem = |reason: std::io::Error| format!("Can't run ssh-keygen: {reason}");
    let mut signing = Command::new("ssh-keygen")
        .args(["-Y", "sign", "-n", NAMESPACE, "-f"])
        .arg(key)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(problem)?;
    let mut input = signing.stdin.take().expect("it is piped");
    input.write_all(text).await.map_err(problem)?;
    drop(input);
    let signed = signing.wait_with_output().await.map_err(problem)?;
    if signed.status.success() {
        return Ok(signed.stdout);
    }
    let said = String::from_utf8_lossy(&signed.stderr);
    if said.contains("unknown option") || said.contains("illegal option") {
        return Err("this needs OpenSSH 8.1 or later on this computer".into());
    }
    let last = said.lines().rfind(|line| !line.trim().is_empty());
    Err(last.unwrap_or("ssh-keygen has failed").trim().to_owned())
}
