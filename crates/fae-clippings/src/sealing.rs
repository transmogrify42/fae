//! Encrypts the parts of a history, with AES-256-GCM. Each part has a fresh nonce in front of it, and only
//! opens under its own name, so that nobody can put one in the place of another.

use crate::face::Thing;
use aws_lc_rs::aead::{AES_256_GCM, Aad, LessSafeKey, NONCE_LEN, Nonce, UnboundKey};
use aws_lc_rs::hkdf::{HKDF_SHA256, KeyType, Salt};
use aws_lc_rs::{hmac, rand};
use fae_protocol::{Kind, Piece};

pub type KeyBytes = [u8; 32];

/// What a history is encrypted with.
pub struct Key {
    seal: LessSafeKey,
    ids: hmac::Key,
}

struct Length;

impl KeyType for Length {
    fn len(&self) -> usize {
        size_of::<KeyBytes>()
    }
}

impl Key {
    pub fn make() -> Result<KeyBytes, String> {
        let mut key = KeyBytes::default();
        rand::fill(&mut key).map_err(|_| "Can't make a key")?;
        Ok(key)
    }

    /// Two keys come out of one, because each should only do one thing.
    pub fn new(key: &KeyBytes) -> Self {
        let first = Salt::new(HKDF_SHA256, &[]).extract(key);
        let derive = |what: &[u8]| {
            let mut key = KeyBytes::default();
            let what = [what];
            let made = first.expand(&what, Length);
            let filled = made.and_then(|made| made.fill(&mut key));
            filled.expect("this is a length that HKDF has");
            key
        };
        let seal = UnboundKey::new(&AES_256_GCM, &derive(b"fae clipboard seal"));
        Self {
            seal: LessSafeKey::new(seal.expect("the key has the right size")),
            ids: hmac::Key::new(hmac::HMAC_SHA256, &derive(b"fae clipboard id")),
        }
    }

    /// The same content always has the same one. It says nothing to those without the key.
    pub fn id(&self, things: &[Thing]) -> String {
        let mut id = hmac::Context::with_key(&self.ids);
        for (kind, data) in things {
            id.update(match kind {
                Kind::Text => b"t",
                Kind::RichText => b"r",
                Kind::Image => b"i",
            });
            id.update(&(data.len() as u64).to_le_bytes());
            id.update(data);
        }
        let id = id.sign();
        id.as_ref()[..16]
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect()
    }

    pub fn seal(&self, piece: Piece, id: &str, data: &[u8]) -> Result<Vec<u8>, String> {
        let mut nonce = [0; NONCE_LEN];
        rand::fill(&mut nonce).map_err(|_| "Can't make a nonce")?;
        let mut sealed = Vec::with_capacity(data.len() + 64);
        sealed.extend(nonce);
        sealed.extend(data);
        let tag = self.seal.seal_in_place_separate_tag(
            Nonce::assume_unique_for_key(nonce),
            Aad::from(name(piece, id)),
            &mut sealed[NONCE_LEN..],
        );
        sealed.extend(tag.map_err(|_| "This is too large to encrypt")?.as_ref());
        Ok(sealed)
    }

    /// None if someone has changed it, or if it has another key.
    pub fn open(&self, piece: Piece, id: &str, sealed: &[u8]) -> Option<Vec<u8>> {
        let (nonce, sealed) = sealed.split_first_chunk()?;
        let nonce = Nonce::assume_unique_for_key(*nonce);
        let mut data = sealed.to_vec();
        let opened = self
            .seal
            .open_in_place(nonce, Aad::from(name(piece, id)), &mut data);
        let length = opened.ok()?.len();
        data.truncate(length);
        Some(data)
    }
}

fn name(piece: Piece, id: &str) -> String {
    let piece = match piece {
        Piece::Face => "face",
        Piece::Body => "body",
        Piece::Icon => "icon",
        Piece::Group => "group",
    };
    format!("{piece} {id}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_part_only_opens_in_its_own_place() {
        let key = Key::new(&[7; 32]);
        let sealed = key.seal(Piece::Face, "a", b"hello").unwrap();
        assert_eq!(key.open(Piece::Face, "a", &sealed).unwrap(), b"hello");
        assert_eq!(key.open(Piece::Body, "a", &sealed), None);
        assert_eq!(key.open(Piece::Face, "b", &sealed), None);
        assert_eq!(Key::new(&[8; 32]).open(Piece::Face, "a", &sealed), None);
        for at in 0..sealed.len() {
            let mut wrong = sealed.clone();
            wrong[at] ^= 1;
            assert_eq!(key.open(Piece::Face, "a", &wrong), None);
        }
        assert_eq!(key.open(Piece::Face, "a", b"short"), None);
        assert_ne!(key.seal(Piece::Face, "a", b"hello").unwrap(), sealed);
    }

    /// The page has the same numbers in its test.
    #[test]
    fn ids_and_keys_are_those_of_the_page() {
        let key = Key::new(&[7; 32]);
        let things = [
            (Kind::Text, b"hello".to_vec()),
            (Kind::RichText, b"<b>hello".to_vec()),
        ];
        assert_eq!(key.id(&things), "682285adf130d38247bb04f0143f5a4d");
        let nonce = [1; 12];
        let mut data = b"hello".to_vec();
        let aad = Aad::from(name(Piece::Face, "a"));
        (key.seal)
            .seal_in_place_append_tag(Nonce::assume_unique_for_key(nonce), aad, &mut data)
            .unwrap();
        let data: String = data.iter().map(|byte| format!("{byte:02x}")).collect();
        assert_eq!(data, "2887389bfbe2c32abaedc5816be8f699bea563ac26");
    }
}
