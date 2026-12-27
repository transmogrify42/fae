//! Keeps the secrets for coming back in the system's keychain, so that a computer recognizes this one
//! and doesn't ask again.
//!
//! This is a convenience. Without a keychain, everything else still works.

use fae_protocol::link::{Fingerprint, Place};
use fae_protocol::names::SERVICE;
use keyring::Entry;

/// There is one entry for each place, so that old desktops don't pile up.
fn entry(place: &str) -> Option<Entry> {
    Entry::new("Fae", place).ok()
}

/// What to call the place where someone has signed in. Everything that one person runs on a computer
/// recognizes them with the same secret, whatever the port.
pub fn with_account(place: &Place, account: Option<&str>) -> String {
    let place = match place.port {
        SERVICE => place.to_string(),
        _ => place.computer.clone(),
    };
    match account {
        Some(account) => format!("{account} at {place}"),
        None => format!("at {place}"),
    }
}

/// The certificate that the other side had, and the secret for it. The keychain may first ask the
/// person to unlock it.
pub fn recall(place: &str) -> Option<(Fingerprint, Vec<u8>)> {
    let kept = entry(place)?.get_secret().ok()?;
    let (certificate, secret) = kept.split_first_chunk::<{ size_of::<Fingerprint>() }>()?;
    Some((*certificate, secret.to_vec()))
}

/// For when the desktop is no longer in the list of recent ones, so that nothing is left behind.
/// Returns at once, as `keep` does.
pub fn forget(place: String) {
    std::thread::spawn(move || entry(&place)?.delete_credential().ok());
}

/// Returns at once, because the keychain may first ask the person to unlock it.
pub fn keep(place: String, certificate: &Fingerprint, secret: &[u8]) {
    let kept = [certificate, secret].concat();
    std::thread::spawn(move || entry(&place)?.set_secret(&kept).ok());
}

/// The key of this computer, for clipboard histories that only their owner can open.
const DEVICE: &str = "this computer's key";

pub fn device_key() -> Option<Vec<u8>> {
    entry(DEVICE)?.get_secret().ok()
}

/// Waits, because a history would be lost without it.
pub fn keep_device_key(key: &[u8]) {
    if let Some(entry) = entry(DEVICE) {
        let _ = entry.set_secret(key);
    }
}
