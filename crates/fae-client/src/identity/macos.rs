//! The certificates in someone's keychains, and on smart cards that macOS knows. Keys never leave
//! them. macOS asks the person whether Fae may use one.

use super::{Kind, Whose};
use rustls::pki_types::CertificateDer;
use rustls::sign::{CertifiedKey, Signer, SigningKey};
use rustls::{SignatureAlgorithm, SignatureScheme};
use security_framework::item::{ItemClass, ItemSearchOptions, Limit, Reference, SearchResult};
use security_framework::key::{Algorithm, SecKey};
use std::sync::Arc;

/// macOS looks in the computer's keychain too, so it makes no difference whose they are.
pub fn certificates(_: Whose) -> Result<Vec<CertifiedKey>, String> {
    let mut search = ItemSearchOptions::new();
    search.class(ItemClass::identity());
    search.load_refs(true).limit(Limit::All);
    // An error, because there is nothing to find.
    let found = search.search().unwrap_or_default();
    let certificates = found.into_iter().filter_map(|one| {
        let SearchResult::Ref(Reference::Identity(identity)) = one else {
            return None;
        };
        let certificate = CertificateDer::from(identity.certificate().ok()?.to_der());
        let key = Key {
            key: identity.private_key().ok()?,
            kind: Kind::of(&certificate)?,
        };
        Some(CertifiedKey::new(vec![certificate], Arc::new(key)))
    });
    Ok(certificates.collect())
}

#[derive(Debug, Clone)]
struct Key {
    key: SecKey,
    kind: Kind,
}

impl SigningKey for Key {
    fn choose_scheme(&self, offered: &[SignatureScheme]) -> Option<Box<dyn Signer>> {
        offered
            .contains(&self.kind.scheme())
            .then(|| Box::new(self.clone()) as _)
    }

    fn algorithm(&self) -> SignatureAlgorithm {
        self.kind.algorithm()
    }
}

impl Signer for Key {
    fn sign(&self, message: &[u8]) -> Result<Vec<u8>, rustls::Error> {
        let how = match self.kind {
            Kind::Rsa => Algorithm::RSASignatureMessagePSSSHA256,
            Kind::P256 => Algorithm::ECDSASignatureMessageX962SHA256,
            Kind::P384 => Algorithm::ECDSASignatureMessageX962SHA384,
        };
        let signed = self.key.create_signature(how, message);
        signed.map_err(|reason| rustls::Error::General(format!("macOS doesn't sign: {reason}")))
    }

    fn scheme(&self) -> SignatureScheme {
        self.kind.scheme()
    }
}
