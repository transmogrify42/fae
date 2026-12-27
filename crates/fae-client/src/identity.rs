//! What someone proves with who they are: a certificate and its key, in a file or on a smart
//! card, or where macOS and Windows keep them. Cards and systems never give a key away, so they have
//! to sign each new connection themselves.

#[cfg(target_os = "macos")]
mod macos;
mod opener;
#[cfg(windows)]
mod windows;

pub use opener::Opener;

use crate::service::Terminal;
use aws_lc_rs::digest::{SHA256, SHA384, digest};
use cryptoki::context::{CInitializeArgs, CInitializeFlags, Pkcs11};
use cryptoki::error::{Error, RvError};
use cryptoki::mechanism::rsa::{PkcsMgfType, PkcsPssParams};
use cryptoki::mechanism::{Mechanism, MechanismType};
use cryptoki::object::{Attribute, AttributeType, CertificateType, ObjectClass, ObjectHandle};
use cryptoki::session::{Session, UserType};
use rustls::client::ResolvesClientCert;
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, PrivateKeyDer};
use rustls::sign::{CertifiedKey, Signer, SigningKey};
use rustls::{SignatureAlgorithm, SignatureScheme};
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use x509_parser::certificate::X509Certificate;
use x509_parser::oid_registry::{OID_EC_P256, OID_KEY_TYPE_EC_PUBLIC_KEY, OID_NIST_EC_P384};
use x509_parser::prelude::FromDer;

#[cfg(target_os = "macos")]
use macos as system;
#[cfg(windows)]
use windows as system;

/// Where programs that know smart cards usually are. The first is for all of them that Linux
/// knows.
const MODULES: &[&str] = if cfg!(target_os = "macos") {
    &["/Library/OpenSC/lib/opensc-pkcs11.so"]
} else if cfg!(windows) {
    &[r"C:\Program Files\OpenSC Project\OpenSC\pkcs11\opensc-pkcs11.dll"]
} else {
    &["p11-kit-proxy.so", "opensc-pkcs11.so"]
};

/// What someone signs in with instead of a password.
pub enum Proof {
    Certificate(Arc<Identity>),
    /// A ticket, if they have signed in to Kerberos on this computer.
    Kerberos,
}

/// Who a certificate stands for.
#[cfg(any(target_os = "macos", windows))]
#[derive(Debug, Clone, Copy)]
pub enum Whose {
    Person,
    /// Device managers give one to each computer that they manage.
    Computer,
}

/// The certificates that someone could use. The server says which authorities it trusts.
#[derive(Debug)]
pub struct Identity {
    all: Vec<Arc<CertifiedKey>>,
    /// Those whose keys can do more than sign.
    pub openers: Vec<Opener>,
}

impl Identity {
    /// From PEM files. The key can be in the same one.
    pub fn from_files(certificate: &Path, key: Option<&Path>) -> Result<Self, String> {
        let chain: Vec<_> = CertificateDer::pem_file_iter(certificate)
            .and_then(Iterator::collect::<Result<_, _>>)
            .map_err(|reason| format!("Can't read {}: {reason}", certificate.display()))?;
        if chain.is_empty() {
            return Err(format!("{} has no certificate", certificate.display()));
        }
        let key = key.unwrap_or(certificate);
        let secret = PrivateKeyDer::from_pem_file(key)
            .map_err(|reason| format!("Can't read the key in {}: {reason}", key.display()))?;
        let provider = rustls::crypto::aws_lc_rs::default_provider();
        let opener = Opener::from_file(&chain[0], &secret);
        let whole = CertifiedKey::from_der(chain, secret, &provider);
        let whole =
            whole.map_err(|reason| format!("Can't use the key in {}: {reason}", key.display()))?;
        Ok(Self {
            all: vec![Arc::new(whole)],
            openers: opener.into_iter().collect(),
        })
    }

    /// From the certificates that macOS or Windows keeps.
    #[cfg(any(target_os = "macos", windows))]
    pub fn from_system(whose: Whose) -> Result<Self, String> {
        let mut found = system::certificates(whose)?;
        let own = |one: &CertifiedKey| one.cert.first().map_or(Fitness::None, |own| fitness(own));
        found.retain(|one| one.cert.first().is_some_and(|own| is_current(own)));
        found.retain(|one| own(one) != Fitness::None);
        found.sort_by_key(own);
        if found.is_empty() {
            return Err(match whose {
                Whose::Person => "This computer has no certificate for you to sign in with",
                Whose::Computer => "This computer has no certificate of its own that you can use",
            }
            .into());
        }
        Ok(Self {
            all: found.into_iter().map(Arc::new).collect(),
            openers: Vec::new(),
        })
    }

    /// From a smart card. `module` is the PKCS #11 library that knows it, if the usual ones
    /// don't.
    pub fn from_card(
        module: Option<PathBuf>,
        terminal: &mut impl Terminal,
    ) -> Result<Self, String> {
        let problem = |reason: Error| format!("Can't use the smart card: {reason}");
        let library = match module {
            Some(module) => Pkcs11::new(&module)
                .map_err(|reason| format!("Can't load {}: {reason}", module.display()))?,
            None => {
                let mut found = MODULES.iter().filter_map(|module| Pkcs11::new(module).ok());
                found.next().ok_or(
                    "Can't use smart cards here. Install OpenSC, or say where the PKCS #11 \
                     library for your card is",
                )?
            }
        };
        library
            .initialize(CInitializeArgs::new(CInitializeFlags::OS_LOCKING_OK))
            .map_err(problem)?;
        for slot in library.get_slots_with_token().map_err(problem)? {
            let about = library.get_token_info(slot).map_err(problem)?;
            // Others only have certificates that everyone can see, such as the computer's own.
            if !about.login_required() {
                continue;
            }
            let session = library.open_ro_session(slot).map_err(problem)?;
            let mut certificates = certificates(&session).map_err(problem)?;
            certificates.sort_by_key(|(_, certificate)| fitness(certificate));
            certificates.retain(|(_, certificate)| fitness(certificate) != Fitness::None);
            if certificates.is_empty() {
                continue;
            }
            let label = about.label().trim();
            if about.user_pin_locked() {
                return Err(format!("The PIN of {label} is locked"));
            }
            // With its own keypad, the card's reader asks.
            let pin = if about.protected_authentication_path() {
                terminal.tell(&format!("Enter the PIN of {label} on its reader."));
                None
            } else {
                Some(terminal.ask(&format!("PIN of {label}: "), true)?.into())
            };
            session
                .login(UserType::User, pin.as_ref())
                .map_err(|reason| match reason {
                    // Trying again by itself would lock the card.
                    Error::Pkcs11(RvError::PinIncorrect, _) => "That PIN is wrong".into(),
                    Error::Pkcs11(RvError::PinLocked, _) => format!("The PIN of {label} is locked"),
                    other => problem(other),
                })?;
            let session = Arc::new(Mutex::new(session));
            let mut openers = Vec::new();
            let found = certificates.into_iter().filter_map(|(id, certificate)| {
                let key = CardKey::new(&session, &id, &certificate)?;
                openers.extend(Opener::from_card(&certificate, &key));
                Some(Arc::new(CertifiedKey::new(
                    vec![certificate],
                    Arc::new(key),
                )))
            });
            let found: Vec<_> = found.collect();
            if !found.is_empty() {
                return Ok(Self {
                    all: found,
                    openers,
                });
            }
        }
        Err("There is no smart card with a certificate for signing in".into())
    }
}

impl ResolvesClientCert for Identity {
    fn resolve(
        &self,
        authorities: &[&[u8]],
        schemes: &[SignatureScheme],
    ) -> Option<Arc<CertifiedKey>> {
        let works = |one: &&Arc<CertifiedKey>| one.key.choose_scheme(schemes).is_some();
        let fits = |one: &&Arc<CertifiedKey>| {
            one.cert.iter().any(|certificate| {
                X509Certificate::from_der(certificate)
                    .is_ok_and(|(_, about)| authorities.contains(&about.issuer().as_raw()))
            })
        };
        let mut all = self.all.iter().filter(works);
        // Another authority can stand between those that the server names and this one.
        let first = all.clone().next();
        all.find(fits).or(first).cloned()
    }

    fn has_certs(&self) -> bool {
        true
    }
}

/// How well a certificate is made for signing in. Cards often have others, such as for mail.
#[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Fitness {
    MadeForIt,
    Possible,
    None,
}

fn fitness(certificate: &[u8]) -> Fitness {
    let Ok((_, about)) = X509Certificate::from_der(certificate) else {
        return Fitness::None;
    };
    match about.extended_key_usage() {
        Ok(Some(uses)) if uses.value.client_auth => Fitness::MadeForIt,
        Ok(None) if !about.is_ca() => Fitness::Possible,
        _ => Fitness::None,
    }
}

/// Systems keep old certificates too.
#[cfg(any(target_os = "macos", windows))]
fn is_current(certificate: &[u8]) -> bool {
    X509Certificate::from_der(certificate).is_ok_and(|(_, about)| about.validity().is_valid())
}

/// Everything on the card, with what its key is found by.
fn certificates(session: &Session) -> Result<Vec<(Vec<u8>, CertificateDer<'static>)>, Error> {
    let wanted = [
        Attribute::Class(ObjectClass::CERTIFICATE),
        Attribute::CertificateType(CertificateType::X_509),
    ];
    let mut found = Vec::new();
    for object in session.find_objects(&wanted)? {
        let (mut id, mut value) = (Vec::new(), Vec::new());
        for part in session.get_attributes(object, &[AttributeType::Id, AttributeType::Value])? {
            match part {
                Attribute::Id(bytes) => id = bytes,
                Attribute::Value(bytes) => value = bytes,
                _ => {}
            }
        }
        found.push((id, value.into()));
    }
    Ok(found)
}

/// A key that stays on the card.
#[derive(Clone)]
struct CardKey {
    session: Arc<Mutex<Session>>,
    key: ObjectHandle,
    kind: Kind,
}

/// What a key can sign with.
#[derive(Debug, Clone, Copy)]
enum Kind {
    Rsa,
    P256,
    P384,
}

impl Kind {
    /// None if TLS can't use the certificate's key.
    fn of(certificate: &[u8]) -> Option<Self> {
        let (_, about) = X509Certificate::from_der(certificate).ok()?;
        let algorithm = &about.public_key().algorithm;
        if algorithm.algorithm != OID_KEY_TYPE_EC_PUBLIC_KEY {
            return Some(Self::Rsa);
        }
        match algorithm.parameters.as_ref()?.as_oid().ok()? {
            curve if curve == OID_EC_P256 => Some(Self::P256),
            curve if curve == OID_NIST_EC_P384 => Some(Self::P384),
            _ => None,
        }
    }

    fn algorithm(self) -> SignatureAlgorithm {
        match self {
            Self::Rsa => SignatureAlgorithm::RSA,
            Self::P256 | Self::P384 => SignatureAlgorithm::ECDSA,
        }
    }

    fn scheme(self) -> SignatureScheme {
        match self {
            Self::Rsa => SignatureScheme::RSA_PSS_SHA256,
            Self::P256 => SignatureScheme::ECDSA_NISTP256_SHA256,
            Self::P384 => SignatureScheme::ECDSA_NISTP384_SHA384,
        }
    }
}

impl CardKey {
    /// None if the card has no key for this certificate, or one that TLS can't use.
    fn new(session: &Arc<Mutex<Session>>, id: &[u8], certificate: &[u8]) -> Option<Self> {
        let kind = Kind::of(certificate)?;
        let wanted = [
            Attribute::Class(ObjectClass::PRIVATE_KEY),
            Attribute::Id(id.to_vec()),
        ];
        let found = session.lock().ok()?.find_objects(&wanted).ok()?;
        Some(Self {
            session: Arc::clone(session),
            key: *found.first()?,
            kind,
        })
    }
}

impl fmt::Debug for CardKey {
    fn fmt(&self, to: &mut fmt::Formatter) -> fmt::Result {
        write!(to, "CardKey({:?})", self.kind)
    }
}

impl SigningKey for CardKey {
    fn choose_scheme(&self, offered: &[SignatureScheme]) -> Option<Box<dyn Signer>> {
        offered
            .contains(&self.kind.scheme())
            .then(|| Box::new(self.clone()) as _)
    }

    fn algorithm(&self) -> SignatureAlgorithm {
        self.kind.algorithm()
    }
}

impl Signer for CardKey {
    fn sign(&self, message: &[u8]) -> Result<Vec<u8>, rustls::Error> {
        let session = self.session.lock().expect("nothing panics");
        let sign = |mechanism, data: &[u8]| session.sign(&mechanism, self.key, data);
        let signed =
            match self.kind {
                Kind::Rsa => {
                    let padding = PkcsPssParams {
                        hash_alg: MechanismType::SHA256,
                        mgf: PkcsMgfType::MGF1_SHA256,
                        s_len: 32.into(),
                    };
                    sign(Mechanism::Sha256RsaPkcsPss(padding), message)
                }
                // Many cards can't hash by themselves.
                Kind::P256 => sign(Mechanism::Ecdsa, digest(&SHA256, message).as_ref())
                    .map(|raw| in_der(&raw)),
                Kind::P384 => sign(Mechanism::Ecdsa, digest(&SHA384, message).as_ref())
                    .map(|raw| in_der(&raw)),
            };
        signed.map_err(|reason| {
            rustls::Error::General(format!("the smart card doesn't sign: {reason}"))
        })
    }

    fn scheme(&self) -> SignatureScheme {
        self.kind.scheme()
    }
}

/// Cards give the two numbers of a signature one after the other. TLS has them as a sequence of
/// integers.
fn in_der(raw: &[u8]) -> Vec<u8> {
    let (r, s) = raw.split_at(raw.len() / 2);
    let mut numbers = Vec::with_capacity(raw.len() + 6);
    for number in [r, s] {
        let zeros = number.iter().take_while(|&&byte| byte == 0).count();
        let number = &number[zeros.min(number.len().saturating_sub(1))..];
        // Otherwise it would be a negative one.
        let needs_zero = number.first().is_some_and(|&first| first >= 0x80);
        numbers.push(0x02);
        numbers.push((number.len() + usize::from(needs_zero)) as u8);
        numbers.extend(needs_zero.then_some(0));
        numbers.extend(number);
    }
    // At most 102 bytes for P-384, so its length needs one byte.
    [&[0x30, numbers.len() as u8], &numbers[..]].concat()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signatures_are_put_in_der() {
        let mut raw = [0; 64];
        raw[31] = 5;
        raw[32] = 0x80;
        let der = in_der(&raw);
        assert_eq!(der[..7], [0x30, 38, 2, 1, 5, 2, 33]);
        assert_eq!(der[7..9], [0, 0x80]);
        assert_eq!(der.len(), 40);
        assert_eq!(in_der(&[0; 4]), [0x30, 6, 2, 1, 0, 2, 1, 0]);
    }
}
