//! The key of a sealed history, encrypted for each device and each certificate that may open it. The
//! desktop only ever sees it like this.
//!
//! For keys on the curve P-256 that is HPKE, as in RFC 9180, and for RSA it is OAEP. The first part of
//! HPKE needs the private key, and some of those never leave a smart card. So that part comes from
//! outside, and the rest is here. `sealing.ts` does the same in browsers.

use crate::sealing::KeyBytes;
use aws_lc_rs::aead::{AES_256_GCM, Aad, LessSafeKey, Nonce, UnboundKey};
use aws_lc_rs::agreement::{ECDH_P256, PrivateKey, UnparsedPublicKey, agree};
use aws_lc_rs::digest::{SHA256, digest};
use aws_lc_rs::encoding::{AsBigEndian, EcPrivateKeyBin};
use aws_lc_rs::hmac::{self, HMAC_SHA256};
use aws_lc_rs::rsa::{OAEP_SHA256_MGF1SHA256, OaepPublicEncryptingKey, PublicEncryptingKey};

/// The points of P-256 have this length, and this first byte.
const POINT: usize = 65;
const IS_POINT: u8 = 4;

/// What HPKE calls the info. It keeps this apart from other things that someone's key is for.
const ABOUT: &[u8] = b"fae clipboard history";

/// Which algorithms these are: P-256 with SHA-256, and then SHA-256 and AES-256-GCM.
const KEM: &[u8] = b"KEM\x00\x10";
const SUITE: &[u8] = b"HPKE\x00\x10\x00\x01\x00\x02";

const UNKNOWN: &str = "This device or certificate has an unknown kind of key";

/// Encrypts it for whoever has the private key to this one: a point on P-256, or an RSA key as in a
/// certificate.
pub fn wrap(key: &KeyBytes, public: &[u8]) -> Result<Vec<u8>, String> {
    if public.len() != POINT || public[0] != IS_POINT {
        let public = PublicEncryptingKey::from_der(public).map_err(|_| UNKNOWN)?;
        let public = OaepPublicEncryptingKey::new(public).map_err(|_| UNKNOWN)?;
        let mut wrapped = vec![0; public.ciphertext_size()];
        let done = public.encrypt(&OAEP_SHA256_MGF1SHA256, key, &mut wrapped, None);
        return Ok(done.map_err(|_| UNKNOWN)?.to_vec());
    }
    let once = Device::make()?;
    let start = once.public()?;
    let shared = once.agree(public)?;
    let (cipher, nonce) = schedule(&shared, &start, public);
    let mut wrapped = key.to_vec();
    cipher
        .seal_in_place_append_tag(nonce, Aad::empty(), &mut wrapped)
        .map_err(|_| "Can't encrypt the key")?;
    Ok([start, wrapped].concat())
}

/// `agree` multiplies the private key with this point, and returns the first coordinate. This isn't
/// for RSA, which needs nothing but the private key.
pub fn unwrap(
    wrapped: &[u8],
    public: &[u8],
    agree: impl FnOnce(&[u8]) -> Result<Vec<u8>, String>,
) -> Result<KeyBytes, String> {
    const OTHER: &str = "The history's key is for another device";
    let (start, sealed) = wrapped.split_at_checked(POINT).ok_or(OTHER)?;
    let (cipher, nonce) = schedule(&agree(start)?, start, public);
    let mut key = sealed.to_vec();
    let key = cipher.open_in_place(nonce, Aad::empty(), &mut key);
    KeyBytes::try_from(&*key.map_err(|_| OTHER)?).map_err(|_| OTHER.into())
}

fn schedule(shared: &[u8], start: &[u8], public: &[u8]) -> (LessSafeKey, Nonce) {
    let first = extract(KEM, &[], b"eae_prk", shared);
    let shared: [u8; 32] = expand(KEM, &first, b"shared_secret", &[start, public].concat());
    let context = [
        // The basic mode, without a password.
        &[0][..],
        &extract(SUITE, &[], b"psk_id_hash", &[]),
        &extract(SUITE, &[], b"info_hash", ABOUT),
    ]
    .concat();
    let secret = extract(SUITE, &shared, b"secret", &[]);
    let key: [u8; 32] = expand(SUITE, &secret, b"key", &context);
    let nonce = expand(SUITE, &secret, b"base_nonce", &context);
    let key = UnboundKey::new(&AES_256_GCM, &key).expect("the key has the right length");
    let nonce = Nonce::assume_unique_for_key(nonce);
    (LessSafeKey::new(key), nonce)
}

/// With labels, as HPKE has them.
fn extract(suite: &[u8], salt: &[u8], label: &[u8], from: &[u8]) -> Vec<u8> {
    let salt = hmac::Key::new(HMAC_SHA256, salt);
    let all = [b"HPKE-v1", suite, label, from].concat();
    hmac::sign(&salt, &all).as_ref().to_vec()
}

/// No more than one hash long, which is enough for everything here.
fn expand<const LENGTH: usize>(
    suite: &[u8],
    from: &[u8],
    label: &[u8],
    about: &[u8],
) -> [u8; LENGTH] {
    let length = (LENGTH as u16).to_be_bytes();
    let all = [&length[..], b"HPKE-v1", suite, label, about, &[1]].concat();
    let whole = hmac::sign(&hmac::Key::new(HMAC_SHA256, from), &all);
    std::array::from_fn(|index| whole.as_ref()[index])
}

/// The key pair of one device.
pub struct Device(PrivateKey);

impl Device {
    pub fn make() -> Result<Self, String> {
        let key = PrivateKey::generate(&ECDH_P256).map_err(|_| "Can't make a key")?;
        Ok(Self(key))
    }

    /// The private key, for the system's keychain.
    pub fn secret(&self) -> Result<Vec<u8>, String> {
        let bytes: EcPrivateKeyBin = self.0.as_be_bytes().map_err(|_| "Can't read the key")?;
        Ok(bytes.as_ref().to_vec())
    }

    pub fn from_secret(secret: &[u8]) -> Option<Self> {
        Some(Self(PrivateKey::from_private_key(&ECDH_P256, secret).ok()?))
    }

    pub fn public(&self) -> Result<Vec<u8>, String> {
        let public = self.0.compute_public_key();
        Ok(public.map_err(|_| "Can't read the key")?.as_ref().to_vec())
    }

    fn agree(&self, point: &[u8]) -> Result<Vec<u8>, String> {
        let point = UnparsedPublicKey::new(&ECDH_P256, point);
        let wrong = "The other key is damaged".to_owned();
        agree(&self.0, point, wrong, |shared| Ok(shared.to_vec()))
    }

    pub fn unwrap(&self, wrapped: &[u8]) -> Result<KeyBytes, String> {
        unwrap(wrapped, &self.public()?, |point| self.agree(point))
    }
}

/// How a history calls a device or a certificate.
pub fn holder_id(public: &[u8]) -> String {
    let hash = digest(&SHA256, public);
    let start = hash.as_ref()[..16].iter();
    start.map(|byte| format!("{byte:02x}")).collect()
}

/// What someone compares on both devices, before one lets the other in. If a desktop put its own key in
/// the place of a device's, it would have to find one with the same code. That is too much work with
/// this many letters. None of them looks like another.
pub fn code(public: &[u8]) -> String {
    const LETTERS: &[u8; 32] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";
    let hash = digest(&SHA256, &[b"fae clipboard code", public].concat());
    let letters = hash.as_ref()[..12].iter();
    let letters: Vec<_> = letters
        .map(|byte| LETTERS[usize::from(byte % 32)])
        .collect();
    let parts = letters
        .chunks(4)
        .map(|part| str::from_utf8(part).expect("they are ASCII"));
    parts.collect::<Vec<_>>().join("-")
}

#[cfg(test)]
mod tests {
    use super::*;
    use aws_lc_rs::encoding::{AsDer, PublicKeyX509Der};
    use aws_lc_rs::rsa::{KeySize, OaepPrivateDecryptingKey, PrivateDecryptingKey};
    use rustls::crypto::aws_lc_rs::hpke::DH_KEM_P256_HKDF_SHA256_AES_256 as THEIRS;
    use rustls::crypto::hpke::{EncapsulatedSecret, Hpke, HpkePublicKey};

    const KEY: KeyBytes = [9; 32];

    #[test]
    fn only_the_device_that_it_is_for_can_open_it() {
        let device = Device::make().unwrap();
        let wrapped = wrap(&KEY, &device.public().unwrap()).unwrap();
        // As the keychain gives it back.
        let same = Device::from_secret(&device.secret().unwrap()).unwrap();
        assert_eq!(same.unwrap(&wrapped).unwrap(), KEY);
        assert!(Device::make().unwrap().unwrap(&wrapped).is_err());
        let mut damaged = wrapped;
        *damaged.last_mut().unwrap() ^= 1;
        assert!(device.unwrap(&damaged).is_err());
        assert!(device.unwrap(&[]).is_err());
    }

    /// Another implementation of HPKE understands this one, and the other way around.
    #[test]
    fn it_is_hpke() {
        let (public, secret) = THEIRS.generate_key_pair().unwrap();
        let wrapped = wrap(&KEY, &public.0).unwrap();
        let (start, sealed) = wrapped.split_at(POINT);
        let start = EncapsulatedSecret(start.to_vec());
        let opened = THEIRS.open(&start, ABOUT, &[], sealed, &secret).unwrap();
        assert_eq!(opened, KEY);

        let device = Device::make().unwrap();
        let public = HpkePublicKey(device.public().unwrap());
        let (start, sealed) = THEIRS.seal(ABOUT, &[], &KEY, &public).unwrap();
        let wrapped = [start.0, sealed].concat();
        assert_eq!(device.unwrap(&wrapped).unwrap(), KEY);
    }

    #[test]
    fn rsa_works_too() {
        let secret = PrivateDecryptingKey::generate(KeySize::Rsa2048).unwrap();
        let public: PublicKeyX509Der = secret.public_key().as_der().unwrap();
        let wrapped = wrap(&KEY, public.as_ref()).unwrap();
        let secret = OaepPrivateDecryptingKey::new(secret).unwrap();
        let mut key = vec![0; secret.min_output_size()];
        let key = secret.decrypt(&OAEP_SHA256_MGF1SHA256, &wrapped, &mut key, None);
        assert_eq!(key.unwrap(), KEY);
        assert!(wrap(&KEY, b"nonsense").is_err());
    }

    #[test]
    fn a_code_is_easy_to_compare() {
        let code = code(b"one");
        assert_eq!(code.len(), 14);
        assert_ne!(code, super::code(b"two"));
    }
}
