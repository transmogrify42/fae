//! SSH keys as identities. Nothing here connects over SSH.

use fae_protocol::link::Fingerprint;
use ssh_key::{PublicKey, SshSig};

/// What a signature is for, so that it is useless for anything else.
const NAMESPACE: &str = "fae";

/// Reads one from a line, as in `authorized_keys` without options, or a file ending in `.pub`.
pub fn read(line: &str) -> Result<PublicKey, String> {
    let key = PublicKey::from_openssh(line.trim());
    key.map_err(|_| "That is no public SSH key. It starts like ssh-ed25519 or ssh-rsa".into())
}

/// The keys that let someone sign in to an account with SSH, for a choice.
pub fn authorized(text: &str) -> Vec<PublicKey> {
    // Lines with options have them for a reason, so they don't count.
    let lines = text.lines().filter(|line| !line.starts_with('#'));
    lines.filter_map(|line| read(line).ok()).collect()
}

/// The form in which clients name them.
pub fn bytes(key: &PublicKey) -> Vec<u8> {
    key.to_bytes().unwrap_or_default()
}

/// What people compare, and what they called it.
pub fn describe(key: &PublicKey) -> String {
    let kind = key.algorithm();
    let hash = key.fingerprint(ssh_key::HashAlg::Sha256);
    match key.comment() {
        "" => format!("{kind} {hash}"),
        comment => comment.to_owned(),
    }
}

/// What has to be signed. The certificate is the one that each side knows, so nobody in between can
/// pass a signature on.
pub fn message(certificate: &Fingerprint, challenge: &[u8]) -> Vec<u8> {
    [certificate, challenge].concat()
}

pub fn is_right(
    key: &PublicKey,
    signature: &[u8],
    certificate: &Fingerprint,
    challenge: &[u8],
) -> bool {
    SshSig::from_pem(signature).is_ok_and(|signature| {
        let message = message(certificate, challenge);
        key.verify(NAMESPACE, &message, &signature).is_ok()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;

    /// `ssh-keygen` signs in the client too.
    #[test]
    fn signatures_only_fit_what_was_signed() {
        let folder = std::env::temp_dir().join(format!("fae-ssh-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        for kind in ["ed25519", "ecdsa", "rsa"] {
            let file = folder.join(kind);
            let made = Command::new("ssh-keygen")
                .args(["-q", "-N", "", "-C", "jdf@laptop", "-t", kind, "-f"])
                .arg(&file)
                .status();
            // Not every computer has it.
            if !made.is_ok_and(|made| made.success()) {
                return;
            }
            let (here, elsewhere) = ([1; 32], [2; 32]);
            let text = folder.join("text");
            std::fs::write(&text, message(&here, b"once")).unwrap();
            let signed = Command::new("ssh-keygen")
                .args(["-q", "-Y", "sign", "-n", NAMESPACE, "-f"])
                .args([&file, &text])
                .status();
            if !signed.is_ok_and(|signed| signed.success()) {
                return;
            }
            let signature = std::fs::read(folder.join("text.sig")).unwrap();
            let public = std::fs::read_to_string(file.with_extension("pub")).unwrap();
            let key = read(&public).unwrap();
            assert_eq!(describe(&key), "jdf@laptop");
            assert!(is_right(&key, &signature, &here, b"once"), "{kind}");
            assert!(!is_right(&key, &signature, &elsewhere, b"once"));
            assert!(!is_right(&key, &signature, &here, b"twice"));
            std::fs::remove_file(folder.join("text.sig")).unwrap();
        }
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn only_plain_lines_count() {
        let key =
            "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIOMqqnkVzrm0SdG6UOoqKLsabgH5C9okWi0dh2l9GKJl a@b";
        let text = format!("# mine\n{key}\ncommand=\"x\" {key}\n\nnonsense\n");
        assert_eq!(authorized(&text).len(), 1);
    }
}
