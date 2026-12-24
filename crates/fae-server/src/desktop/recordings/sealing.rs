//! The keys of a recording. Each piece has its own, and whoever deletes old pieces can't get
//! their keys back.

use aws_lc_rs::aead::{AES_256_GCM, Aad, LessSafeKey, NONCE_LEN, Nonce, UnboundKey};
use aws_lc_rs::{hmac, rand};
use std::sync::{Arc, Mutex};

type Secret = [u8; 32];

/// How many pieces a recording can have. Finding the key of the last one takes a moment then.
pub const MOST_PIECES: u64 = 10_000_000;

/// What the file with a recording's keys has.
#[derive(Clone)]
pub struct Keys {
    /// For what the recording is about.
    about: Secret,
    /// The oldest piece that is still there.
    first: u64,
    /// Leads to the key of that piece and to all later ones.
    chain: Secret,
    /// The last link that someone needed, and its number. Most read one piece after the other, and
    /// a long recording would take ever longer from the first one.
    last: Arc<Mutex<(u64, Secret)>>,
}

impl Keys {
    pub fn new() -> Result<Self, String> {
        let mut secrets = [0; 64];
        rand::fill(&mut secrets).map_err(|_| "Can't make a key")?;
        let (about, chain) = secrets.split_at(32);
        let half = |secret: &[u8]| secret.try_into().expect("this is half of it");
        Ok(Self::from(half(about), 0, half(chain)))
    }

    fn from(about: Secret, first: u64, chain: Secret) -> Self {
        Self {
            about,
            first,
            chain,
            last: Arc::new(Mutex::new((first, chain))),
        }
    }

    pub fn read(bytes: &[u8]) -> Option<Self> {
        let (about, rest) = bytes.split_first_chunk()?;
        let (first, chain) = rest.split_first_chunk()?;
        let first = u64::from_le_bytes(*first);
        Some(Self::from(*about, first, chain.try_into().ok()?))
    }

    pub fn bytes(&self) -> Vec<u8> {
        [&self.about[..], &self.first.to_le_bytes(), &self.chain].concat()
    }

    /// Fails for a piece that is gone.
    pub fn piece(&self, number: u64) -> Option<Seal> {
        let chain = self.chain_at(number)?;
        Some(Seal::new(&derive(&chain, b"piece")))
    }

    /// For what was on the screen in that piece.
    pub fn notes(&self, number: u64) -> Option<Seal> {
        let chain = self.chain_at(number)?;
        Some(Seal::new(&derive(&chain, b"notes")))
    }

    /// Gives up the keys of all pieces before this one.
    pub fn forget_before(&mut self, number: u64) {
        if let Some(chain) = self.chain_at(number) {
            *self = Self::from(self.about, number, chain);
        }
    }

    fn chain_at(&self, number: u64) -> Option<Secret> {
        let from_first = number.checked_sub(self.first)?;
        let mut last = self.last.lock().expect("nothing panics with it");
        let (steps, mut chain) = match number.checked_sub(last.0) {
            Some(steps) => (steps, last.1),
            None => (from_first, self.chain),
        };
        (0..steps.min(MOST_PIECES)).for_each(|_| chain = derive(&chain, b"next"));
        *last = (number, chain);
        Some(chain)
    }

    pub fn seal_about(&self, about: &[u8]) -> Result<Vec<u8>, String> {
        let mut nonce = [0; NONCE_LEN];
        rand::fill(&mut nonce).map_err(|_| "Can't make a key")?;
        let mut sealed = nonce.to_vec();
        sealed.extend(Seal::new(&self.about).close_with(nonce, about.to_vec()));
        Ok(sealed)
    }

    pub fn open_about(&self, sealed: &[u8]) -> Option<Vec<u8>> {
        let (nonce, sealed) = sealed.split_first_chunk()?;
        Seal::new(&self.about).open_with(*nonce, sealed)
    }
}

fn derive(chain: &Secret, what: &[u8]) -> Secret {
    let tag = hmac::sign(&hmac::Key::new(hmac::HMAC_SHA256, chain), what);
    tag.as_ref().try_into().expect("SHA-256 has 32 bytes")
}

/// Encrypts the parts of one piece. They only open in the same order.
pub struct Seal {
    key: LessSafeKey,
    parts: u64,
}

impl Seal {
    fn new(key: &Secret) -> Self {
        let key = UnboundKey::new(&AES_256_GCM, key).expect("the key has the right size");
        Self {
            key: LessSafeKey::new(key),
            parts: 0,
        }
    }

    /// Each key belongs to one piece, so a number is enough to never use a nonce twice.
    fn next(&mut self) -> [u8; NONCE_LEN] {
        let mut nonce = [0; NONCE_LEN];
        nonce[..8].copy_from_slice(&self.parts.to_le_bytes());
        self.parts += 1;
        nonce
    }

    pub fn close(&mut self, part: Vec<u8>) -> Vec<u8> {
        let nonce = self.next();
        self.close_with(nonce, part)
    }

    pub fn open(&mut self, sealed: &[u8]) -> Option<Vec<u8>> {
        let nonce = self.next();
        self.open_with(nonce, sealed)
    }

    fn close_with(&self, nonce: [u8; NONCE_LEN], mut part: Vec<u8>) -> Vec<u8> {
        let nonce = Nonce::assume_unique_for_key(nonce);
        let sealed = self
            .key
            .seal_in_place_append_tag(nonce, Aad::empty(), &mut part);
        sealed.expect("a part is far from too large");
        part
    }

    fn open_with(&self, nonce: [u8; NONCE_LEN], sealed: &[u8]) -> Option<Vec<u8>> {
        let nonce = Nonce::assume_unique_for_key(nonce);
        let mut sealed = sealed.to_vec();
        let opened = self.key.open_in_place(nonce, Aad::empty(), &mut sealed);
        let length = opened.ok()?.len();
        sealed.truncate(length);
        Some(sealed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_was_forgotten_stays_closed() {
        let mut keys = Keys::new().unwrap();
        let sealed: Vec<_> = (0..5)
            .map(|number| keys.piece(number).unwrap().close(vec![number as u8; 9]))
            .collect();
        keys.forget_before(3);
        let kept = Keys::read(&keys.bytes()).unwrap();
        assert!((0..3).all(|number| kept.piece(number).is_none()));
        // Its number doesn't help either.
        let pretend = Keys::from(kept.about, 0, kept.chain);
        assert!(pretend.piece(0).unwrap().open(&sealed[0]).is_none());
        for number in 3..5 {
            let opened = kept.piece(number).unwrap().open(&sealed[number as usize]);
            assert_eq!(opened, Some(vec![number as u8; 9]));
        }
    }

    #[test]
    fn parts_open_only_in_order() {
        let keys = Keys::new().unwrap();
        let mut seal = keys.piece(0).unwrap();
        let [first, second] = [b"one", b"two"].map(|part| seal.close(part.to_vec()));
        assert_eq!(keys.piece(0).unwrap().open(&second), None);
        let mut seal = keys.piece(0).unwrap();
        assert_eq!(seal.open(&first).unwrap(), b"one");
        assert_eq!(seal.open(&second).unwrap(), b"two");
    }
}
