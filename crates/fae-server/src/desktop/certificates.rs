//! What a desktop proves with that it is the right one.
//!
//! It makes its own certificate when it starts. Links carry its fingerprint, so the client
//! knows that it reached the right desktop without anyone vouching for it. Browsers can't
//! check that, and warn about it. So they get another one if the person has one.
//!
//! For WebTransport, browsers accept one that nobody else vouches for if the page knows its
//! hash, and if it is valid for less than two weeks. The page asks the desktop for it.

use super::web_transport::HTTP3;
use aws_lc_rs::digest::{SHA256, digest};
use fae_protocol::link::Fingerprint;
use rcgen::{CertificateParams, KeyPair};
use rustls::crypto::CryptoProvider;
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
use rustls::server::{ClientHello, ResolvesServerCert};
use rustls::sign::CertifiedKey;
use serde::{Deserialize, Serialize};
use std::fs::OpenOptions;
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

/// How often to look for a new certificate. They are renewed days before the old one ends.
const RENEWAL: Duration = Duration::from_secs(60 * 60);

const DAY: Duration = Duration::from_secs(24 * 60 * 60);

/// The name that Fae's own client asks for, whatever the computer is called.
const OWN: &str = "fae";

/// A certificate for browsers, in PEM files.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Files {
    /// Also has those that vouch for it.
    pub certificate: PathBuf,
    pub key: PathBuf,
}

impl Files {
    fn load(&self) -> Result<CertifiedKey, String> {
        let Self { certificate, key } = self;
        let chain = CertificateDer::pem_file_iter(certificate)
            .and_then(Iterator::collect::<Result<Vec<_>, _>>)
            .map_err(|reason| format!("Can't read {}: {reason}", certificate.display()))?;
        if chain.is_empty() {
            return Err(format!("{} has no certificate", certificate.display()));
        }
        let secret = PrivateKeyDer::from_pem_file(key)
            .map_err(|reason| format!("Can't read the key in {}: {reason}", key.display()))?;
        CertifiedKey::from_der(chain, secret, &provider()).map_err(|reason| {
            let certificate = certificate.display();
            format!(
                "Can't use {certificate} with the key in {}: {reason}",
                key.display()
            )
        })
    }
}

pub fn provider() -> CryptoProvider {
    rustls::crypto::aws_lc_rs::default_provider()
}

pub fn hash(certificate: &CertifiedKey) -> Fingerprint {
    hash_of(&certificate.cert[0])
}

pub fn hash_of(bytes: &[u8]) -> [u8; 32] {
    let hash = digest(&SHA256, bytes);
    hash.as_ref().try_into().expect("SHA-256 has 32 bytes")
}

/// Makes a certificate that nobody vouches for.
fn make(change: impl FnOnce(&mut CertificateParams)) -> Result<Arc<CertifiedKey>, String> {
    make_with_key(change).map(|(made, _)| made)
}

/// Returns the key too, for writing it down.
fn make_with_key(
    change: impl FnOnce(&mut CertificateParams),
) -> Result<(Arc<CertifiedKey>, Vec<u8>), String> {
    let made = || {
        let mut about = CertificateParams::new([OWN.into()])?;
        change(&mut about);
        let key = KeyPair::generate()?;
        Ok((about.self_signed(&key)?, key))
    };
    let problem = |reason: String| format!("Can't make a certificate: {reason}");
    let (certificate, key) = made().map_err(|reason: rcgen::Error| problem(reason.to_string()))?;
    let key = key.serialize_der();
    let secret = PrivatePkcs8KeyDer::from(key.clone());
    let made = CertifiedKey::from_der(vec![certificate.into()], secret.into(), &provider());
    made.map(|made| (Arc::new(made), key))
        .map_err(|reason| problem(reason.to_string()))
}

#[derive(Debug)]
pub struct Certificates {
    own: Arc<CertifiedKey>,
    for_browsers: Option<(Files, Mutex<Arc<CertifiedKey>>)>,
    /// For WebTransport, and when it was made.
    short_lived: Mutex<Option<(SystemTime, Arc<CertifiedKey>)>>,
}

impl Certificates {
    pub fn new(for_browsers: Option<Files>) -> Result<Self, String> {
        Self::with(make(|_| {})?, for_browsers)
    }

    /// Uses the certificate that this folder has, or puts a new one there. Clients remember
    /// it, so it has to stay the same.
    pub fn kept_in(folder: &Path, for_browsers: Option<Files>) -> Result<Self, String> {
        let files = ["certificate.der", "key.der"].map(|name| folder.join(name));
        let own = match files.each_ref().map(std::fs::read) {
            [Ok(certificate), Ok(key)] => {
                let key = PrivatePkcs8KeyDer::from(key);
                CertifiedKey::from_der(vec![certificate.into()], key.into(), &provider())
                    .map(Arc::new)
                    .map_err(|reason| {
                        format!(
                            "The certificate in {} is damaged: {reason}",
                            folder.display()
                        )
                    })?
            }
            _ => {
                let (own, key) = make_with_key(|_| {})?;
                let write = |file: &Path, bytes: &[u8]| {
                    let mut options = OpenOptions::new();
                    options.write(true).create(true).truncate(true).mode(0o600);
                    let written = options
                        .open(file)
                        .and_then(|mut file| file.write_all(bytes));
                    written.map_err(|reason| format!("Can't write {}: {reason}", file.display()))
                };
                write(&files[1], &key)?;
                write(&files[0], &own.cert[0])?;
                own
            }
        };
        Self::with(own, for_browsers)
    }

    fn with(own: Arc<CertifiedKey>, for_browsers: Option<Files>) -> Result<Self, String> {
        let load = |files: Files| {
            let loaded = files.load()?;
            Ok::<_, String>((files, Mutex::new(Arc::new(loaded))))
        };
        Ok(Self {
            own,
            short_lived: Mutex::default(),
            for_browsers: for_browsers.map(load).transpose()?,
        })
    }

    /// The hash of the desktop's own one.
    pub fn fingerprint(&self) -> Fingerprint {
        hash(&self.own)
    }

    /// The one for WebTransport, which is replaced long before it ends.
    pub fn short_lived(&self) -> Option<Arc<CertifiedKey>> {
        let mut kept = self.short_lived.lock().expect("nothing panics");
        let now = SystemTime::now();
        if let Some((made_at, certificate)) = &*kept
            && now.duration_since(*made_at).is_ok_and(|age| age < 5 * DAY)
        {
            return Some(Arc::clone(certificate));
        }
        let made = make(|about| {
            // Clocks differ, sometimes by whole hours.
            about.not_before = (now - DAY).into();
            about.not_after = (now + 12 * DAY).into();
        });
        // Without one, browsers use a WebSocket.
        let made = made.map_err(|reason| log!("{reason}")).ok()?;
        *kept = Some((now, Arc::clone(&made)));
        Some(made)
    }

    /// What browsers have to call this computer. The certificate can be for several names, and
    /// then this is `computer` if possible.
    pub fn name(&self, computer: &str) -> Option<String> {
        let (_, loaded) = self.for_browsers.as_ref()?;
        let loaded = Arc::clone(&loaded.lock().expect("nothing panics"));
        let certificate = webpki::EndEntityCert::try_from(&loaded.cert[0]).ok()?;
        let names: Vec<_> = certificate.valid_dns_names().collect();
        let short = computer.split('.').next().unwrap_or(computer);
        let name = names
            .iter()
            .find(|&&name| name == computer)
            .or(names.first())?;
        // One for *.example.com is for every computer there.
        Some(name.replacen('*', short, 1))
    }

    /// Reads the files again now and then, because certificates are only valid for a while.
    pub async fn renew(self: Arc<Self>) {
        let Some((files, loaded)) = &self.for_browsers else {
            return;
        };
        loop {
            tokio::time::sleep(RENEWAL).await;
            let files = files.clone();
            // A slow disk doesn't hold anyone up this way.
            match tokio::task::spawn_blocking(move || files.load()).await {
                Ok(Ok(new)) => *loaded.lock().expect("nothing panics") = Arc::new(new),
                Ok(Err(reason)) => log!("{reason}"),
                Err(reason) => log!("Can't read the certificate: {reason}"),
            }
        }
    }
}

impl ResolvesServerCert for Certificates {
    fn resolve(&self, hello: ClientHello) -> Option<Arc<CertifiedKey>> {
        if hello
            .alpn()
            .is_some_and(|mut names| names.any(|name| name == HTTP3))
        {
            return self.short_lived();
        }
        let chosen = match &self.for_browsers {
            Some((_, loaded)) if hello.server_name() != Some(OWN) => {
                Arc::clone(&loaded.lock().expect("nothing panics"))
            }
            _ => Arc::clone(&self.own),
        };
        Some(chosen)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn certificates(test: &str, names: &[&str]) -> Certificates {
        let names: Vec<_> = names.iter().map(ToString::to_string).collect();
        let made = rcgen::generate_simple_self_signed(names).unwrap();
        let file = std::env::temp_dir().join(format!("fae-{test}-{}.pem", std::process::id()));
        let text = made.cert.pem() + &made.signing_key.serialize_pem();
        std::fs::write(&file, text).unwrap();
        let files = Files {
            certificate: file.clone(),
            key: file.clone(),
        };
        let certificates = Certificates::new(Some(files));
        std::fs::remove_file(file).unwrap();
        certificates.unwrap()
    }

    #[test]
    fn links_use_a_name_from_the_certificate() {
        let several = certificates("several", &["a.example.com", "b.example.com"]);
        assert_eq!(several.name("b.example.com").unwrap(), "b.example.com");
        assert_eq!(several.name("other").unwrap(), "a.example.com");
        let all = certificates("all", &["*.example.com"]);
        assert_eq!(all.name("box").unwrap(), "box.example.com");
        assert_eq!(all.name("box.local").unwrap(), "box.example.com");
        assert_eq!(certificates("address", &["10.0.0.1"]).name("box"), None);
        assert_eq!(Certificates::new(None).unwrap().name("box"), None);
    }

    #[test]
    fn a_kept_certificate_stays_the_same() {
        let folder = std::env::temp_dir().join(format!("fae-kept-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let fingerprint = || Certificates::kept_in(&folder, None).unwrap().fingerprint();
        assert_eq!(fingerprint(), fingerprint());
        std::fs::write(folder.join("key.der"), "damaged").unwrap();
        assert!(Certificates::kept_in(&folder, None).is_err());
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_key_has_to_belong_to_the_certificate() {
        let folder = std::env::temp_dir();
        let [certificate, key] =
            ["c", "k"].map(|name| folder.join(format!("fae-other-{name}-{}", std::process::id())));
        let make = || rcgen::generate_simple_self_signed(["box".into()]).unwrap();
        std::fs::write(&certificate, make().cert.pem()).unwrap();
        std::fs::write(&key, make().signing_key.serialize_pem()).unwrap();
        let files = Files {
            certificate: certificate.clone(),
            key: key.clone(),
        };
        assert!(files.load().is_err());
        std::fs::remove_file(certificate).unwrap();
        std::fs::remove_file(key).unwrap();
    }
}
