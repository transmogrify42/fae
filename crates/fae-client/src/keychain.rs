//! Keeps the secret for coming back to a desktop in the system's keychain, so that its link
//! works again after the window was closed.
//!
//! This is a convenience. Without a keychain, everything else still works.

use fae_protocol::link::{Fingerprint, Link, Place};
use keyring::Entry;

/// There is one entry for each place, so that old desktops don't pile up.
fn entry(place: &Place) -> Option<Entry> {
    Entry::new("Fae", &place.to_string()).ok()
}

/// The token for the desktop that this link leads to.
pub fn recall(link: &Link) -> Option<Vec<u8>> {
    let kept = entry(&link.place)?.get_secret().ok()?;
    let (desktop, token) = kept.split_first_chunk::<{ size_of::<Fingerprint>() }>()?;
    // An older desktop may have used the same port.
    (*desktop == link.fingerprint).then(|| token.to_vec())
}

/// For when the desktop is no longer in the list of recent ones, so that nothing is left behind.
/// Returns at once, as `keep` does.
pub fn forget(link: Link) {
    std::thread::spawn(move || entry(&link.place)?.delete_credential().ok());
}

/// Returns at once, because the keychain may first ask the person to unlock it.
pub fn keep(link: &Link, token: &[u8]) {
    let place = link.place.clone();
    let kept = [&link.fingerprint, token].concat();
    std::thread::spawn(move || entry(&place)?.set_secret(&kept).ok());
}
