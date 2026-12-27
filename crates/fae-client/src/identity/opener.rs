//! Opening what is encrypted for a certificate: the key of a clipboard history. Certificates in files
//! and on smart cards can do that if they say so. macOS and Windows only lend theirs for signing.

use super::{CardKey, Kind};
use aws_lc_rs::agreement::{ECDH_P256, PrivateKey, UnparsedPublicKey, agree};
use aws_lc_rs::encoding::AsDer;
use aws_lc_rs::rsa::{KeyPair, OAEP_SHA256_MGF1SHA256, OaepPrivateDecryptingKey};
use aws_lc_rs::rsa::{PrivateDecryptingKey, PublicEncryptingKey};
use cryptoki::mechanism::elliptic_curve::{EcKdf, Ecdh1DeriveParams};
use cryptoki::mechanism::rsa::{PkcsMgfType, PkcsOaepParams, PkcsOaepSource};
use cryptoki::mechanism::{Mechanism, MechanismType};
use cryptoki::object::{Attribute, AttributeType, KeyType, ObjectClass};
use fae_clippings::KeyBytes;
use rustls::pki_types::PrivateKeyDer;
use std::fmt;
use x509_parser::certificate::X509Certificate;
use x509_parser::prelude::FromDer;

const OTHER: &str = "The history's key is for another certificate";

/// The private key of a certificate.
pub struct Opener {
    /// As in the certificate: a point on P-256, or an RSA key.
    pub public: Vec<u8>,
    /// Whose it is.
    pub name: String,
    key: Key,
}

enum Key {
    Curve(PrivateKey),
    Rsa(OaepPrivateDecryptingKey),
    Card(CardKey),
}

impl Opener {
    /// None if it can only sign.
    pub fn from_file(certificate: &[u8], secret: &PrivateKeyDer) -> Option<Self> {
        let key = match Kind::of(certificate)? {
            Kind::P256 => {
                let secret = secret.secret_der();
                Key::Curve(PrivateKey::from_private_key_der(&ECDH_P256, secret).ok()?)
            }
            Kind::Rsa => {
                let pair = match secret {
                    PrivateKeyDer::Pkcs1(secret) => KeyPair::from_der(secret.secret_pkcs1_der()),
                    secret => KeyPair::from_pkcs8(secret.secret_der()),
                };
                let secret = pair.ok()?.as_der().ok()?;
                let key = PrivateDecryptingKey::from_pkcs8(secret.as_ref()).ok()?;
                Key::Rsa(OaepPrivateDecryptingKey::new(key).ok()?)
            }
            Kind::P384 => return None,
        };
        Self::new(certificate, key)
    }

    /// Its key stays on the card.
    pub(super) fn from_card(certificate: &[u8], key: &CardKey) -> Option<Self> {
        if matches!(key.kind, Kind::P384) {
            return None;
        }
        Self::new(certificate, Key::Card(key.clone()))
    }

    fn new(certificate: &[u8], key: Key) -> Option<Self> {
        let (_, about) = X509Certificate::from_der(certificate).ok()?;
        // Without this part, a key is for everything.
        if let Ok(Some(uses)) = about.key_usage() {
            let may = match key_kind(&key) {
                Kind::Rsa => uses.value.key_encipherment(),
                _ => uses.value.key_agreement(),
            };
            if !may {
                return None;
            }
        }
        let public = match key_kind(&key) {
            Kind::Rsa => {
                let whole = PublicEncryptingKey::from_der(about.public_key().raw).ok()?;
                whole.as_der().ok()?.as_ref().to_vec()
            }
            _ => about.public_key().subject_public_key.data.to_vec(),
        };
        let mut names = about.subject().iter_common_name();
        let name = names.next().and_then(|name| name.as_str().ok());
        Some(Self {
            public,
            name: name.unwrap_or("Certificate").to_owned(),
            key,
        })
    }

    pub fn unwrap(&self, wrapped: &[u8]) -> Result<KeyBytes, String> {
        let decrypt =
            |key: Result<Vec<u8>, String>| KeyBytes::try_from(key?).map_err(|_| OTHER.to_owned());
        match &self.key {
            Key::Curve(key) => fae_clippings::unwrap(wrapped, &self.public, |point| {
                let point = UnparsedPublicKey::new(&ECDH_P256, point);
                agree(key, point, OTHER.to_owned(), |shared| Ok(shared.to_vec()))
            }),
            Key::Rsa(key) => {
                let mut room = vec![0; key.min_output_size()];
                let done = key.decrypt(&OAEP_SHA256_MGF1SHA256, wrapped, &mut room, None);
                decrypt(done.map(|key| key.to_vec()).map_err(|_| OTHER.into()))
            }
            Key::Card(card) if matches!(card.kind, Kind::Rsa) => decrypt(card.decrypt(wrapped)),
            Key::Card(card) => {
                fae_clippings::unwrap(wrapped, &self.public, |point| card.agree(point))
            }
        }
    }

    /// Some cards say that they can do this, and can't.
    pub fn works(&self) -> bool {
        let key = [7; 32];
        let wrapped = fae_clippings::wrap(&key, &self.public);
        wrapped.and_then(|wrapped| self.unwrap(&wrapped)) == Ok(key)
    }
}

fn key_kind(key: &Key) -> Kind {
    match key {
        Key::Curve(_) => Kind::P256,
        Key::Rsa(_) => Kind::Rsa,
        Key::Card(card) => card.kind,
    }
}

impl fmt::Debug for Opener {
    fn fmt(&self, to: &mut fmt::Formatter) -> fmt::Result {
        write!(to, "Opener({:?})", self.name)
    }
}

impl CardKey {
    fn decrypt(&self, wrapped: &[u8]) -> Result<Vec<u8>, String> {
        let padding = PkcsOaepParams::new(
            MechanismType::SHA256,
            PkcsMgfType::MGF1_SHA256,
            PkcsOaepSource::empty(),
        );
        let session = self.session.lock().expect("nothing panics");
        let opened = session.decrypt(&Mechanism::RsaPkcsOaep(padding), self.key, wrapped);
        opened.map_err(|reason| format!("The smart card doesn't decrypt: {reason}"))
    }

    /// The card multiplies its key with this point.
    fn agree(&self, point: &[u8]) -> Result<Vec<u8>, String> {
        let problem = |reason| format!("The smart card doesn't decrypt: {reason}");
        let how = Ecdh1DeriveParams::new(EcKdf::null(), point);
        let result = [
            Attribute::Class(ObjectClass::SECRET_KEY),
            Attribute::KeyType(KeyType::GENERIC_SECRET),
            Attribute::ValueLen(32.into()),
            Attribute::Token(false),
            Attribute::Sensitive(false),
            Attribute::Extractable(true),
        ];
        let session = self.session.lock().expect("nothing panics");
        let shared = session.derive_key(&Mechanism::Ecdh1Derive(how), self.key, &result);
        let shared = shared.map_err(problem)?;
        let value = session.get_attributes(shared, &[AttributeType::Value]);
        let _ = session.destroy_object(shared);
        match value.map_err(problem)?.into_iter().next() {
            Some(Attribute::Value(value)) => Ok(value),
            _ => Err("The smart card keeps the result to itself".into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rcgen::{
        CertificateParams, KeyPair as Pair, KeyUsagePurpose as Purpose, PKCS_ECDSA_P256_SHA256,
        PKCS_ECDSA_P384_SHA384, PKCS_RSA_SHA256, SignatureAlgorithm,
    };

    fn opener(kind: &'static SignatureAlgorithm, uses: &[Purpose]) -> Option<Opener> {
        let pair = Pair::generate_for(kind).unwrap();
        let mut about = CertificateParams::new(Vec::new()).unwrap();
        (about.distinguished_name).push(rcgen::DnType::CommonName, "Zoe");
        about.key_usages = uses.to_vec();
        let certificate = about.self_signed(&pair).unwrap();
        let secret = PrivateKeyDer::try_from(pair.serialize_der()).unwrap();
        Opener::from_file(certificate.der(), &secret)
    }

    #[test]
    fn certificates_open_things_if_they_may() {
        for kind in [&PKCS_ECDSA_P256_SHA256, &PKCS_RSA_SHA256] {
            let opener = opener(kind, &[]).unwrap();
            assert!(opener.works());
            assert_eq!(opener.name, "Zoe");
        }
        let may_only_sign = [Purpose::DigitalSignature];
        assert!(opener(&PKCS_ECDSA_P256_SHA256, &may_only_sign).is_none());
        assert!(opener(&PKCS_RSA_SHA256, &may_only_sign).is_none());
        assert!(opener(&PKCS_RSA_SHA256, &[Purpose::KeyEncipherment]).is_some());
        assert!(opener(&PKCS_ECDSA_P256_SHA256, &[Purpose::KeyAgreement]).is_some());
        // Only P-256 so far.
        assert!(opener(&PKCS_ECDSA_P384_SHA384, &[]).is_none());
    }
}
